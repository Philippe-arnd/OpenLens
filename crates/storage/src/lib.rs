//! Write-ahead log, Parquet segments partitioned by project/date,
//! compaction and (later) object-store backends.
//!
//! Layout under the data root:
//!
//! ```text
//! wal/<seq>.jsonl                                        appended + fsynced per batch
//! events/project=<p>/date=<YYYY-MM-DD>/<id>.parquet
//! ```
//!
//! The Hive-style directory names let the query layer prune partitions by
//! project and date without opening files. Partitions are daily: hourly
//! ones multiplied small files (24/day) and made every query slower; the
//! current day is compacted as it grows.
//!
//! Layer: L1 (see `docs/architecture.md`).

mod compaction;
mod disk;
mod erasure;
mod feedback;
pub use feedback::trim_feedback;
mod pending;
mod recent;
pub mod relabel;
pub mod replaced;
mod returned;
mod rewrite;
mod segments;
mod typed;
mod unfinished;
mod wal;
pub use disk::{COST_DAYS, DiskUse, disk_use, tree_bytes};
pub use erasure::{People, clean_urls, clean_urls_of, erase, erase_at, erase_day};
use pending::Logs;
pub use pending::{Pending, Written};
use recent::{Recent, event_key};
pub use returned::take_back;
use rewrite::rewrite_day;
pub use segments::{
    DaySize, SegmentFacts, cold_marker, cold_markers, count_rows, day_sizes, days_without_events,
    first_day, segment_facts, segment_files, written_at,
};
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
pub use typed::names as typed_columns;
pub use wal::Durable;

use arrow::array::{Array, ArrayRef, RecordBatch, StringBuilder, TimestampMicrosecondBuilder};
use arrow::datatypes::{DataType, Field, Schema, SchemaRef, TimeUnit};
use chrono::{DateTime, Utc};
use openlens_event::Event;
use parquet::arrow::ArrowWriter;
use parquet::basic::{Compression, ZstdLevel};
use parquet::file::properties::WriterProperties;

