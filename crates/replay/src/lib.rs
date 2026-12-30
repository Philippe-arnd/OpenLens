//! Session recording chunks: ingest, compression, storage and playback index.
//!
//! Layer: L2 (see `docs/architecture.md`).
//!
//! A recording is the list of DOM events the browser recorder emits for one
//! session (`session_id`, the same id the analytics events carry). The SDK
//! sends it in numbered chunks; each chunk is stored as one zstd file:
//!
//! ```text
//! <data>/replay/project=<p>/<session_id>/info.json     first chunk's owner and time
//! <data>/replay/project=<p>/<session_id>/<seq>.zst      JSON array of events
//! <data>/replay/project=<p>/<session_id>/<name>.derived.json  what the engine derived (#961)
//! ```
//!
//! The store treats the content as opaque: it is validated as a JSON array
//! and never interpreted here. The engine reads times and structure out of
//! it for active time and the session digest (#961), never its text. Ids are restricted to a safe alphabet, so they can be
//! used as path components, and every size is bounded.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{DateTime, Utc};
use serde::de::{SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

/// Highest chunk number in one session (a chunk every ~10 s for ~1 day).
pub const MAX_SEQ: u32 = 10_000;
/// Largest stored size for one session, compressed, in bytes.
pub const MAX_SESSION_BYTES: u64 = 32 * 1024 * 1024;
/// Most JSON text read of one recording, in bytes: eight times what is
/// stored of it. Chunks of repeated text take almost no room on disk, so
/// the stored size alone bounds nothing. A real recording stays far below.
pub const MAX_TEXT_BYTES: u64 = 256 * 1024 * 1024;
/// Most recordings returned by [`list`].
pub const LIST_LIMIT: usize = 200;
const ZSTD_LEVEL: i32 = 6;

/// Errors from the replay store.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A project or session id outside `[A-Za-z0-9_-]{1,64}`.
    #[error("invalid id")]
    InvalidId,
    /// A chunk number above [`MAX_SEQ`].
    #[error("chunk number out of range")]
    InvalidSeq,
    /// The chunk is not a JSON array.
    #[error("chunk must be a JSON array of recorder events")]
    InvalidChunk,
    /// The session reached [`MAX_SESSION_BYTES`].
    #[error("recording is too large")]
    TooLarge,
    /// An erasure met a recording whose owner cannot be read.
    #[error(
        "recording {0} does not say whose it is (its info.json cannot be read): delete its folder, then try again"
    )]
    UnknownOwner(String),
    /// What is kept elsewhere about a recording could not be deleted.
    #[error("what is kept about recording {0} could not be deleted: {1}")]
    Kept(String, String),
    /// Disk or encoding failure.
    #[error("replay storage: {0}")]
    Io(#[from] std::io::Error),
    /// JSON encoding failure.
    #[error("replay encoding: {0}")]
    Json(#[from] serde_json::Error),
}

/// Result alias for this crate.
pub type Result<T> = std::result::Result<T, Error>;

/// Who a recording belongs to, written with its first stored chunk.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Info {
    /// The person recorded.
    pub distinct_id: String,
    /// When the first chunk arrived.
    pub started: DateTime<Utc>,
    /// Seconds with user input, and the chunk count it was computed from
    /// (#404): recomputed when chunks were added since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<(u64, usize)>,
}

/// A stretch without user input longer than this is idle, not active time
/// (#404; the SDK pauses the recorder after the same delay).
pub const IDLE_MS: i64 = 2 * 60 * 1000;

/// What active time reads of an rrweb event.
#[derive(Deserialize)]
struct Head {
    #[serde(rename = "type")]
    kind: Option<i64>,
    timestamp: Option<i64>,
    data: Option<Source>,
}

#[derive(Deserialize)]
struct Source {
    source: Option<i64>,
}

