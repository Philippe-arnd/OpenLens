//! The cold tier (#326, D-031): with S3 set, an event day older than
//! [`COLD_AFTER_DAYS`] lives on S3 only. A day leaves the disk only once
//! its rollups exist and S3 holds every one of its files at the same size,
//! and no other; a marker `cold/project=<p>/date=<d>` names them. Erasing someone
//! brings each cold day back, erases them there and sends it up again, and
//! a person's export brings the project's cold days back first. S3 objects
//! of cold days older than the 400-day retention are deleted (D-015).
//!
//! Every function here runs in the background S3 job or an admin request,
//! with the maintenance lock held by the caller.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use openlens_meta::Forgotten;

use crate::s3::{self, Config, MARK, SENT};

/// Days kept on disk when S3 is set: past every window the dashboard
/// reads raw events for (goals read 112 days).
pub(crate) const COLD_AFTER_DAYS: i64 = 120;

/// The shortest bucket expiration the tier accepts (#417): the 400-day
/// retention, so S3 never drops a day OpenLens still promises to keep.
pub(crate) const MIN_BUCKET_EXPIRY_DAYS: u32 = 400;

/// The owner's opt-in (#417, D-032): off by default. `OPENLENS_S3_COLD`
/// (`on` / `off`) wins over the Storage page.
pub(crate) const OPT_IN: &str = "s3_cold";
/// Why no day moves although the tier is on (empty: nothing in the way).
pub(crate) const BLOCKED: &str = "s3_cold_blocked";

/// Is the cold tier on?
pub(crate) fn enabled(meta: &openlens_meta::Meta) -> bool {
    match std::env::var("OPENLENS_S3_COLD")
        .ok()
        .as_deref()
        .map(str::trim)
    {
        Some("on") => true,
        Some("off") => false,
        _ => meta.setting(OPT_IN).ok().flatten().as_deref() == Some("on"),
    }
}

/// Is the opt-in set by the environment (read-only on the page)?
pub(crate) fn from_env() -> bool {
    std::env::var("OPENLENS_S3_COLD").is_ok_and(|v| matches!(v.trim(), "on" | "off"))
}

/// Why the tier is on but moves nothing, if it is blocked.
pub(crate) fn blocked(meta: &openlens_meta::Meta) -> Option<String> {
    meta.setting(BLOCKED)
        .ok()
        .flatten()
        .filter(|v| !v.is_empty())
}

/// [`offload`], only when the owner opted in and the bucket keeps objects
/// long enough (#417). The bucket's lifecycle rules are read first; when
/// they cannot be read, nothing moves (fail closed). The reason is kept for
/// the Storage page and `/metrics`.
pub(crate) fn offload_checked(
    cfg: &Config,
    root: &Path,
    meta: &openlens_meta::Meta,
    today: NaiveDate,
    hold: &HashSet<String>,
) -> Result<usize, String> {
    if !enabled(meta) {
        let _ = meta.set_setting(BLOCKED, "");
        return Ok(0);
    }
    static ANNOUNCED: std::sync::Once = std::sync::Once::new();
    ANNOUNCED.call_once(|| {
        tracing::warn!(
            "cold tier on: event days older than {COLD_AFTER_DAYS} days live only on S3 (D-031, D-032)"
        );
    });
    let reason = match s3::min_expiration_days(cfg) {
        Ok(Some(d)) if d < MIN_BUCKET_EXPIRY_DAYS => Some(format!(
            "the bucket expires objects after {d} days, under the {MIN_BUCKET_EXPIRY_DAYS}-day retention: no day leaves the disk"
        )),
        Ok(_) => None,
        Err(e) => Some(format!(
            "the bucket's lifecycle rules cannot be read ({e}): no day leaves the disk"
        )),
    };
    let _ = meta.set_setting(BLOCKED, reason.as_deref().unwrap_or(""));
    if let Some(r) = reason {
        tracing::warn!(reason = %r, "cold tier blocked");
        return Ok(0);
    }
    offload(cfg, root, meta, today, hold)
}

/// Days left on S3 by an older version put in order per pass: each one is
/// downloaded, and the pass holds the maintenance lock.
const IN_ORDER_PER_PASS: usize = 20;

/// Where files wait while they come back, inside the data directory.
const STAGE: &str = ".s3-fetch";