/// Storage errors.
#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    /// Filesystem error.
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    /// Parquet encoding error.
    #[error("parquet: {0}")]
    Parquet(#[from] parquet::errors::ParquetError),
    /// Arrow error.
    #[error("arrow: {0}")]
    Arrow(#[from] arrow::error::ArrowError),
    /// A project id that is not safe to use as a directory name.
    #[error("invalid project id")]
    InvalidProject,
}

pub mod rollup;

/// Result alias.
pub type Result<T> = std::result::Result<T, StorageError>;

/// Check that a project id is a safe directory name: 1–64 chars of
/// `[A-Za-z0-9_-]`.
pub fn valid_project(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Arrow schema of the Parquet files. `project` and `date` are not
/// in the files: they are the partition directories. The typed columns
/// (`vital_*`, #449) come last; files written before them do not have them.
pub fn event_schema() -> SchemaRef {
    let ts = || DataType::Timestamp(TimeUnit::Microsecond, Some("UTC".into()));
    let mut fields = vec![
        Field::new("uuid", DataType::Utf8, false),
        Field::new("event", DataType::Utf8, false),
        Field::new("distinct_id", DataType::Utf8, false),
        Field::new("session_id", DataType::Utf8, true),
        Field::new("timestamp", ts(), false),
        Field::new("received_at", ts(), false),
        Field::new("url", DataType::Utf8, true),
        Field::new("path", DataType::Utf8, true),
        Field::new("feature", DataType::Utf8, true),
        Field::new("role", DataType::Utf8, true),
        Field::new("account", DataType::Utf8, true),
        Field::new("plan", DataType::Utf8, true),
        Field::new("environment", DataType::Utf8, false),
        Field::new("release", DataType::Utf8, true),
        Field::new("flags", DataType::Utf8, true),
        Field::new("properties", DataType::Utf8, false),
    ];
    fields.extend(typed::fields());
    Arc::new(Schema::new(fields))
}

/// Directory holding all event partitions.
pub fn events_dir(root: &Path) -> PathBuf {
    root.join("events")
}

/// Directory of one project's events.
pub fn project_dir(root: &Path, project: &str) -> Result<PathBuf> {
    if !valid_project(project) {
        return Err(StorageError::InvalidProject);
    }
    Ok(events_dir(root).join(format!("project={project}")))
}

/// When to flush the in-memory buffer to Parquet.
#[derive(Debug, Clone, Copy)]
pub struct FlushPolicy {
    /// Flush when this many events are buffered.
    pub max_events: usize,
    /// Flush when the oldest buffered event is this old.
    pub max_age: std::time::Duration,
}

impl Default for FlushPolicy {
    fn default() -> Self {
        Self {
            max_events: 50_000,
            max_age: std::time::Duration::from_secs(10),
        }
    }
}

/// Appends events durably and turns them into Parquet segments.
pub struct Writer {
    durable: Arc<Durable>,
    recent: Recent,
    root: PathBuf,
    policy: FlushPolicy,
    wal: File,
    /// The bytes of `wal` up to the last batch written whole.
    wal_len: u64,
    wal_path: PathBuf,
    wal_seq: u64,
    buffer: Vec<Event>,
    /// How many events at the head of `buffer` a flush could not write
    /// ([`Self::restore`]).
    kept: usize,
    /// The logs of these. `wal` has the others.
    kept_logs: Logs,
    oldest: Option<Instant>,
}

impl Writer {
    /// Open the store at `root`. Any WAL left by a previous run is turned
    /// into Parquet first; returns the writer and the number of recovered
    /// events.
    pub fn open(root: impl Into<PathBuf>, policy: FlushPolicy) -> Result<(Self, usize)> {
        let root = root.into();
        let wal_dir = root.join("wal");
        fs::create_dir_all(&root)?;
        create_dir(&wal_dir)?;
        create_dir(&events_dir(&root))?;
        let (files, swept) = unfinished::sweep(&root);
        if files > 0 {
            tracing::info!(files, "deleted what a crash left half written");
        }
        if let Err(err) = swept {
            tracing::warn!(%err, "some half-written files were not deleted");
        }

        let mut recovered = Vec::new();
        let mut max_seq = 0;
        let mut old_files = Vec::new();
        for entry in fs::read_dir(&wal_dir)? {
            let path = entry?.path();
            let Some(seq) = wal::number(&path) else {
                continue;
            };
            max_seq = max_seq.max(seq);
            recovered.extend(wal::read(&path)?);
            old_files.push(path);
        }
        // Two logs hold the same event when a crash came while one replaced
        // the other.
        let mut seen = HashSet::new();
        recovered.retain(|ev| seen.insert(event_key(ev)));
        let mut recent = Recent::default();
        for ev in &recovered {
            recent.insert(event_key(ev));
        }
        let count = recovered.len();
        let mut pending = Pending {
            root: root.clone(),
            events: recovered,
            kept: count,
            kept_logs: Logs {
                paths: old_files,
                untidy: false,
            },
            logs: Logs::default(),
        };
        let (_, done) = pending.write();
        if count > 0 {
            tracing::info!(count, "recovered events from write-ahead log");
        }
        let wal_seq = max_seq + 1;
        let (wal, wal_path) = wal::start(&wal_dir, wal_seq)?;
        let mut writer = Self {
            durable: Arc::new(Durable::new(&wal)?),
            recent,
            root,
            policy,
            wal,
            wal_len: 0,
            wal_path,
            wal_seq,
            buffer: Vec::new(),
            kept: 0,
            kept_logs: Logs::default(),
            oldest: None,
        };
        if let Err(err) = done {
            // The server starts all the same, and takes events: the next
            // flushes try these again (D-293).
            tracing::error!(events = pending.events.len(), %err, "recovered events not in Parquet");
            writer.restore(pending);
        }
        Ok((writer, count))
    }

    /// Take events that were stored before again, as after a restart: those
    /// of a project were erased, and a file of them can be imported once more
    /// (#1412). What waits to be written is still known.
    pub fn forget_recent(&mut self) {
        self.recent = Recent::default();
        for ev in &self.buffer {
            self.recent.insert(event_key(ev));
        }
    }

    /// Append events. They are on disk (fsynced) when this returns `Ok`.
    /// Events whose uuid was stored recently in their project (a resent batch)
    /// are dropped.
    pub fn append(&mut self, events: &[Event]) -> Result<()> {
        let ticket = self.write(events)?;
        self.durable.wait(ticket)
    }

    /// The first half of [`Writer::append`], to call under the writer's
    /// lock: write the events to the WAL (not yet fsynced) and return a
    /// ticket for [`Durable::wait`], to call after releasing the lock.
    ///
    /// A resent batch whose events are all dropped as duplicates still
    /// gets a ticket covering every write so far, so its 200 waits until
    /// the first copy is on disk.
    pub fn write(&mut self, events: &[Event]) -> Result<u64> {
        if self.durable.is_lost()? {
            self.renew()?;
        }
        let mut keys = HashSet::new();
        let (mut fresh, mut fresh_keys) = (Vec::new(), Vec::new());
        for ev in events {
            let key = event_key(ev);
            if !self.recent.contains(key) && keys.insert(key) {
                fresh.push(ev.clone());
                fresh_keys.push(key);
            }
        }
        if !fresh.is_empty() {
            let mut lines = Vec::new();
            wal::write_lines(&mut lines, &fresh)?;
            if let Err(err) = self.wal.write_all(&lines) {
                self.undo()?;
                return Err(err.into());
            }
            self.wal_len += lines.len() as u64;
            // Only once written: a failed write leaves the uuids unknown,
            // so the client's retry is stored rather than dropped.
            for key in fresh_keys {
                self.recent.insert(key);
            }
            self.buffer.extend(fresh);
            self.oldest.get_or_insert_with(Instant::now);
            return self.durable.wrote();
        }
        self.durable.last()
    }

    /// Take what a refused batch left out of the log: the next one would go
    /// on the same line, and be lost with it.
    fn undo(&mut self) -> Result<()> {
        if self.wal.set_len(self.wal_len).is_err() {
            self.durable.lose()?;
        }
        Ok(())
    }

    /// Go on with a new log that holds what the one in use should, on disk on
    /// return (D-293).
    fn renew(&mut self) -> Result<()> {
        let (wal, path) = wal::start(&self.root.join("wal"), self.wal_seq + 1)?;
        let mut out = BufWriter::new(&wal);
        wal::write_lines(&mut out, &self.buffer[self.kept..])?;
        out.flush()?;
        drop(out);
        wal.sync_data()?;
        let len = wal.metadata()?.len();
        self.durable.move_to(&wal)?;
        self.wal_seq += 1;
        (self.wal, self.wal_len) = (wal, len);
        let old = std::mem::replace(&mut self.wal_path, path);
        if wal::delete(&old).is_err() {
            // The next flush does it.
            self.kept_logs.add(Logs {
                paths: vec![old],
                untidy: true,
            });
        }
        Ok(())
    }

    /// The WAL's group commit, to wait on outside the writer's lock.
    pub fn durable(&self) -> Arc<Durable> {
        self.durable.clone()
    }

    /// Whether the flush policy says it is time to flush. The events that
    /// wait for their day are not a reason to: there may be many of them.
    pub fn should_flush(&self) -> bool {
        self.buffer.len() - self.kept >= self.policy.max_events
            || self
                .oldest
                .is_some_and(|t| t.elapsed() >= self.policy.max_age)
    }

    /// Number of buffered (not yet in Parquet) events.
    pub fn buffered(&self) -> usize {
        self.buffer.len()
    }

    /// Whether events of `project` on the UTC day `day` are not in Parquet
    /// yet.
    pub fn holds(&self, project: &str, day: chrono::NaiveDate) -> bool {
        let of_day = |ev: &Event| ev.project == project && ev.timestamp.date_naive() == day;
        self.buffer.iter().any(of_day)
    }

    /// Write buffered events to Parquet and start a fresh WAL. Returns the
    /// number of events flushed.
    pub fn flush(&mut self) -> Result<usize> {
        let Some(mut pending) = self.take()? else {
            return Ok(0);
        };
        let (written, done) = pending.write();
        if done.is_err() {
            self.restore(pending);
        }
        done.map(|()| written.count())
    }

    /// Give back a [`Pending`] whose write failed: the next flush tries again
    /// with the events that are not in Parquet.
    pub fn restore(&mut self, pending: Pending) {
        let mut events = pending.events;
        self.kept += events.len();
        events.append(&mut self.buffer);
        self.buffer = events;
        self.kept_logs.add(pending.kept_logs);
        self.kept_logs.add(pending.logs);
        if !self.buffer.is_empty() || self.kept_logs.untidy {
            self.oldest.get_or_insert_with(Instant::now);
        }
    }

    /// The first half of a flush, cheap enough to hold the writer's lock
    /// for (#293): take the buffered events and start a fresh WAL. Appends
    /// can go on while [`Pending::write`] turns them into Parquet. If the
    /// process dies in between, the old WAL is still there and is replayed
    /// at the next start.
    pub fn take(&mut self) -> Result<Option<Pending>> {
        if self.buffer.is_empty() && !self.kept_logs.untidy {
            return Ok(None);
        }
        if self.durable.is_lost()? {
            self.renew()?;
        }
        let mut logs = Logs::default();
        // An empty one goes on: only events that wait are tried again.
        if self.wal_len > 0 {
            // Every write so far goes to disk with the old WAL, so the tickets
            // that point to it are covered before syncs move to the new one.
            self.durable.wait(self.durable.last()?)?;
            let (wal, path) = wal::start(&self.root.join("wal"), self.wal_seq + 1)?;
            self.durable.move_to(&wal)?;
            self.wal_seq += 1;
            (self.wal, self.wal_len) = (wal, 0);
            logs.paths = vec![std::mem::replace(&mut self.wal_path, path)];
        }
        self.oldest = None;
        Ok(Some(Pending {
            root: self.root.clone(),
            events: std::mem::take(&mut self.buffer),
            kept: std::mem::take(&mut self.kept),
            kept_logs: std::mem::take(&mut self.kept_logs),
            logs,
        }))
    }
}

type PartitionKey = (String, String);

fn partition_of(ev: &Event) -> PartitionKey {
    (
        ev.project.clone(),
        ev.timestamp.format("%Y-%m-%d").to_string(),
    )
}

fn partition_dir(root: &Path, key: &PartitionKey) -> Result<PathBuf> {
    Ok(project_dir(root, &key.0)?.join(format!("date={}", key.1)))
}

/// The current day is compacted once it holds more segments than this.
pub const TODAY_MAX_SEGMENTS: usize = 24;

/// The most text in one segment, in bytes: an Arrow text column holds 2 GiB
/// at most, and a segment is built in memory.
const SEGMENT_TEXT: usize = 256 * 1024 * 1024;

/// The bytes of the texts of an event.
fn text_len(ev: &Event) -> usize {
    let some = |t: &Option<String>| t.as_ref().map_or(0, String::len);
    let all = [&ev.uuid, &ev.event, &ev.distinct_id, &ev.environment];
    let optional = [
        &ev.session_id,
        &ev.url,
        &ev.path,
        &ev.feature,
        &ev.role,
        &ev.account,
        &ev.plan,
        &ev.release,
        &ev.flags,
    ];
    ev.properties.len()
        + all.iter().map(|t| t.len()).sum::<usize>()
        + optional.into_iter().map(some).sum::<usize>()
}

/// `events` in parts of `max` bytes of text at most; an event longer than
/// that has its own.
fn parts<'a, 'e>(mut events: &'a [&'e Event], max: usize) -> Vec<&'a [&'e Event]> {
    let mut parts = Vec::new();
    while !events.is_empty() {
        let mut size = 0_usize;
        let fit = events
            .iter()
            .take_while(|ev| {
                size = size.saturating_add(text_len(ev));
                size <= max
            })
            .count();
        let (part, rest) = events.split_at(fit.max(1));
        parts.push(part);
        events = rest;
    }
    parts
}