impl Head {
    /// When it happened, if it is a user input (mouse, clicks, scroll,
    /// typing, touch) or a page load. DOM changes the page makes on its own
    /// (a clock, polling) are not input.
    fn input_time(&self) -> Option<i64> {
        let source = self.data.as_ref().and_then(|d| d.source);
        // 2 = full snapshot (page load), 3 = incremental with an input source.
        let input = match self.kind {
            Some(2) => true,
            Some(3) => matches!(source, Some(1 | 2 | 3 | 5 | 6)),
            _ => false,
        };
        self.timestamp.filter(|_| input)
    }
}

/// Call `event` with the JSON of each event of `events`, a JSON array (a
/// chunk, or a recording as [`load`] gives it), one at a time: an array of
/// millions of tiny values takes no memory. `false` when it is not a JSON
/// array, or not a whole one: `event` may have been called before that.
pub fn each_event(events: &[u8], event: impl FnMut(&str)) -> bool {
    struct Each<F>(F);
    impl<'de, F: FnMut(&str)> Visitor<'de> for Each<F> {
        type Value = ();

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an array of recorder events")
        }

        fn visit_seq<A>(mut self, mut seq: A) -> std::result::Result<(), A::Error>
        where
            A: SeqAccess<'de>,
        {
            while let Some(raw) = seq.next_element::<&'de RawValue>()? {
                (self.0)(raw.get());
            }
            Ok(())
        }
    }
    let mut de = serde_json::Deserializer::from_slice(events);
    serde::Deserializer::deserialize_seq(&mut de, Each(event)).is_ok() && de.end().is_ok()
}

/// Add the times of the user inputs of one chunk to `times`. A chunk that
/// cannot be read has none.
fn input_times(chunk: &[u8], times: &mut Vec<i64>) {
    let before = times.len();
    let whole = each_event(chunk, |raw| {
        if let Ok(e) = serde_json::from_str::<Head>(raw)
            && let Some(t) = e.input_time()
        {
            times.push(t);
        }
    });
    if !whole {
        times.truncate(before);
    }
}

/// Seconds of active use: the time between consecutive user inputs, at
/// `times` (ms, in any order), counting no gap longer than [`IDLE_MS`].
fn active_secs(mut times: Vec<i64>) -> u64 {
    times.sort_unstable();
    let ms: i64 = times
        .windows(2)
        .map(|w| w[1].saturating_sub(w[0]))
        .filter(|d| *d <= IDLE_MS)
        .fold(0, i64::saturating_add);
    (ms / 1000).max(0) as u64
}

/// One recording in a listing.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Summary {
    /// Session id (matches `session_id` on analytics events).
    pub session_id: String,
    /// The person recorded.
    pub distinct_id: String,
    /// When the first chunk arrived.
    pub started: DateTime<Utc>,
    /// When the last chunk arrived.
    pub updated: DateTime<Utc>,
    /// Number of stored chunks.
    pub chunks: usize,
    /// Stored size, compressed, in bytes.
    pub bytes: u64,
    /// Seconds with user input (#404), when they could be read.
    pub active_secs: Option<u64>,
}

/// Is `s` usable as a path component?
pub fn valid_id(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn project_dir(root: &Path, project: &str) -> Result<PathBuf> {
    if !valid_id(project) {
        return Err(Error::InvalidId);
    }
    Ok(root.join("replay").join(format!("project={project}")))
}

fn session_dir(root: &Path, project: &str, session: &str) -> Result<PathBuf> {
    if !valid_id(session) {
        return Err(Error::InvalidId);
    }
    Ok(project_dir(root, project)?.join(session))
}

/// Whether what `e` is about is not there (any more): a recording can go
/// (retention, an erasure) while it is read, and the others still count.
fn gone(e: &Error) -> bool {
    matches!(e, Error::Io(e) if e.kind() == ErrorKind::NotFound)
}

/// The recordings in a project's folder: their session ids and folders,
/// none when nothing was ever recorded. A folder that cannot be read is an
/// error, never an empty or a shorter list.
fn sessions(dir: &Path) -> Result<Vec<(String, PathBuf)>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut out = Vec::new();
    for entry in entries {
        let entry = entry?;
        let Ok(session) = entry.file_name().into_string() else {
            continue;
        };
        if !valid_id(&session) {
            continue;
        }
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => out.push((session, entry.path())),
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(out)
}

fn chunk_files(dir: &Path) -> Result<Vec<(u32, PathBuf, u64, std::time::SystemTime)>> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(seq) = name
            .to_str()
            .and_then(|n| n.strip_suffix(".zst"))
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let md = entry.metadata()?;
        out.push((seq, entry.path(), md.len(), md.modified()?));
    }
    out.sort_by_key(|c| c.0);
    Ok(out)
}