/// The first line of a marker whose objects are each a current part of the
/// day, with the page addresses that capture stores now (D-302). Without it
/// (written before 0.20, or rebuilt from S3) an object can be an older
/// version of another one, or hold query strings: the day is put in order
/// before it is trusted ([`put_in_order`]).
const SETTLED: &str = "settled, addresses cleaned";

struct Marker {
    settled: bool,
    names: BTreeSet<String>,
}

fn read_marker(root: &Path, project: &str, day: NaiveDate) -> Result<Option<Marker>, String> {
    match fs::read_to_string(marker(root, project, day)) {
        Ok(text) => Ok(Some(Marker {
            settled: text.lines().next() == Some(SETTLED),
            names: s3::names_in(&text),
        })),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// The files the marker of a day names, none when it is not cold.
pub(crate) fn marked(
    root: &Path,
    project: &str,
    day: NaiveDate,
) -> Result<BTreeSet<String>, String> {
    Ok(read_marker(root, project, day)?
        .map(|m| m.names)
        .unwrap_or_default())
}

/// Write a marker, durable on return (NSEC-02): it must survive a crash
/// before the local day is removed, or the day is lost from the markers
/// while its disk copy is already gone.
fn write_marker(
    root: &Path,
    project: &str,
    day: NaiveDate,
    names: &BTreeSet<String>,
    settled: bool,
) -> Result<(), String> {
    let to = marker(root, project, day);
    let parent = to.parent().ok_or("a marker without a folder")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let mut text = String::new();
    if settled {
        text += SETTLED;
        text.push('\n');
    }
    for n in names {
        text += n;
        text.push('\n');
    }
    let tmp = parent.join(format!(".{day}.tmp"));
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    fs::File::open(&tmp)
        .and_then(|f| f.sync_all())
        .map_err(|e| e.to_string())?;
    fs::rename(&tmp, &to).map_err(|e| e.to_string())?;
    openlens_storage::sync_dir(parent).map_err(|e| e.to_string())
}

/// `(project, day)` of every cold day.
pub(crate) fn cold_days(root: &Path) -> Vec<(String, NaiveDate)> {
    let mut out = Vec::new();
    let Ok(projects) = fs::read_dir(openlens_storage::cold_markers(root)) else {
        return out;
    };
    for p in projects.flatten() {
        let Some(project) = p
            .file_name()
            .to_str()
            .and_then(|n| n.strip_prefix("project="))
            .map(str::to_owned)
        else {
            continue;
        };
        let Ok(days) = fs::read_dir(p.path()) else {
            continue;
        };
        for d in days.flatten() {
            if let Some(day) = day_of(&d.file_name().to_string_lossy()) {
                out.push((project.clone(), day));
            }
        }
    }
    out.sort();
    out
}

pub(crate) fn day_of(name: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(name.strip_prefix("date=")?, "%Y-%m-%d").ok()
}

/// `(project, day)` of every cold day, found on S3 itself rather than
/// from the local markers (NSEC-02): S3 is the source of truth, since a
/// restore or a disk loss leaves the markers behind but not the bucket.
fn s3_cold_days(cfg: &Config) -> Result<Vec<(String, NaiveDate)>, String> {
    let mut out = Vec::new();
    for p in s3::list_prefixes(cfg, "events/")? {
        let Some(project) = p
            .strip_prefix("events/project=")
            .map(|s| s.trim_end_matches('/').to_owned())
        else {
            continue;
        };
        for d in s3::list_prefixes(cfg, &p)? {
            let Some(day) = d.rsplit('/').find(|s| !s.is_empty()).and_then(day_of) else {
                continue;
            };
            out.push((project.clone(), day));
        }
    }
    out.sort();
    Ok(out)
}

/// `(project, day)` of every cold day: the union of the local markers and
/// what S3 itself lists, so a day whose marker was lost (a restore, or the
/// disk failing while the bucket survived) is still found (NSEC-02). Any
/// day S3 has but the markers do not is written back as a marker, so the
/// markers stay a cache of this, rebuilt as they are read rather than only
/// at startup.
pub(crate) fn authoritative_cold_days(
    cfg: &Config,
    root: &Path,
) -> Result<Vec<(String, NaiveDate)>, String> {
    // What S3 still has of a deleted project belongs to no one, not even to
    // a new project of the same id: the copy job deletes it.
    let deleted = |p: &str| crate::purge::copy_pending(root, p);
    let local: HashSet<(String, NaiveDate)> = cold_days(root).into_iter().collect();
    let remote = s3_cold_days(cfg)?;
    for (project, day) in &remote {
        // Already known cold, or still a live local day (S3 also holds
        // every recent day as a plain backup copy, D-016): neither needs
        // its marker rebuilt.
        if local.contains(&(project.clone(), *day))
            || root.join(rel(project, *day)).is_dir()
            || deleted(project)
        {
            continue;
        }
        let names: BTreeSet<String> = s3::objects(cfg, &rel(project, *day))?
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        if names.is_empty() {
            continue;
        }
        write_marker(root, project, *day, &names, false)?;
        tracing::info!(%project, %day, "cold day marker rebuilt from S3");
    }
    let mut days = cold_days(root);
    days.retain(|(p, _)| !deleted(p));
    Ok(days)
}

/// The S3 key prefix of a cold day (also written to backup manifests).
pub(crate) fn rel(project: &str, day: NaiveDate) -> String {
    format!("events/project={project}/date={}", day.format("%Y-%m-%d"))
}

/// Whether the events of `day` are on S3 only, or on their way back from
/// it: [`restore`] brings them one file at a time.
pub(crate) fn is_cold(root: &Path, project: &str, day: NaiveDate) -> bool {
    marker(root, project, day).is_file()
}

fn marker(root: &Path, project: &str, day: NaiveDate) -> PathBuf {
    openlens_storage::cold_marker(root, project, day)
}

/// Move the closed days older than [`COLD_AFTER_DAYS`] to S3: only a day
/// whose rollups exist, whose upload mark matches its files, and of which
/// S3 lists every file at the same size and nothing else. The projects in
/// `hold` wait for the next pass. Returns the days moved.
pub(crate) fn offload(
    cfg: &Config,
    root: &Path,
    meta: &openlens_meta::Meta,
    today: NaiveDate,
    hold: &HashSet<String>,
) -> Result<usize, String> {
    let cutoff = today - chrono::Duration::days(COLD_AFTER_DAYS);
    let (mut moved, mut taken) = (0, 0);
    let Ok(projects) = fs::read_dir(root.join("events")) else {
        return Ok(0);
    };
    for p in projects.flatten() {
        let Some(project) = p
            .file_name()
            .to_str()
            .and_then(|n| n.strip_prefix("project="))
            .map(str::to_owned)
        else {
            continue;
        };
        if hold.contains(&project) || crate::purge::copy_pending(root, &project) {
            continue;
        }
        let Ok(days) = fs::read_dir(p.path()) else {
            continue;
        };
        for d in days.flatten() {
            let Some(day) = day_of(&d.file_name().to_string_lossy()) else {
                continue;
            };
            if day >= cutoff || !openlens_storage::rollup::has(root, &project, day).unwrap_or(false)
            {
                continue;
            }
            match offload_day(cfg, root, meta, (&project, day), &mut taken) {
                Ok(true) => moved += 1,
                Ok(false) => {}
                Err(err) => {
                    tracing::warn!(%project, %day, %err, "this day did not move to S3");
                    if !s3::reachable(cfg) {
                        return Err(err);
                    }
                }
            }
        }
    }
    Ok(moved)
}

/// [`offload`] for one day. `taken` counts the days put in order first.
fn offload_day(
    cfg: &Config,
    root: &Path,
    meta: &openlens_meta::Meta,
    (project, day): (&str, NaiveDate),
    taken: &mut usize,
) -> Result<bool, String> {
    let base = rel(project, day);
    let dir = root.join(&base);
    let local = s3::day_files(&dir)?;
    let uploaded = fs::read_to_string(dir.join(MARK)).unwrap_or_default();
    if local.is_empty() || uploaded != s3::mark(cfg, &s3::listing(&local)) {
        return Ok(false);
    }
    // Events that came late for a day that is cold already: its cold part
    // stays, once in order.
    let mut names = match read_marker(root, project, day)? {
        Some(m) if !m.settled => return Ok(false),
        Some(m) => m.names,
        None => BTreeSet::new(),
    };
    let there = s3::objects(cfg, &base)?;
    if !agrees(root, project, day, &there)? {
        return Ok(false);
    }
    if !local.iter().all(|f| s3::holds(&there, f)) {
        // Sent once, so the mark is wrong: the next copy sends it again.
        tracing::warn!(%project, %day, "S3 does not hold this day; kept on disk");
        remove_if_there(&dir.join(MARK))?;
        return Ok(false);
    }
    names.extend(local.iter().map(|f| s3::name_of(f)));
    let extra: Vec<(String, u64)> = there
        .into_iter()
        .filter(|(n, _)| !names.contains(n))
        .collect();
    if !extra.is_empty() {
        // Older versions sent before 0.19.1, or events this disk lost. What
        // the day lacks comes back; the next copy then deletes the objects.
        // Once: with a key that cannot delete, they stay there.
        let read = s3::sent_names(&dir);
        if *taken < IN_ORDER_PER_PASS && !extra.iter().all(|(n, _)| read.contains(n)) {
            *taken += 1;
            let ids = forgotten(meta, project)?;
            fetch(cfg, root, project, day, &extra)?;
            tidy(root, project, day, &ids)?;
            sent_too(&dir, &extra)?;
            remove_if_there(&dir.join(MARK))?;
        }
        return Ok(false);
    }
    let cleaned = crate::stored_urls::done(meta, project);
    // An import takes the same lock. It deletes the daily tables of a day
    // that is not cold, and nothing makes them again once it is (D-272).
    let unchanged = openlens_query::replacing(|| -> Result<bool, String> {
        let same = s3::day_files(&dir)? == local
            && openlens_storage::rollup::has(root, project, day).map_err(|e| e.to_string())?;
        if same {
            // A day whose addresses could not be cleaned on the disk is
            // cleaned from S3 ([`put_in_order`]).
            write_marker(root, project, day, &names, cleaned)?;
        }
        Ok(same)
    })?;
    if unchanged {
        leave_disk(&dir, &local)?;
    }
    Ok(unchanged)
}

/// Everyone ever forgotten in `project`, each up to their moment (D-301).
fn forgotten(meta: &openlens_meta::Meta, project: &str) -> Result<Forgotten, String> {
    meta.forgotten_since(project, 0).map_err(|e| e.to_string())
}

fn remove_if_there(file: &Path) -> Result<(), String> {
    match fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// Record that the events of `objects` are in the day `dir`: the copy job
/// may delete them on S3 once other files replace them.
fn sent_too(dir: &Path, objects: &[(String, u64)]) -> Result<(), String> {
    let mut sent = s3::sent_names(dir);
    sent.extend(objects.iter().map(|(n, _)| n.clone()));
    s3::write_sent(dir, &sent)
}

/// Remove `checked`, the files S3 holds, from the disk. A file that arrived
/// since they were listed stays, with its folder, and goes up with the next
/// copy.
fn leave_disk(dir: &Path, checked: &[PathBuf]) -> Result<(), String> {
    if !dir.is_dir() {
        return Ok(());
    }
    for f in checked {
        remove_if_there(f)?;
    }
    for mark in [MARK, SENT] {
        remove_if_there(&dir.join(mark))?;
    }
    let left: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .map(|e| e.map(|e| e.path()))
        .collect::<Result<Vec<_>, std::io::Error>>()
        .map_err(|e| e.to_string())?;
    // A `.tmp` is a file being written.
    let ours =
        |f: &PathBuf| s3::name_of(f).starts_with('.') && f.extension().is_none_or(|x| x != "tmp");
    if left.iter().all(ours) {
        for f in &left {
            remove_if_there(f)?;
        }
        // Refused, on purpose, when a file arrived in the meantime.
        let _ = fs::remove_dir(dir);
    }
    if let Some(parent) = dir.parent() {
        openlens_storage::sync_dir(parent).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Project setting: the cold days are free of everyone forgotten before
/// this time (Unix seconds).
const DONE: &str = "cold_erased_at";

/// The cold tier, after the S3 copy (#326, D-031): people forgotten since
/// the last pass are erased from cold days too, then old days move to S3
/// and cold days past retention go. Returns whether a day was
/// changed, moved or removed (#516).
pub(crate) fn run(cfg: &Config, root: &Path, meta: &openlens_meta::Meta) -> bool {
    let Ok(_guard) = crate::privacy::MAINTENANCE.lock() else {
        return false;
    };
    let mut changed = false;
    let now = chrono::Utc::now();
    let projects = match meta.projects() {
        Ok(p) => p,
        Err(err) => {
            tracing::warn!(%err, "cold tier: the projects could not be read; retried next hour");
            return false;
        }
    };
    // Someone forgotten just now may still be in the days on disk, where the
    // erasure waits for this lock: those projects move no day this time.
    let mut hold = HashSet::new();
    for p in projects {
        let since = meta
            .project_setting(&p.id, DONE)
            .ok()
            .flatten()
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(0);
        let ids = meta
            .forgotten_since(&p.id, since)
            .map_err(|e| e.to_string());
        if !ids.as_ref().is_ok_and(Forgotten::is_empty) {
            hold.insert(p.id.clone());
        }
        match erase_forgotten(cfg, root, meta, &p.id, ids, now.timestamp()) {
            Ok(0) => {}
            Ok(n) => {
                changed = true;
                tracing::info!(project = %p.id, events = n, "erased from cold days");
            }
            Err(err) => {
                tracing::warn!(project = %p.id, %err, "cold erasure failed; retried next hour");
            }
        }
    }
    match put_in_order(cfg, root, meta) {
        Ok(0) => {}
        Ok(n) => {
            changed = true;
            tracing::info!(days = n, "cold days left with one version of their events");
        }
        Err(err) => tracing::warn!(%err, "cold tier: putting days in order failed"),
    }
    match offload_checked(cfg, root, meta, now.date_naive(), &hold) {
        Ok(0) => {}
        Ok(n) => {
            changed = true;
            tracing::info!(days = n, "moved old event days to S3");
        }
        Err(err) => tracing::warn!(%err, "cold tier: move to S3 failed"),
    }
    match expire(cfg, root, now.date_naive()) {
        Ok(0) => {}
        Ok(n) => {
            changed = true;
            tracing::info!(days = n, "expired cold days on S3");
        }
        Err(err) => tracing::warn!(%err, "cold tier: expiry failed"),
    }
    changed
}

/// Erase everyone forgotten from the cold days of `project` when `ids`, the
/// people forgotten since the last time, has someone, then move [`DONE`] to
/// `now`. It stays where it is when the list could not be read or a day
/// failed: the next pass starts from the same people.
fn erase_forgotten(
    cfg: &Config,
    root: &Path,
    meta: &openlens_meta::Meta,
    project: &str,
    ids: Result<Forgotten, String>,
    now: i64,
) -> Result<usize, String> {
    let n = if ids?.is_empty() {
        0
    } else {
        erase(cfg, root, project, &forgotten(meta, project)?)?
    };
    let _ = meta.set_project_setting(project, DONE, &now.to_string());
    Ok(n)
}

/// Leave one version of each event, no one forgotten and clean page addresses
/// in the cold days whose marker is not [`SETTLED`], a few per pass. Returns
/// the days rewritten.
fn put_in_order(cfg: &Config, root: &Path, meta: &openlens_meta::Meta) -> Result<usize, String> {
    let (mut n, mut left) = (0, 0);
    for (p, day) in cold_days(root) {
        if n + left >= IN_ORDER_PER_PASS {
            break;
        }
        if crate::purge::copy_pending(root, &p) {
            continue;
        }
        match order_day(cfg, root, meta, &p, day) {
            Ok(done) => n += usize::from(done),
            Err(Failed { why, refused }) => {
                tracing::warn!(project = %p, %day, err = %why, "this cold day was left as it is");
                if refused || !s3::reachable(cfg) {
                    return Err(why);
                }
                // It takes room on the disk until a pass can finish it.
                left += usize::from(root.join(rel(&p, day)).is_dir());
            }
        }
    }
    Ok(n)
}

/// Why a cold day was not rewritten.
struct Failed {
    why: String,
    /// S3 did not delete an object: every other day would come back from
    /// there for nothing, so the pass ends.
    refused: bool,
}

impl From<String> for Failed {
    fn from(why: String) -> Self {
        Self {
            why,
            refused: false,
        }
    }
}

/// [`put_in_order`] for one day; false when there was nothing to rewrite.
fn order_day(
    cfg: &Config,
    root: &Path,
    meta: &openlens_meta::Meta,
    project: &str,
    day: NaiveDate,
) -> Result<bool, Failed> {
    if read_marker(root, project, day)?.is_none_or(|m| m.settled) {
        return Ok(false);
    }
    rewrite(cfg, root, project, day, &forgotten(meta, project)?)?;
    Ok(true)
}

/// Download `wanted`, objects of one day, and join them with the day on
/// disk, one row per event. Nothing changes there until all are here.
fn fetch(
    cfg: &Config,
    root: &Path,
    project: &str,
    day: NaiveDate,
    wanted: &[(String, u64)],
) -> Result<(), String> {
    let base = rel(project, day);
    let stage = root.join(STAGE);
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    let bring = || -> Result<(), String> {
        let mut here = Vec::new();
        for (name, size) in wanted {
            if s3::holds(wanted, &root.join(&base).join(name)) {
                continue;
            }
            let to = stage.join(name);
            s3::get_file(cfg, &format!("{base}/{name}"), &to, *size)?;
            here.push(to);
        }
        openlens_storage::take_back(root, project, day, &here)
            .map(|_| ())
            .map_err(|e| e.to_string())
    };
    let done = bring();
    let _ = fs::remove_dir_all(&stage);
    done
}

/// Whether S3 lists (`there`) every file the marker of a day names. When it
/// does not, but lists a file that neither the marker nor the disk knows,
/// the day was rewritten after this disk was copied (a backup put back,
/// D-285): the marker is written again from S3, to be put in order. Else a
/// part of the day is missing, or this is another destination: an error,
/// with nothing changed.
fn agrees(
    root: &Path,
    project: &str,
    day: NaiveDate,
    there: &[(String, u64)],
) -> Result<bool, String> {
    let mut known = marked(root, project, day)?;
    let Some(gone) = known.iter().find(|n| !there.iter().any(|(o, _)| o == *n)) else {
        return Ok(true);
    };
    let base = rel(project, day);
    let missing = format!("S3 does not list {base}/{gone}");
    let dir = root.join(base);
    known.extend(s3::sent_names(&dir));
    if dir.is_dir() {
        known.extend(s3::day_files(&dir)?.iter().map(|f| s3::name_of(f)));
    }
    if there.iter().all(|(n, _)| known.contains(n)) {
        return Err(missing);
    }
    tracing::warn!(%project, %day, "{missing}: its marker is written again from S3");
    let names = there.iter().map(|(n, _)| n.clone()).collect();
    write_marker(root, project, day, &names, false)?;
    Ok(false)
}

/// The events of a cold day back on the disk; its marker stays, corrected
/// when [`agrees`] finds it out of date. Returns what S3 lists of the day.
fn bring_back(
    cfg: &Config,
    root: &Path,
    project: &str,
    day: NaiveDate,
) -> Result<Vec<(String, u64)>, String> {
    let there = s3::objects(cfg, &rel(project, day))?;
    agrees(root, project, day, &there)?;
    fetch(cfg, root, project, day, &there)?;
    Ok(there)
}

/// What a day that came back from S3 must not keep: the events of `ids`,
/// everyone forgotten in the project, and what capture drops from the address
/// of a page (D-302). Returns the events erased.
fn tidy(root: &Path, project: &str, day: NaiveDate, ids: &Forgotten) -> Result<usize, String> {
    let n = openlens_storage::erase_day(root, project, day, ids).map_err(|e| e.to_string())?;
    openlens_storage::clean_urls_of(root, project, day).map_err(|e| e.to_string())?;
    Ok(n)
}

/// Bring a cold day back to the disk, one row per event and without `ids`,
/// everyone forgotten in the project. Its marker goes: the next copy sends
/// what changed. Returns the events erased.
fn restore(
    cfg: &Config,
    root: &Path,
    project: &str,
    day: NaiveDate,
    ids: &Forgotten,
) -> Result<usize, String> {
    let there = bring_back(cfg, root, project, day)?;
    let n = tidy(root, project, day, ids)?;
    let dir = root.join(rel(project, day));
    if dir.is_dir() {
        sent_too(&dir, &there)?;
        let local = s3::day_files(&dir)?;
        if local.len() == there.len() && local.iter().all(|f| s3::holds(&there, f)) {
            // Uploaded as it is: the copy job need not send it again.
            fs::write(dir.join(MARK), s3::mark(cfg, &s3::listing(&local)))
                .map_err(|e| e.to_string())?;
        } else {
            remove_if_there(&dir.join(MARK))?;
        }
    }
    remove_if_there(&marker(root, project, day))?;
    Ok(n)
}

/// The bytes the cold days of `project` hold on S3.
pub(crate) fn project_bytes(cfg: &Config, root: &Path, project: &str) -> Result<u64, String> {
    let mut n = 0;
    for (p, day) in authoritative_cold_days(cfg, root)? {
        if p == project {
            n += s3::list_sized(cfg, &format!("{}/", rel(&p, day)))?
                .iter()
                .map(|(_, s)| s)
                .sum::<u64>();
        }
    }
    Ok(n)
}

/// Every cold day of `project` back on disk (a person's export reads
/// them), without the people forgotten since they left it. They go back to
/// S3 at the next hourly pass.
pub(crate) fn restore_project(
    cfg: &Config,
    root: &Path,
    meta: &openlens_meta::Meta,
    project: &str,
) -> Result<usize, String> {
    let ids = forgotten(meta, project)?;
    let mut n = 0;
    for (p, day) in authoritative_cold_days(cfg, root)? {
        if p == project {
            restore(cfg, root, &p, day, &ids)?;
            n += 1;
        }
    }
    Ok(n)
}

/// Erase `ids`, everyone forgotten there, from the cold days of `project`
/// ([`rewrite`]). A day that fails does not stop the others, unless S3 does
/// not delete: the first error is returned at the end. Returns the events
/// removed.
pub(crate) fn erase(
    cfg: &Config,
    root: &Path,
    project: &str,
    ids: &Forgotten,
) -> Result<usize, String> {
    let (mut removed, mut failed) = (0, None);
    for (p, day) in authoritative_cold_days(cfg, root)? {
        if p != project {
            continue;
        }
        match rewrite(cfg, root, &p, day, ids) {
            Ok(n) => removed += n,
            Err(Failed { why, refused }) => {
                tracing::warn!(project = %p, %day, err = %why, "a cold day was not rewritten");
                if refused || !s3::reachable(cfg) {
                    return Err(why);
                }
                failed = failed.or(Some(why));
            }
        }
    }
    failed.map_or(Ok(removed), Err)
}

/// Rewrite one cold day without `ids`, everyone forgotten in the project: it
/// comes back, one row per event, and goes up again. New files first; then
/// the marker; then the local files go, since S3 lists them; then the
/// objects they replace are deleted. Returns the events removed.
fn rewrite(
    cfg: &Config,
    root: &Path,
    project: &str,
    day: NaiveDate,
    ids: &Forgotten,
) -> Result<usize, Failed> {
    let base = rel(project, day);
    let dir = root.join(&base);
    // An erasure deletes the daily tables of a day that has events on the
    // disk. They are made again from the whole day, so it stays here until
    // then (D-285).
    if dir.is_dir()
        && !openlens_storage::rollup::has(root, project, day).map_err(|e| e.to_string())?
    {
        return restore(cfg, root, project, day, ids).map_err(Failed::from);
    }
    let there = bring_back(cfg, root, project, day)?;
    let n = tidy(root, project, day, ids)?;
    let local = if dir.is_dir() {
        s3::day_files(&dir)?
    } else {
        Vec::new()
    };
    for f in local.iter().filter(|f| !s3::holds(&there, f)) {
        s3::put_file(cfg, &format!("{base}/{}", s3::name_of(f)), f)?;
    }
    if !local.iter().all(|f| s3::holds(&there, f)) {
        let now = s3::objects(cfg, &base)?;
        if !local.iter().all(|f| s3::holds(&now, f)) {
            return Err(format!("{base}: S3 does not list every file sent").into());
        }
    }
    let names: BTreeSet<String> = local.iter().map(|f| s3::name_of(f)).collect();
    // Not settled while an older version is still there.
    write_marker(root, project, day, &names, false)?;
    leave_disk(&dir, &local)?;
    for (name, _) in there.iter().filter(|(n, _)| !names.contains(n)) {
        s3::delete(cfg, &format!("{base}/{name}")).map_err(|why| Failed { why, refused: true })?;
    }
    if names.is_empty() {
        // No event is left in this day.
        remove_if_there(&marker(root, project, day))?;
    } else {
        write_marker(root, project, day, &names, true)?;
    }
    Ok(n)
}

/// Delete the S3 objects of cold days past the event retention (D-015).
/// Returns the days expired.
pub(crate) fn expire(cfg: &Config, root: &Path, today: NaiveDate) -> Result<usize, String> {
    let cutoff = today - chrono::Duration::days(openlens_storage::EVENT_RETENTION_DAYS);
    let mut n = 0;
    for (p, day) in authoritative_cold_days(cfg, root)? {
        if day >= cutoff {
            continue;
        }
        for (key, _) in s3::list_sized(cfg, &format!("{}/", rel(&p, day)))? {
            s3::delete(cfg, &key)?;
        }
        let _ = fs::remove_file(marker(root, &p, day));
        n += 1;
    }
    Ok(n)
}

#[cfg(test)]
mod tests;