/// Group events by partition and write one segment per partition, or more
/// above [`SEGMENT_TEXT`]. A day that cannot be written keeps no other one
/// from it (D-293). Returns those that
/// were not, and the first error.
fn write_segments(root: &Path, events: &[Event]) -> (HashSet<PartitionKey>, Result<()>) {
    let mut groups: BTreeMap<PartitionKey, Vec<&Event>> = BTreeMap::new();
    for ev in events {
        if !valid_project(&ev.project) {
            tracing::warn!("dropping event with invalid project id");
            continue;
        }
        groups.entry(partition_of(ev)).or_default().push(ev);
    }
    let write = |key: &PartitionKey, evs: &[&Event]| -> Result<()> {
        // Sorted as compaction sorts, so compaction is a streaming merge (#418).
        let dir = partition_dir(root, key)?;
        let mut files: Vec<PathBuf> = Vec::new();
        for part in parts(evs, SEGMENT_TEXT) {
            match to_batch(part).and_then(|batch| write_parquet(&dir, &sorted(&batch)?)) {
                Ok(file) => files.push(file),
                Err(err) => {
                    // All of its rows are written again: none may stay.
                    for file in files {
                        let _ = fs::remove_file(file);
                    }
                    return Err(err);
                }
            }
        }
        Ok(())
    };
    let (mut blocked, mut why) = (HashSet::new(), None);
    for (key, evs) in groups {
        if let Err(err) = write(&key, &evs) {
            if why.is_none() {
                tracing::warn!(project = %key.0, day = %key.1, %err, "events not written to Parquet");
            }
            why = why.or(Some(err));
            blocked.insert(key);
        }
    }
    (blocked, why.map_or(Ok(()), Err))
}