/// The JSON text of the chunk stored at `path`, at most `limit` bytes of it.
fn chunk_text(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut text = Vec::new();
    zstd::stream::read::Decoder::new(fs::File::open(path)?)?
        .take(limit)
        .read_to_end(&mut text)?;
    Ok(text)
}

/// Store one chunk. `events` is the raw JSON body of the chunk (an array).
/// Re-sending a chunk number overwrites it, so client retries are harmless.
pub fn append(
    root: &Path,
    project: &str,
    session: &str,
    distinct_id: &str,
    seq: u32,
    events: &serde_json::value::RawValue,
    now: DateTime<Utc>,
) -> Result<u64> {
    if seq > MAX_SEQ {
        return Err(Error::InvalidSeq);
    }
    if !events.get().trim_start().starts_with('[') {
        return Err(Error::InvalidChunk);
    }
    let dir = session_dir(root, project, session)?;
    fs::create_dir_all(&dir)?;
    let used: u64 = chunk_files(&dir)?
        .iter()
        .filter(|c| c.0 != seq)
        .map(|c| c.2)
        .sum();
    if used >= MAX_SESSION_BYTES {
        return Err(Error::TooLarge);
    }
    let info = dir.join("info.json");
    if !info.exists() {
        let id: String = distinct_id.chars().take(200).collect();
        write_atomic(
            &info,
            &serde_json::to_vec(&Info {
                distinct_id: id,
                started: now,
                active: None,
            })?,
        )?;
    }
    let packed = zstd::bulk::compress(events.get().as_bytes(), ZSTD_LEVEL)?;
    if used + packed.len() as u64 > MAX_SESSION_BYTES {
        return Err(Error::TooLarge);
    }
    write_atomic(&dir.join(format!("{seq:05}.zst")), &packed)?;
    Ok(packed.len() as u64)
}

/// Write `path` whole or not at all. Two writers of the same file (the two
/// first chunks of a recording) each have a temporary file of their own: the
/// last one to finish stays.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let n = WRITES.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("{n}.tmp"));
    let write = || -> std::io::Result<()> {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    };
    write().map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.into()
    })
}

/// The most recently updated recordings of a project, newest first,
/// optionally only those of one person: `who` is their id and the
/// anonymous ones linked to it, since a recording keeps the id its first
/// chunk came with, before the sign-in.
pub fn list(root: &Path, project: &str, who: Option<&[String]>) -> Result<Vec<Summary>> {
    let dir = project_dir(root, project)?;
    let mut out = summaries(&dir, who, None)?;
    out.truncate(LIST_LIMIT);
    // Active time, computed once per new chunk count and kept in
    // info.json (#404), so old recordings get it on their first listing.
    // At most 20 per listing, and no more text than one recording may
    // have, so a first listing of a long history stays quick.
    let mut read = 0;
    for s in out.iter_mut().filter(|s| s.active_secs.is_none()).take(20) {
        if read >= MAX_TEXT_BYTES {
            break;
        }
        if let Ok((secs, text)) = cache_active(&dir.join(&s.session_id), MAX_TEXT_BYTES) {
            s.active_secs = Some(secs);
            read += text;
        }
    }
    Ok(out)
}

/// Every recording of a project, most recently updated first, without
/// [`list`]'s cap and without computing active time: what the engine
/// scans across sessions (#961, `frictions`), which picks and caps its
/// own sample.
pub fn list_all(root: &Path, project: &str) -> Result<Vec<Summary>> {
    summaries(&project_dir(root, project)?, None, None)
}

/// The recordings that started at `since` or later, most recently updated
/// first (#1388). It reads `info.json` and the sizes of the chunks, never
/// what is in one, and stops at `info.json` for an older recording.
pub fn list_since(root: &Path, project: &str, since: DateTime<Utc>) -> Result<Vec<Summary>> {
    summaries(&project_dir(root, project)?, None, Some(since))
}

/// The recordings in `dir`, optionally of one person or started at `since`
/// or later, most recently updated first.
fn summaries(
    dir: &Path,
    who: Option<&[String]>,
    since: Option<DateTime<Utc>>,
) -> Result<Vec<Summary>> {
    let mut out = Vec::new();
    for (session, path) in sessions(dir)? {
        out.extend(summary(session, &path, who, since)?);
    }
    out.sort_by_key(|s| std::cmp::Reverse(s.updated));
    Ok(out)
}

/// One recording as [`list`] shows it, also when it is too old for its
/// cap; none when there is none.
pub fn one(root: &Path, project: &str, session: &str) -> Result<Option<Summary>> {
    let path = session_dir(root, project, session)?;
    summary(session.to_owned(), &path, None, None)
}

/// The recording at `path`; none when it is gone, unfinished, of nobody
/// in `who`, or started before `since`.
fn summary(
    session: String,
    path: &Path,
    who: Option<&[String]>,
    since: Option<DateTime<Utc>>,
) -> Result<Option<Summary>> {
    let Ok(raw) = fs::read(path.join("info.json")) else {
        return Ok(None);
    };
    let Ok(info) = serde_json::from_slice::<Info>(&raw) else {
        return Ok(None);
    };
    if who.is_some_and(|ids| !ids.contains(&info.distinct_id))
        || since.is_some_and(|t| info.started < t)
    {
        return Ok(None);
    }
    let chunks = match chunk_files(path) {
        Ok(chunks) => chunks,
        Err(e) if gone(&e) => return Ok(None),
        Err(e) => return Err(e),
    };
    let Some(last) = chunks.iter().map(|c| c.3).max() else {
        return Ok(None);
    };
    Ok(Some(Summary {
        session_id: session,
        distinct_id: info.distinct_id,
        started: info.started,
        updated: DateTime::<Utc>::from(last),
        chunks: chunks.len(),
        bytes: chunks.iter().map(|c| c.2).sum(),
        active_secs: info
            .active
            .filter(|(_, n)| *n == chunks.len())
            .map(|(s, _)| s),
    }))
}

/// The suffix of a file the engine derives from a recording (#961).
const DERIVED: &str = ".derived.json";