/// Create `dir` and what lacks above it. Each new name is on disk on return:
/// the log of the events in it goes right after.
fn create_dir(dir: &Path) -> Result<()> {
    let Some(parent) = dir.parent().filter(|_| !dir.is_dir()) else {
        return Ok(());
    };
    create_dir(parent)?;
    match fs::create_dir(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists || !dir.is_dir() => Err(e.into()),
        _ => sync_dir(parent),
    }
}

/// Make a directory's entries durable: a `rename` or a removal survives a
/// power cut only once its directory is synced (#292). No-op where
/// directories cannot be opened as files (Windows).
pub fn sync_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

/// Write a batch to `dir/<uuid-v7>.parquet` atomically (temp file + rename),
/// durable on return: the file, its directory entry, and a directory just
/// created in its parent.
fn write_parquet(dir: &Path, batch: &RecordBatch) -> Result<PathBuf> {
    let name = uuid::Uuid::now_v7().to_string();
    write_parquet_as(dir, &name, batch).inspect_err(|_| {
        // Its rows are written again: they must not be there twice.
        let _ = fs::remove_file(dir.join(format!("{name}.parquet")));
    })
}

/// Write a batch to `dir/<name>.parquet` atomically, replacing any file of
/// that name, with the same durability as [`write_parquet`].
pub(crate) fn write_parquet_as(dir: &Path, name: &str, batch: &RecordBatch) -> Result<PathBuf> {
    create_dir(dir)?;
    let tmp = dir.join(format!(".{name}.tmp"));
    let dst = dir.join(format!("{name}.parquet"));
    if let Err(err) = write_tmp(&tmp, batch).and_then(|()| Ok(fs::rename(&tmp, &dst)?)) {
        // On a full disk, each try would leave a piece of a file.
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    sync_dir(dir)?;
    Ok(dst)
}

/// Write a batch to `tmp`, synced on return.
fn write_tmp(tmp: &Path, batch: &RecordBatch) -> Result<()> {
    let file = File::create(tmp)?;
    let mut writer = ArrowWriter::try_new(file, batch.schema(), Some(writer_props()?))?;
    writer.write(batch)?;
    Ok(writer.into_inner()?.sync_all()?)
}

/// How every segment is written. Row groups of 64k rows (not 1M) with
/// page statistics: a query on one event or a short time range reads only
/// the groups that hold it (#326).
fn writer_props() -> Result<WriterProperties> {
    Ok(WriterProperties::builder()
        .set_compression(Compression::ZSTD(ZstdLevel::try_new(3)?))
        .set_max_row_group_row_count(Some(64 * 1024))
        .set_statistics_enabled(parquet::file::properties::EnabledStatistics::Page)
        .build())
}

fn to_batch(events: &[&Event]) -> Result<RecordBatch> {
    let n = events.len();
    let s = |f: &dyn Fn(&Event) -> Option<&str>| -> ArrayRef {
        let mut b = StringBuilder::with_capacity(n, n * 16);
        for ev in events {
            b.append_option(f(ev));
        }
        Arc::new(b.finish())
    };
    let uuid = s(&|e| Some(&e.uuid));
    let event = s(&|e| Some(&e.event));
    let distinct = s(&|e| Some(&e.distinct_id));
    let session = s(&|e| e.session_id.as_deref());
    let url = s(&|e| e.url.as_deref());
    let path = s(&|e| e.path.as_deref());
    let feature = s(&|e| e.feature.as_deref());
    let role = s(&|e| e.role.as_deref());
    let account = s(&|e| e.account.as_deref());
    let plan = s(&|e| e.plan.as_deref());
    let environment = s(&|e| Some(&e.environment));
    let release = s(&|e| e.release.as_deref());
    let flags = s(&|e| e.flags.as_deref());
    let props = s(&|e| Some(&e.properties));
    let ts = |f: &dyn Fn(&Event) -> DateTime<Utc>| -> ArrayRef {
        let mut b = TimestampMicrosecondBuilder::with_capacity(n).with_timezone("UTC");
        for ev in events {
            b.append_value(f(ev).timestamp_micros());
        }
        Arc::new(b.finish())
    };
    let timestamp = ts(&|e| e.timestamp);
    let received = ts(&|e| e.received_at);
    let mut cols = vec![
        uuid,
        event,
        distinct,
        session,
        timestamp,
        received,
        url,
        path,
        feature,
        role,
        account,
        plan,
        environment,
        release,
        flags,
        props,
    ];
    cols.extend(typed::columns(
        events
            .iter()
            .map(|e| (e.event.as_str(), e.properties.as_str())),
    ));
    Ok(RecordBatch::try_new(event_schema(), cols)?)
}

/// Merge each day's segments into one file: closed days as soon as they
/// have more than one segment, the current day once it has more than
/// [`TODAY_MAX_SEGMENTS`]. Returns the number of days compacted.
pub fn compact(root: &Path, project: &str, now: DateTime<Utc>) -> Result<usize> {
    let (days, done) = compact_days(root, project, now);
    done.map(|()| days.len())
}

/// [`compact`], returning the days compacted (#516: the results kept for
/// those days are dropped) and the first error. A day with a file that
/// cannot be read keeps no other one from it.
pub fn compact_days(
    root: &Path,
    project: &str,
    now: DateTime<Utc>,
) -> (Vec<chrono::NaiveDate>, Result<()>) {
    let today = format!("date={}", now.format("%Y-%m-%d"));
    let (mut compacted, mut failed) = (Vec::new(), None);
    let dates = project_dir(root, project).and_then(|dir| segments::listed(&dir));
    let dates = dates.unwrap_or_else(|err| {
        failed = Some(err);
        Vec::new()
    });
    for date in dates.iter().filter(|date| date.is_dir()) {
        let min = if date.file_name().and_then(|s| s.to_str()) == Some(today.as_str()) {
            TODAY_MAX_SEGMENTS + 1
        } else {
            2
        };
        match compaction::compact_dir(date, min) {
            Ok(true) => compacted.extend(segments::day_of(date)),
            Ok(false) => {}
            Err(err) => {
                tracing::warn!(day = %date.display(), %err, "a day was not compacted");
                failed = failed.or(Some(err));
            }
        }
    }
    (compacted, failed.map_or(Ok(()), Err))
}

/// Days a raw click keeps its label and position (#324). After that the
/// day's `click_q`, `label_q` and `scroll_q` rollups hold them; the event
/// row and `$rage` stay.
pub const CLICK_DETAIL_DAYS: i64 = 30;

/// Click properties dropped after [`CLICK_DETAIL_DAYS`].
const CLICK_DETAIL: [&str; 8] = ["$text", "$label", "$tag", "$id", "$href", "$x", "$y", "$vw"];

const TRIMMED: &str = ".clicks-trimmed";

/// Drop the label and position of `$click` events older than
/// [`CLICK_DETAIL_DAYS`], once the day has its rollups. Returns the clicks
/// trimmed. A day is read again only when its files changed, and one that
/// fails does not keep the others from it. Same preconditions as [`erase`].
pub fn trim_clicks(root: &Path, project: &str, now: DateTime<Utc>) -> Result<usize> {
    let pdir = project_dir(root, project)?;
    if !pdir.is_dir() {
        return Ok(0);
    }
    let cutoff = (now - chrono::Duration::days(CLICK_DETAIL_DAYS)).date_naive();
    let (mut total, mut failed) = (0, None);
    for entry in fs::read_dir(&pdir)? {
        let date = entry?.path();
        let Some(day) = date
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(|n| n.strip_prefix("date="))
            .and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
        else {
            continue;
        };
        if !date.is_dir() || day >= cutoff || !rollup::has(root, project, day)? {
            continue;
        }
        let listing = || -> Result<String> {
            let mut names: Vec<String> = fs::read_dir(&date)?
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.ends_with(".parquet"))
                .collect();
            names.sort();
            Ok(names.join("\n"))
        };
        let trim = || -> Result<usize> {
            if fs::read_to_string(date.join(TRIMMED)).ok() == Some(listing()?) {
                return Ok(0);
            }
            let trimmed = rewrite_day(&date, &mut trim_batch)?;
            fs::write(date.join(TRIMMED), listing()?)?;
            Ok(trimmed)
        };
        match trim() {
            Ok(n) => total += n,
            Err(err) => failed = failed.or(Some(err)),
        }
    }
    failed.map_or(Ok(total), Err)
}