/// Read what the engine derived from a recording and stored with
/// [`write_derived`] under `name`, or `None` when there is none (or no
/// such recording).
pub fn read_derived(
    root: &Path,
    project: &str,
    session: &str,
    name: &str,
) -> Result<Option<Vec<u8>>> {
    if !valid_id(name) {
        return Err(Error::InvalidId);
    }
    let path = session_dir(root, project, session)?.join(format!("{name}{DERIVED}"));
    match fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Store `bytes` the engine derived from a recording (its session
/// digest's moments, #961) under `name`, inside the recording's own
/// folder: every way a recording goes (retention, erasing a person,
/// purging a project) takes this file with it, so it never outlives the
/// recording. The store does not read it, as it does not read the
/// chunks. Nothing is written for a recording that does not exist (any
/// more), and at most [`MAX_DERIVED_BYTES`] are kept.
pub fn write_derived(
    root: &Path,
    project: &str,
    session: &str,
    name: &str,
    bytes: &[u8],
) -> Result<()> {
    if !valid_id(name) {
        return Err(Error::InvalidId);
    }
    if bytes.len() > MAX_DERIVED_BYTES {
        return Err(Error::TooLarge);
    }
    let dir = session_dir(root, project, session)?;
    if !dir.join("info.json").is_file() {
        return Ok(());
    }
    write_atomic(&dir.join(format!("{name}{DERIVED}")), bytes)
}

/// The largest derived file kept with a recording, in bytes.
pub const MAX_DERIVED_BYTES: usize = 256 * 1024;

/// How a listing is ordered and filtered (#404).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct View {
    /// Most active time first, instead of most recently updated first.
    pub by_active: bool,
    /// Only recordings with more than this many seconds of active time
    /// (0: all of them).
    pub min_active_secs: u64,
}

impl View {
    /// From the list's query parameters: `sort=active`, and `active` in
    /// minutes. Anything else (missing, empty, not a number) is ignored.
    pub fn from_query(sort: Option<&str>, active_minutes: Option<&str>) -> Self {
        View {
            by_active: sort == Some("active"),
            min_active_secs: active_minutes
                .and_then(|m| m.trim().parse::<u64>().ok())
                .map_or(0, |m| m.saturating_mul(60)),
        }
    }
}

/// [`list`], then ordered and filtered by active time. A recording whose
/// active time is not computed yet (at most 20 are per listing) sorts last
/// and does not pass a filter, until a later listing computes it.
pub fn list_view(
    root: &Path,
    project: &str,
    who: Option<&[String]>,
    view: View,
) -> Result<Vec<Summary>> {
    let mut out = list(root, project, who)?;
    if view.min_active_secs > 0 {
        out.retain(|s| s.active_secs.is_some_and(|a| a > view.min_active_secs));
    }
    if view.by_active {
        // Stable: equal active times stay most recent first.
        out.sort_by_key(|s| std::cmp::Reverse(s.active_secs));
    }
    Ok(out)
}

/// Compute the active time of the recording at `path` and keep it in its
/// info.json: the seconds, and the bytes of text read. One chunk is in
/// memory at a time, and the text after `limit` bytes is not counted.
fn cache_active(path: &Path, limit: u64) -> Result<(u64, u64)> {
    let files = chunk_files(path)?;
    let mut times = Vec::new();
    let mut read = 0;
    for (_, file, _, _) in &files {
        let left = limit - read;
        let chunk = chunk_text(file, left.saturating_add(1))?;
        let len = chunk.len() as u64;
        if len > left {
            break;
        }
        read += len;
        input_times(&chunk, &mut times);
    }
    let secs = active_secs(times);
    let info_path = path.join("info.json");
    let mut info: Info = serde_json::from_slice(&fs::read(&info_path)?)?;
    info.active = Some((secs, files.len()));
    write_atomic(&info_path, &serde_json::to_vec(&info)?)?;
    Ok((secs, read))
}

/// Delete the recordings of `people` (#230), each with the moment
/// (microseconds since the Unix epoch, UTC) before which theirs go, by when
/// a recording started: `i64::MAX` for all of them (D-301). Returns how many.
/// `first` is given the session of each before it goes, to delete what is
/// kept about it elsewhere: when it fails, the recording stays, so that the
/// next erasure finds it again.
///
/// # Errors
/// When the recordings cannot be listed, or one of them cannot be looked at
/// or deleted: some of the person's may be left, so they are not erased.
/// The others are deleted all the same.
pub fn erase(
    root: &Path,
    project: &str,
    people: &HashMap<String, i64>,
    mut first: impl FnMut(&str) -> std::result::Result<(), String>,
) -> Result<usize> {
    let mut erased = 0;
    let mut failed = None;
    for (session, path) in sessions(&project_dir(root, project)?)? {
        match erase_one(&session, &path, people, &mut first) {
            Ok(true) => erased += 1,
            Ok(false) => {}
            Err(e) if gone(&e) => {}
            Err(e) => {
                failed.get_or_insert(e);
            }
        }
    }
    failed.map_or(Ok(erased), Err)
}

/// Delete the recording at `path` if its owner is among `people` and it
/// started before their moment.
fn erase_one(
    session: &str,
    path: &Path,
    people: &HashMap<String, i64>,
    first: &mut impl FnMut(&str) -> std::result::Result<(), String>,
) -> Result<bool> {
    let raw = match fs::read(path.join("info.json")) {
        Ok(raw) => raw,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            // A file without it is what a deletion that stopped half-way
            // left: nothing says whose it is, and nobody can open it.
            if has_leftovers(path)? {
                fs::remove_dir_all(path)?;
            }
            return Ok(false);
        }
        Err(e) => return Err(e.into()),
    };
    let info: Info =
        serde_json::from_slice(&raw).map_err(|_| Error::UnknownOwner(session.to_owned()))?;
    // Trimmed, as the id of an event is.
    let theirs = people
        .get(info.distinct_id.trim())
        .is_some_and(|until| info.started.timestamp_micros() < *until);
    if theirs {
        first(session).map_err(|why| Error::Kept(session.to_owned(), why))?;
        fs::remove_dir_all(path)?;
    }
    Ok(theirs)
}

/// Whether the folder of a recording holds a finished file. A `.tmp` alone
/// is the first file of a recording that is only starting.
fn has_leftovers(dir: &Path) -> Result<bool> {
    for entry in fs::read_dir(dir)? {
        if entry?.path().extension().is_none_or(|x| x != "tmp") {
            return Ok(true);
        }
    }
    Ok(false)
}

/// When the oldest event of a chunk happened (milliseconds since the Unix
/// epoch), or `None` when none of them says.
pub fn oldest(chunk: &str) -> Option<i64> {
    let mut oldest: Option<i64> = None;
    each_event(chunk.as_bytes(), |raw| {
        if let Ok(Head {
            timestamp: Some(t), ..
        }) = serde_json::from_str::<Head>(raw)
        {
            oldest = Some(oldest.map_or(t, |o| o.min(t)));
        }
    });
    oldest
}

/// Days a recording is kept after its last chunk. Fixed by design (D-015):
/// replays are for looking at recent behaviour, and they are the bulk of
/// the data.
pub const RETENTION_DAYS: i64 = 30;

/// Delete a project's recordings whose last chunk is older than
/// [`RETENTION_DAYS`]. Returns the number removed. One that cannot be looked
/// at or deleted does not keep the others: the first error is returned once
/// they are done.
pub fn prune(root: &Path, project: &str, now: DateTime<Utc>) -> Result<usize> {
    let cutoff: std::time::SystemTime = (now - chrono::Duration::days(RETENTION_DAYS)).into();
    let mut removed = 0;
    let mut failed = None;
    for (_, path) in sessions(&project_dir(root, project)?)? {
        match prune_one(&path, cutoff) {
            Ok(true) => removed += 1,
            Ok(false) => {}
            Err(e) if gone(&e) => {}
            Err(e) => {
                failed.get_or_insert(e);
            }
        }
    }
    failed.map_or(Ok(removed), Err)
}

/// Delete the recording at `path` if its last chunk is from before `cutoff`.
fn prune_one(path: &Path, cutoff: std::time::SystemTime) -> Result<bool> {
    let last = chunk_files(path)?
        .iter()
        .map(|c| c.3)
        .max()
        .or_else(|| fs::metadata(path).and_then(|m| m.modified()).ok());
    let old = last.is_none_or(|t| t < cutoff);
    if old {
        fs::remove_dir_all(path)?;
    }
    Ok(old)
}

/// Whether a recording of `session` exists (an invalid id has none).
pub fn exists(root: &Path, project: &str, session: &str) -> bool {
    session_dir(root, project, session).is_ok_and(|d| d.join("info.json").is_file())
}

/// Those of the sessions `ids` whose recording is not there any more, so
/// that what is kept with a recording can go with it (D-334). None while the
/// project has no folder of recordings: a disk that is not mounted looks the
/// same.
///
/// # Errors
/// When the recordings cannot be listed: nothing is known to be gone then.
pub fn missing(root: &Path, project: &str, ids: Vec<String>) -> Result<Vec<String>> {
    let dir = project_dir(root, project)?;
    if ids.is_empty() || !dir.try_exists()? {
        return Ok(Vec::new());
    }
    let there: HashSet<String> = sessions(&dir)?.into_iter().map(|(id, _)| id).collect();
    Ok(ids.into_iter().filter(|s| !there.contains(s)).collect())
}

/// Days the measured cost of recordings is averaged over (#606, D-088).
pub const COST_DAYS: i64 = 7;