/// `batch` with the click detail removed from `$click` properties.
fn trim_batch(b: &RecordBatch) -> Result<(RecordBatch, usize)> {
    let (Some(ev), Some((idx, props))) = (
        b.column_by_name("event")
            .and_then(|c| c.as_any().downcast_ref::<arrow::array::StringArray>()),
        b.schema().index_of("properties").ok().and_then(|i| {
            b.column(i)
                .as_any()
                .downcast_ref::<arrow::array::StringArray>()
                .map(|c| (i, c.clone()))
        }),
    ) else {
        return Ok((b.clone(), 0));
    };
    let mut changed = 0;
    let out: arrow::array::StringArray = (0..b.num_rows())
        .map(|i| {
            if props.is_null(i) {
                return None;
            }
            let raw = props.value(i);
            if ev.is_null(i) || ev.value(i) != "$click" {
                return Some(raw.to_owned());
            }
            let Ok(serde_json::Value::Object(mut m)) = serde_json::from_str(raw) else {
                return Some(raw.to_owned());
            };
            let before = m.len();
            for k in CLICK_DETAIL {
                m.remove(k);
            }
            if m.len() == before {
                return Some(raw.to_owned());
            }
            changed += 1;
            Some(serde_json::Value::Object(m).to_string())
        })
        .collect();
    if changed == 0 {
        return Ok((b.clone(), 0));
    }
    let mut cols = b.columns().to_vec();
    cols[idx] = Arc::new(out) as ArrayRef;
    Ok((RecordBatch::try_new(b.schema(), cols)?, changed))
}