/// What a project's recordings take on disk (#606, D-088).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiskUse {
    /// Bytes of every recording.
    pub total: u64,
    /// Bytes of the recordings whose last chunk is in the last
    /// [`COST_DAYS`].
    pub recent: u64,
    /// The days those recordings span (1 to [`COST_DAYS`]; 0 with none).
    pub recent_days: u32,
    /// How many recordings those are.
    pub recent_count: u64,
}

impl DiskUse {
    /// Bytes a day, from the recent recordings (0 with none).
    #[must_use]
    pub fn per_day(&self) -> u64 {
        if self.recent_days == 0 {
            0
        } else {
            self.recent / u64::from(self.recent_days)
        }
    }

    /// Bytes of one recording, from the recent ones (0 with none).
    #[must_use]
    pub fn per_recording(&self) -> u64 {
        self.recent.checked_div(self.recent_count).unwrap_or(0)
    }
}

/// The bytes of a project's recordings: all of them, and those whose last
/// chunk is in the last [`COST_DAYS`], with the days these span (a new
/// project's two days count as two, not seven).
pub fn disk_use(root: &Path, project: &str, now: DateTime<Utc>) -> Result<DiskUse> {
    let mut out = DiskUse::default();
    let since: std::time::SystemTime = (now - chrono::Duration::days(COST_DAYS)).into();
    let mut oldest: Option<std::time::SystemTime> = None;
    for (_, path) in sessions(&project_dir(root, project)?)? {
        let Ok(chunks) = chunk_files(&path) else {
            continue;
        };
        let info = fs::metadata(path.join("info.json")).map_or(0, |m| m.len());
        let bytes = chunks.iter().fold(info, |n, c| n.saturating_add(c.2));
        out.total = out.total.saturating_add(bytes);
        let Some(last) = chunks.iter().map(|c| c.3).max() else {
            continue;
        };
        if last >= since {
            out.recent = out.recent.saturating_add(bytes);
            out.recent_count += 1;
            oldest = Some(oldest.map_or(last, |o| o.min(last)));
        }
    }
    if let Some(o) = oldest {
        let now: std::time::SystemTime = now.into();
        let secs = now.duration_since(o).map_or(0, |d| d.as_secs());
        let days = secs.div_ceil(86_400).clamp(1, COST_DAYS.unsigned_abs());
        out.recent_days = u32::try_from(days).unwrap_or(1);
    }
    Ok(out)
}

/// A recording, as [`load`] gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    /// Who it belongs to, and since when.
    pub info: Info,
    /// Its events in chunk order, as one JSON array.
    pub events: String,
    /// It has more text than [`MAX_TEXT_BYTES`]: `events` is its beginning.
    pub cut: bool,
}

/// One recording, or `None` if it does not exist (any more).
pub fn load(root: &Path, project: &str, session: &str) -> Result<Option<Loaded>> {
    let dir = session_dir(root, project, session)?;
    match load_dir(&dir, MAX_TEXT_BYTES) {
        Ok(loaded) => Ok(Some(loaded)),
        Err(e) if gone(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

fn load_dir(dir: &Path, limit: u64) -> Result<Loaded> {
    let info: Info = serde_json::from_slice(&fs::read(dir.join("info.json"))?)?;
    let mut out = String::from("[");
    let mut first = true;
    let mut left = limit;
    let mut cut = false;
    for (_, path, _, _) in chunk_files(dir)? {
        let text = chunk_text(&path, left.saturating_add(1))?;
        let Some(rest) = left.checked_sub(text.len() as u64) else {
            cut = true;
            break;
        };
        left = rest;
        let inner = std::str::from_utf8(&text)
            .map_err(|e| std::io::Error::new(ErrorKind::InvalidData, e))?
            .trim();
        let inner = inner
            .strip_prefix('[')
            .and_then(|t| t.strip_suffix(']'))
            .unwrap_or("")
            .trim();
        if inner.is_empty() {
            continue;
        }
        if !first {
            out.push(',');
        }
        out.push_str(inner);
        first = false;
    }
    out.push(']');
    Ok(Loaded {
        info,
        events: out,
        cut,
    })
}

#[cfg(test)]
mod tests;