/// `batch` ordered by event then time (#326): each row group then covers a
/// few event names and a short span, so its statistics let a query skip it.
fn sorted(batch: &RecordBatch) -> Result<RecordBatch> {
    let (Some(ev), Some(ts)) = (
        batch.column_by_name("event"),
        batch.column_by_name("timestamp"),
    ) else {
        return Ok(batch.clone());
    };
    let idx = arrow::compute::lexsort_to_indices(
        &[
            arrow::compute::SortColumn {
                values: ev.clone(),
                options: None,
            },
            arrow::compute::SortColumn {
                values: ts.clone(),
                options: None,
            },
        ],
        None,
    )?;
    Ok(arrow::compute::take_record_batch(batch, &idx)?)
}

/// Days of events kept: 400, a little over 13 months, so a month can be
/// compared with the same month a year earlier. Fixed by design (D-015).
pub const EVENT_RETENTION_DAYS: i64 = 400;

/// Delete a project's day partitions older than [`EVENT_RETENTION_DAYS`],
/// and what their rollups say of how each session started. Returns the
/// number of days removed. The caller holds the maintenance lock.
pub fn prune(root: &Path, project: &str, now: DateTime<Utc>) -> Result<usize> {
    let pdir = project_dir(root, project)?;
    let first = (now - chrono::Duration::days(EVENT_RETENTION_DAYS)).date_naive();
    let mut removed = 0;
    if pdir.is_dir() {
        for entry in fs::read_dir(&pdir)? {
            let path = entry?.path();
            // The day as a date: a year before 0 has a sign in its name.
            if path.is_dir() && segments::day_of(&path).is_some_and(|day| day < first) {
                fs::remove_dir_all(&path)?;
                removed += 1;
            }
        }
    }
    // Rollups stay: they hold counts for looking further back (D-026). The
    // days in the cold tier have no events here, and the same limit.
    rollup::forget_starts(root, project, first)?;
    Ok(removed)
}
