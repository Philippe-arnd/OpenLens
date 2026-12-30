//! Scheduled backups from the dashboard (#218): daily or weekly at an
//! hour (UTC), into a local folder, optionally also to the S3 destination
//! as a `.tar.gz`, keeping the newest N in both. History, *Back up now*,
//! download of the latest copy, and an email to the admins of every project
//! on failure (when SMTP is set). `openlens backup` and the Kubernetes CronJob still work.
//!
//! A scheduled backup that fails, or whose hour the server was down, is
//! tried again every hour until it is done or the next one is due; when
//! only the upload failed, only the upload is tried again. The admins get
//! one email for it.

use std::io::{Read, Write};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::PoisonError;
use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::AppState;

/// Hours between two tries of one scheduled backup: each can read the whole
/// data (a protection of the disk and of the S3 endpoint).
const RETRY_HOURS: i64 = 1;

/// The last scheduled backup that was done, and the last one tried.
const LAST: &str = "backup:last";
const TRIED: &str = "backup:tried";

/// The backup settings (all optional: off by default, since a copy takes
/// as much room as the data).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Plan {
    /// `off`, `daily` or `weekly`.
    pub schedule: String,
    /// Hour of day, UTC.
    pub hour: u8,
    /// Day of the week for `weekly`, 1 (Monday) to 7.
    pub weekday: u8,
    /// Copies to keep (local and S3).
    pub keep: usize,
    /// Local folder; empty: `<data dir>/backups`.
    pub dir: String,
    /// Also upload each copy to the S3 destination.
    pub to_s3: bool,
    /// When the schedule was set: no backup is missed before that.
    #[serde(default)]
    pub since: Option<String>,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            schedule: "off".into(),
            hour: 3,
            weekday: 1,
            keep: 7,
            dir: String::new(),
            to_s3: false,
            since: None,
        }
    }
}

impl Plan {
    pub(crate) fn load(meta: &openlens_meta::Meta) -> Self {
        meta.setting("backup:plan")
            .ok()
            .flatten()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default()
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        if !["off", "daily", "weekly"].contains(&self.schedule.as_str()) {
            return Err("schedule: off, daily or weekly".into());
        }
        if self.hour > 23 || !(1..=7).contains(&self.weekday) {
            return Err("hour 0-23 and weekday 1-7".into());
        }
        if !(1..=60).contains(&self.keep) {
            return Err("keep 1 to 60 copies".into());
        }
        if !self.dir.is_empty() && !Path::new(&self.dir).is_absolute() {
            return Err("the folder must be an absolute path".into());
        }
        Ok(())
    }

    pub(crate) fn folder(&self, data_dir: &Path) -> PathBuf {
        if self.dir.is_empty() {
            data_dir.join("backups")
        } else {
            PathBuf::from(&self.dir)
        }
    }

    /// Keep the start of `old`'s schedule, or start at `now` when the
    /// times changed.
    pub(crate) fn start_from(&mut self, old: &Self, now: DateTime<Utc>) {
        let times = |p: &Self| (p.schedule.clone(), p.hour, p.weekday);
        self.since = if times(self) == times(old) {
            old.since.clone()
        } else {
            Some(now.to_rfc3339())
        };
    }

    /// The last time the schedule named, at `now` or before.
    fn occasion(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        use chrono::Datelike;
        let at = now
            .date_naive()
            .and_hms_opt(u32::from(self.hour), 0, 0)?
            .and_utc();
        let days = match self.schedule.as_str() {
            "daily" => i64::from(at > now),
            "weekly" => {
                let today = i64::from(now.weekday().number_from_monday());
                match (today - i64::from(self.weekday)).rem_euclid(7) {
                    0 if at > now => 7,
                    days => days,
                }
            }
            _ => return None,
        };
        Some(at - Duration::days(days))
    }

    /// Is a scheduled run due at `now`, given the last one done? One missed
    /// at its hour stays due. With neither a last one nor a start (a plan
    /// saved by 0.19.0), only within the hour.
    pub(crate) fn due(&self, now: DateTime<Utc>, last: Option<DateTime<Utc>>) -> bool {
        let Some(occasion) = self.occasion(now) else {
            return false;
        };
        match last.max(self.since.as_deref().and_then(parse)) {
            Some(done) => done < occasion,
            None => now - occasion < Duration::hours(1),
        }
    }
}

fn parse(t: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(t).ok().map(|t| t.to_utc())
}

/// A time kept in the store, `None` when there is none.
fn time(meta: &openlens_meta::Meta, key: &str) -> openlens_meta::Result<Option<DateTime<Utc>>> {
    Ok(meta.setting(key)?.as_deref().and_then(parse))
}

/// One run, for the history.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Run {
    pub at: String,
    pub ok: bool,
    pub files: usize,
    pub bytes: u64,
    pub secs: f64,
    pub dest: String,
    pub s3: Option<String>,
    pub error: Option<String>,
    /// `schedule` or `manual`.
    pub how: String,
}

pub(crate) fn history(meta: &openlens_meta::Meta) -> Vec<Run> {
    meta.setting("backup:history")
        .ok()
        .flatten()
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default()
}

/// Store what a run leaves behind. The run itself is over, so a failure
/// goes to the log.
fn keep(meta: &openlens_meta::Meta, key: &str, value: &str) {
    if let Err(err) = meta.set_setting(key, value) {
        tracing::warn!(key, %err, "backup state not stored");
    }
}

fn push_history(meta: &openlens_meta::Meta, run: Run) {
    let mut h = history(meta);
    h.insert(0, run);
    h.truncate(30);
    if let Ok(j) = serde_json::to_string(&h) {
        keep(meta, "backup:history", &j);
    }
}

pub(crate) fn running(state: &AppState) -> bool {
    state.caches.backup_running.load(Ordering::SeqCst)
}

/// Held by the one backup that runs. It is over on every path, a crash too.
struct Running<'a>(&'a AtomicBool);

impl<'a> Running<'a> {
    fn start(state: &'a AppState) -> Option<Self> {
        let flag = &state.caches.backup_running;
        (!flag.swap(true, Ordering::SeqCst)).then(|| Self(flag))
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn dir_size(p: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![p.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(es) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in es.flatten() {
            let path = e.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(m) = e.metadata() {
                total += m.len();
            }
        }
    }
    total
}

/// Run one backup now (blocking). Refuses to start a second one at once.
pub(crate) fn run(state: &AppState, how: &str) -> Result<Run, String> {
    run_from(state, how, None)
}

/// [`run`], or only its upload for `made`: a copy already in the folder,
/// with its number of files.
fn run_from(state: &AppState, how: &str, made: Option<(PathBuf, usize)>) -> Result<Run, String> {
    recorded(state, how, |plan, run| {
        let (dest, files) = match made {
            Some(made) => made,
            None => local(state, &plan.folder(&state.data_dir), plan.keep)?,
        };
        run.files = files;
        run.bytes = dir_size(&dest);
        run.dest = dest.display().to_string();
        if plan.to_s3 {
            let sent = upload(state, &dest, plan.keep);
            run.s3 = Some(sent.map_err(|e| format!("The copy is in the folder. {e}"))?);
        }
        Ok(())
    })
}

/// Run `work`, one at a time, and keep what it did in the history. A crash
/// is a failed run like another: it is there, and it is tried again.
fn recorded(
    state: &AppState,
    how: &str,
    work: impl FnOnce(&Plan, &mut Run) -> Result<(), String>,
) -> Result<Run, String> {
    let Some(_running) = Running::start(state) else {
        return Err("a backup is already running".into());
    };
    let started = std::time::Instant::now();
    let plan = Plan::load(&state.meta);
    let mut run = Run {
        at: String::new(),
        ok: false,
        files: 0,
        bytes: 0,
        secs: 0.0,
        dest: plan.folder(&state.data_dir).display().to_string(),
        s3: None,
        error: None,
        how: how.into(),
    };
    let done = std::panic::catch_unwind(AssertUnwindSafe(|| work(&plan, &mut run)));
    run.error = done
        .unwrap_or_else(|_| Err("It crashed; the server's log says where.".into()))
        .err();
    run.ok = run.error.is_none();
    run.at = Utc::now().to_rfc3339();
    run.secs = started.elapsed().as_secs_f64();
    // Only a good scheduled run moves the schedule on: a failed one is
    // tried again (review of v0.3.0), and one made by hand is an extra.
    if run.ok && how == "schedule" {
        keep(&state.meta, LAST, &run.at);
    }
    push_history(&state.meta, run.clone());
    Ok(run)
}

/// A new copy in `into`, the older ones beyond `keep` removed.
fn local(state: &AppState, into: &Path, keep: usize) -> Result<(PathBuf, usize), String> {
    std::fs::create_dir_all(into).map_err(|e| format!("{}: {e}", into.display()))?;
    if let Err(err) = crate::flush_now(state) {
        // They are in the copy all the same, with the write-ahead log.
        tracing::warn!(%err, "backup made with events that are not in Parquet");
    }
    let (dest, files, _) = crate::backup::rotate(&state.data_dir, into, keep, Utc::now())?;
    Ok((dest, files))
}

/// Send the copy `dest` to S3 as a `.tar.gz`, and return its key.
fn upload(state: &AppState, dest: &Path, keep: usize) -> Result<String, String> {
    let Some((cfg, _)) = crate::s3::configured(&state.meta, &state.data_dir) else {
        return Err("It is not on S3: no destination is set".into());
    };
    let (name, tmp) = beside(dest)?;
    let key = format!("backups/{name}.tar.gz");
    // Streamed from disk, never held in memory (review of v0.3.0).
    archive(dest, &tmp.0)
        .and_then(|()| send_once(&cfg, &key, &tmp.0))
        .map_err(|e| format!("It is not on S3: {e}"))?;
    prune_s3(&cfg, keep)
        .map_err(|e| format!("It is on S3, where the older ones could not be removed: {e}"))?;
    Ok(key)
}

/// Send `file` as `key`, unless S3 holds it: a try that could not remove the
/// older ones has sent it, and the next tries are for those only.
fn send_once(cfg: &crate::s3::Config, key: &str, file: &Path) -> Result<(), String> {
    let size = std::fs::metadata(file).map_err(|e| e.to_string())?.len();
    let there = crate::s3::list_sized(cfg, key).unwrap_or_default();
    if there.iter().any(|(k, s)| k == key && *s == size) {
        return Ok(());
    }
    crate::s3::put_file(cfg, key, file)
}

/// A file removed when this is dropped, on every path.
struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The name of the copy `dir`, and a temporary file next to it for its
/// archive, never the same twice. [`crate::backup::rotate`] removes one
/// that a killed process left.
fn beside(dir: &Path) -> Result<(String, Temp), String> {
    let (Some(into), Some(name)) = (dir.parent(), dir.file_name()) else {
        return Err(format!("{}: not a backup", dir.display()));
    };
    let name = name.to_string_lossy().into_owned();
    let unique = crate::cookieless::random_hex(8);
    let tmp = Temp(into.join(format!(".{name}.{unique}.tar.gz.tmp")));
    Ok((name, tmp))
}

/// The copy `dir` as an open `.tar.gz`, for a download: its file has no
/// name any more, and its room comes back once it is closed.
pub(crate) fn packed(dir: &Path) -> Result<std::fs::File, String> {
    let (_, tmp) = beside(dir)?;
    archive(dir, &tmp.0)?;
    let file = std::fs::File::open(&tmp.0).map_err(|e| e.to_string())?;
    Ok(file)
}

/// Keep the newest `keep` `backups/*.tar.gz` objects on S3.
fn prune_s3(cfg: &crate::s3::Config, keep: usize) -> Result<(), String> {
    let mut keys: Vec<String> = crate::s3::list(cfg, "backups/")?
        .into_iter()
        .filter(|k| k.ends_with(".tar.gz"))
        .collect();
    keys.sort();
    let extra = keys.len().saturating_sub(keep);
    for k in keys.iter().take(extra) {
        crate::s3::delete(cfg, k)?;
    }
    Ok(())
}

/// The newest local copy, if any.
pub(crate) fn latest(state: &AppState) -> Option<PathBuf> {
    let into = Plan::load(&state.meta).folder(&state.data_dir);
    crate::backup::copies(&into).ok()?.pop()
}

/// Write `dir` as a `.tar.gz` at `out` (ustar, with the GNU forms for a
/// long name or a large file; names under the copy's own folder name). Only
/// the server's user can read it: it holds the whole store.
pub(crate) fn archive(dir: &Path, out: &Path) -> Result<(), String> {
    let root = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "backup".into());
    let f = crate::secrets::private_file(out).map_err(|e| e.to_string())?;
    let mut gz = flate2::write::GzEncoder::new(f, flate2::Compression::fast());
    let mut stack = vec![dir.to_path_buf()];
    let mut files = Vec::new();
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).map_err(|e| e.to_string())? {
            let p = e.map_err(|e| e.to_string())?.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                files.push(p);
            }
        }
    }
    files.sort();
    for p in files {
        let rel = p.strip_prefix(dir).map_err(|e| e.to_string())?;
        let name = format!("{root}/{}", rel.to_string_lossy().replace('\\', "/"));
        let failed = |e: std::io::Error| format!("{name}: {e}");
        // Streamed: a file can be larger than the memory.
        let file = std::fs::File::open(&p).map_err(failed)?;
        let meta = file.metadata().map_err(failed)?;
        let (size, written) = (meta.len(), meta.modified().map_err(failed)?);
        let at = DateTime::<Utc>::from(written).timestamp();
        gz.write_all(&tar_head(&name, size, at)).map_err(failed)?;
        let sent = std::io::copy(&mut file.take(size), &mut gz).map_err(failed)?;
        if sent != size {
            return Err(format!("{name}: it became shorter while it was read"));
        }
        gz.write_all(padding(size)).map_err(failed)?;
    }
    gz.write_all(&[0u8; 1024]).map_err(|e| e.to_string())?;
    gz.finish().map_err(|e| e.to_string())?;
    Ok(())
}

/// The zeros that fill the last block of `size` bytes.
fn padding(size: u64) -> &'static [u8] {
    static ZEROS: [u8; 512] = [0; 512];
    let used = usize::try_from(size % 512).unwrap_or(0);
    if used == 0 { &[] } else { &ZEROS[used..] }
}

/// The last character boundary of `s` at `max` bytes or before: a byte
/// index inside a multi-byte character would panic (review of v0.3.0).
fn boundary(s: &str, max: usize) -> usize {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    end
}

/// `name` as the ustar prefix (155 bytes at most) and name (100 at most),
/// `None` when it does not fit.
fn tar_name(name: &str) -> Option<(&str, &str)> {
    if name.len() <= 100 {
        return Some(("", name));
    }
    let cut = name[..boundary(name, 156)].rfind('/')?;
    let base = &name[cut + 1..];
    (base.len() <= 100).then_some((&name[..cut], base))
}

/// What goes before a file's bytes: its header, after a GNU long-name entry
/// when the name does not fit in it. `at` is when the file was written.
fn tar_head(name: &str, size: u64, at: i64) -> Vec<u8> {
    if let Some((prefix, base)) = tar_name(name) {
        return tar_header(prefix, base, size, b'0', at).to_vec();
    }
    let long = name.len() as u64 + 1;
    let mut out = tar_header("", "././@LongLink", long, b'L', at).to_vec();
    out.extend_from_slice(name.as_bytes());
    out.push(0);
    out.extend_from_slice(padding(long));
    let short = &name[..boundary(name, 100)];
    out.extend_from_slice(&tar_header("", short, size, b'0', at));
    out
}

/// One header block; `prefix` and `base` fit ([`tar_name`]).
fn tar_header(prefix: &str, base: &str, size: u64, kind: u8, at: i64) -> [u8; 512] {
    let mut h = [0u8; 512];
    let put = |h: &mut [u8; 512], at: usize, s: &[u8]| h[at..at + s.len()].copy_from_slice(s);
    put(&mut h, 0, base.as_bytes());
    put(&mut h, 100, b"0000644\0");
    put(&mut h, 108, b"0000000\0");
    put(&mut h, 116, b"0000000\0");
    if size < 1 << 33 {
        put(&mut h, 124, format!("{size:011o}\0").as_bytes());
    } else {
        // Over 11 octal digits (8 GiB): the base-256 form.
        h[124] = 0x80;
        put(&mut h, 128, &size.to_be_bytes());
    }
    put(&mut h, 136, format!("{:011o}\0", at.max(0)).as_bytes());
    put(&mut h, 148, b"        ");
    h[156] = kind;
    put(&mut h, 257, b"ustar\0");
    put(&mut h, 263, b"00");
    put(&mut h, 345, prefix.as_bytes());
    let sum: u32 = h.iter().map(|b| u32::from(*b)).sum();
    put(&mut h, 148, format!("{sum:06o}\0 ").as_bytes());
    h
}

/// The emails of the admins of every project: a backup holds them all, and
/// the page that shows it is theirs.
fn admins(users: Vec<openlens_meta::User>) -> Vec<String> {
    users
        .into_iter()
        .filter(|u| u.role == "admin" && !u.disabled && u.projects.is_none())
        .map(|u| u.email)
        .collect()
}

/// Called every minute by the background loop: run a due scheduled backup
/// in the background, and email these admins when it fails.
pub(crate) async fn tick(state: &AppState) {
    tick_at(state, Utc::now()).await;
}

async fn tick_at(state: &AppState, now: DateTime<Utc>) {
    let plan = Plan::load(&state.meta);
    let Some(occasion) = plan.occasion(now) else {
        return;
    };
    let (Ok(last), Ok(stored)) = (time(&state.meta, LAST), time(&state.meta, TRIED)) else {
        return;
    };
    if running(state) || !plan.due(now, last) {
        return;
    }
    {
        let mut tried = state
            .caches
            .backup_tried
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let before = stored.max(*tried);
        if before.is_some_and(|t| t >= occasion && now - t < Duration::hours(RETRY_HOURS)) {
            return;
        }
        *tried = Some(now);
    }
    keep(&state.meta, TRIED, &now.to_rfc3339());
    // What this occasion's earlier tries left: a whole copy to upload.
    let failed: Vec<Run> = history(&state.meta)
        .into_iter()
        .filter(|r| r.how == "schedule" && !r.ok && parse(&r.at).is_some_and(|t| t >= occasion))
        .collect();
    let folder = plan.folder(&state.data_dir);
    let made = failed
        .iter()
        .map(|r| (PathBuf::from(&r.dest), r.files))
        .find(|(p, _)| p.parent() == Some(folder.as_path()) && crate::backup::is_copy(p));
    let st = state.clone();
    let Ok(Ok(r)) = tokio::task::spawn_blocking(move || run_from(&st, "schedule", made)).await
    else {
        return;
    };
    if r.ok {
        tracing::info!(files = r.files, bytes = r.bytes, "scheduled backup done");
        return;
    }
    tracing::warn!(error = ?r.error, "scheduled backup failed; will retry in an hour");
    if !failed.is_empty() {
        return;
    }
    if let Some((url, from)) = crate::digest::login_mail() {
        let admins = admins(state.meta.users().unwrap_or_default());
        if !admins.is_empty() {
            let body = format!(
                "The scheduled OpenLens backup failed at {}:\n\n{}\n\nIt is tried again every hour. See Settings → Storage and backups.",
                r.at,
                r.error.unwrap_or_default()
            );
            let _ = crate::digest::send_mail(
                &url,
                &from,
                &admins,
                "OpenLens: backup failed",
                &body,
                None,
            )
            .await;
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn a_failed_backup_is_told_to_the_admins_of_every_project() {
        let meta = openlens_meta::Meta::in_memory().unwrap();
        let email = |who: &str| format!("{who}{}example.com", '\u{40}');
        let shop = ["shop".to_owned()];
        for (who, role, only) in [
            ("all", "admin", None),
            ("shop", "admin", Some(&shop[..])),
            ("viewer", "viewer", None),
        ] {
            meta.upsert_user(&email(who), role, only).unwrap();
        }
        assert_eq!(admins(meta.users().unwrap()), [email("all")]);
    }

    #[test]
    fn a_plan_is_due_once_at_its_hour() {
        let p = Plan {
            schedule: "daily".into(),
            hour: 3,
            ..Plan::default()
        };
        let at = |d, h, m| chrono::Utc.with_ymd_and_hms(2026, 11, d, h, m, 0).unwrap();
        assert!(p.due(at(23, 3, 0), None));
        assert!(!p.due(at(23, 4, 0), None));
        assert!(!p.due(at(23, 3, 30), Some(at(23, 3, 0))));
        assert!(p.due(at(24, 3, 0), Some(at(23, 3, 0))));
        let w = Plan {
            schedule: "weekly".into(),
            weekday: 1,
            ..p.clone()
        };
        assert!(w.due(at(23, 3, 0), None), "2026-11-23 is a Monday");
        assert!(!w.due(at(24, 3, 0), None));
        assert!(!Plan::default().due(at(23, 3, 0), None));
        assert!(
            Plan {
                keep: 0,
                ..Plan::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            Plan {
                dir: "rel".into(),
                ..Plan::default()
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn a_missed_backup_stays_due_and_one_by_hand_cancels_nothing() {
        let at = |d, h, m| Utc.with_ymd_and_hms(2026, 11, d, h, m, 0).unwrap();
        // Mondays at 3:00; the 23rd is one. The last scheduled one was on
        // the 16th, whatever was made by hand since.
        let mut w = Plan {
            schedule: "weekly".into(),
            ..Plan::default()
        };
        assert!(!w.due(at(22, 3, 0), Some(at(16, 3, 1))));
        assert!(!w.due(at(23, 2, 59), Some(at(16, 3, 1))));
        assert!(w.due(at(23, 3, 0), Some(at(16, 3, 1))));
        assert!(w.due(at(24, 9, 0), Some(at(16, 3, 1))), "down on Monday");
        assert!(!w.due(at(24, 9, 0), Some(at(23, 3, 1))));
        // A new schedule has missed nothing yet, and other changes keep
        // its start.
        w.start_from(&Plan::default(), at(24, 9, 0));
        assert!(!w.due(at(24, 9, 1), Some(at(16, 3, 1))));
        assert!(w.due(at(30, 3, 0), Some(at(16, 3, 1))));
        let mut to_s3 = Plan {
            to_s3: true,
            since: None,
            ..w.clone()
        };
        to_s3.start_from(&w, at(25, 9, 0));
        assert_eq!(to_s3.since, w.since);
    }

    fn state(dir: &Path) -> AppState {
        let (writer, _) =
            openlens_storage::Writer::open(dir, openlens_storage::FlushPolicy::default()).unwrap();
        AppState {
            meta: std::sync::Arc::new(openlens_meta::Meta::in_memory().unwrap()),
            writer: std::sync::Arc::new(std::sync::Mutex::new(writer)),
            query: openlens_query::QueryEngine::new(dir, openlens_query::Limits::default()),
            data_dir: dir.to_path_buf(),
            admin_token_hash: "x".into(),
            session_key: "k".into(),
            boards: Default::default(),
            flushing: Default::default(),
            metrics: Default::default(),
            disk_space: crate::disk_space,
            session_gen: Default::default(),
            caches: Default::default(),
        }
    }

    /// A day that cannot be written does not stop the backups: its events are
    /// in the copy of the write-ahead log (D-293).
    #[tokio::test]
    async fn a_backup_has_the_events_that_cannot_be_written() {
        let d = tempfile::tempdir().unwrap();
        let state = state(d.path());
        // A file where the project's directory should be.
        std::fs::write(d.path().join("events/project=p"), "").unwrap();
        let event = crate::jobs_tests::view("p", Utc::now().date_naive());
        state.writer.lock().unwrap().append(&[event]).unwrap();
        let made = run(&state, "manual").unwrap();
        assert!(made.ok, "{:?}", made.error);
        let policy = openlens_storage::FlushPolicy::default();
        let (_, in_the_log) = openlens_storage::Writer::open(&made.dest, policy).unwrap();
        assert_eq!(in_the_log, 1);
    }

    #[test]
    fn a_backup_that_crashes_is_in_the_history_and_does_not_stop_the_next() {
        let d = tempfile::tempdir().unwrap();
        let state = state(d.path());
        let crashed = recorded(&state, "schedule", |_, _| {
            assert!(running(&state) && run(&state, "manual").is_err());
            panic!("as a bug would")
        });
        assert!(crashed.unwrap().error.unwrap().contains("crashed"));
        assert!(!history(&state.meta)[0].ok);
        assert!(state.meta.setting(LAST).unwrap().is_none(), "still due");
        assert!(!running(&state));
        assert!(run(&state, "manual").unwrap().ok);
    }

    #[tokio::test]
    async fn a_failed_upload_is_tried_again_hourly_with_the_same_copy() {
        use chrono::Timelike;
        let d = tempfile::tempdir().unwrap();
        let state = state(d.path());
        let sealed = crate::secrets::seal(d.path(), "s").unwrap();
        state
            .meta
            .set_settings(&[
                ("s3:bucket", "b"),
                ("s3:access_key", "ak"),
                ("s3:secret", sealed.as_str()),
                // Nothing listens there.
                ("s3:endpoint", "http://127.0.0.1:1"),
            ])
            .unwrap();
        // Due since 3 hours or so, so the whole test is on one occasion.
        let now = Utc::now();
        let mut plan = Plan {
            schedule: "daily".into(),
            hour: u8::try_from((now - Duration::hours(3)).hour()).unwrap(),
            keep: 1,
            to_s3: true,
            since: Some((now - Duration::days(2)).to_rfc3339()),
            ..Plan::default()
        };
        let save = |p: &Plan| {
            let j = serde_json::to_string(p).unwrap();
            state.meta.set_setting("backup:plan", &j).unwrap();
        };
        save(&plan);
        let copies = || crate::backup::copies(&d.path().join("backups")).unwrap();
        // One of an earlier night: the new copy takes its place, once.
        std::fs::create_dir_all(d.path().join("backups/2020-01-01T03-00-00Z")).unwrap();
        std::fs::write(d.path().join("backups/2020-01-01T03-00-00Z/meta.db"), b"").unwrap();

        tick_at(&state, now).await;
        let first = history(&state.meta);
        assert_eq!(first.len(), 1);
        assert!(!first[0].ok && first[0].error.is_some());
        let copy = copies();
        assert_eq!(copy.len(), 1);
        assert_eq!(first[0].dest, copy[0].display().to_string());

        // The next minutes wait, also after a restart (nothing in memory).
        tick_at(&state, now + Duration::minutes(1)).await;
        *state.caches.backup_tried.lock().unwrap() = None;
        tick_at(&state, now + Duration::minutes(2)).await;
        assert_eq!(history(&state.meta).len(), 1);

        tick_at(&state, now + Duration::minutes(61)).await;
        assert_eq!(history(&state.meta).len(), 2);
        assert_eq!(copies(), copy, "the same copy, no new one");
        let folder = std::fs::read_dir(d.path().join("backups")).unwrap();
        assert_eq!(folder.count(), 1, "no archive is left");
        assert!(state.meta.setting(LAST).unwrap().is_none());

        // One made by hand does not count as the scheduled one, which is
        // done at its next try.
        plan.to_s3 = false;
        save(&plan);
        run(&state, "manual").unwrap();
        assert!(state.meta.setting(LAST).unwrap().is_none());
        tick_at(&state, now + Duration::minutes(122)).await;
        assert!(state.meta.setting(LAST).unwrap().is_some());
        let done = history(&state.meta);
        assert!(done[0].ok && done[0].how == "schedule");
        tick_at(&state, now + Duration::minutes(190)).await;
        assert_eq!(history(&state.meta).len(), done.len());
    }

    /// A key that may not delete: the copy is on S3, and the tries that
    /// follow do not send it again.
    #[test]
    fn a_copy_that_s3_holds_is_not_sent_again() {
        let d = tempfile::tempdir().unwrap();
        let state = state(d.path());
        let (url, store) = crate::cold::tests::store::fake_store();
        let sealed = crate::secrets::seal(d.path(), "s").unwrap();
        let s3 = [
            ("s3:bucket", "b"),
            ("s3:access_key", "ak"),
            ("s3:secret", sealed.as_str()),
            ("s3:endpoint", url.as_str()),
        ];
        state.meta.set_settings(&s3).unwrap();
        let copy = d.path().join("backups/2026-11-23T03-00-00Z");
        std::fs::create_dir_all(&copy).unwrap();
        std::fs::write(copy.join("meta.db"), b"db").unwrap();
        let find = |date: &str| {
            let all = store.lock().unwrap();
            let key = all.keys().find(|k| k.contains(date)).cloned();
            key.map(|k| (all[&k].clone(), k))
        };
        upload(&state, &copy, 1).unwrap();
        let (sent, key) = find("2026-11-23").unwrap();
        // One with the same size takes its place: sent again, it would go.
        let other = vec![0; sent.len()];
        let older = key.replace("2026-11-23", "2020-01-01");
        for (k, v) in [
            (key, other.clone()),
            (older, sent),
            ("__keep__".into(), vec![]),
        ] {
            store.lock().unwrap().insert(k, v);
        }
        let refused = upload(&state, &copy, 1).unwrap_err();
        assert!(refused.contains("older ones"), "{refused}");
        store.lock().unwrap().remove("__keep__");
        upload(&state, &copy, 1).unwrap();
        assert!(find("2020-01-01").is_none());
        assert_eq!(find("2026-11-23").unwrap().0, other);
    }

    /// The bytes inside a `.tar.gz`.
    fn unzipped(f: std::fs::File) -> Vec<u8> {
        let mut raw = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(f), &mut raw).unwrap();
        raw
    }

    /// The files of a tar as a reader sees them: name and content.
    fn untar(raw: &[u8]) -> Vec<(String, Vec<u8>)> {
        let text = |b: &[u8]| {
            let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
            String::from_utf8(b[..end].to_vec()).unwrap()
        };
        let (mut at, mut long, mut out) = (0, None, Vec::new());
        while raw[at] != 0 {
            let h = &raw[at..at + 512];
            let size = usize::from_str_radix(&text(&h[124..136]), 8).unwrap();
            let data = &raw[at + 512..at + 512 + size];
            at += 512 + size.div_ceil(512) * 512;
            if h[156] == b'L' {
                long = Some(text(data));
                continue;
            }
            let (prefix, base) = (text(&h[345..500]), text(&h[..100]));
            let short = if prefix.is_empty() {
                base
            } else {
                format!("{prefix}/{base}")
            };
            out.push((long.take().unwrap_or(short), data.to_vec()));
        }
        out
    }

    #[test]
    fn names_of_any_length_are_archived_whole() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("2026-11-23T03-00-00Z");
        // A map's name can have 132 bytes, and a release makes a long path.
        let names = [
            format!("sourcemaps/project=p/release=r/{}.js.map", "m".repeat(121)),
            format!("sourcemaps/project=p/release={}/a.js.map", "é".repeat(90)),
            format!("sourcemaps/project=p/release={}/b.js.map", "r".repeat(80)),
            "z.txt".to_owned(),
        ];
        for (i, n) in names.iter().enumerate() {
            let p = src.join(n);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            // Sizes on each side of a block.
            std::fs::write(p, vec![b'x'; 511 + i]).unwrap();
        }
        let raw = unzipped(packed(&src).unwrap());
        let mut found = untar(&raw);
        found.sort();
        let mut want: Vec<(String, Vec<u8>)> = names
            .iter()
            .enumerate()
            .map(|(i, n)| (format!("2026-11-23T03-00-00Z/{n}"), vec![b'x'; 511 + i]))
            .collect();
        want.sort();
        assert_eq!(found, want);
        // The archive has no name left on the disk.
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_file_over_8_gib_keeps_its_size_in_the_header() {
        let most = (1u64 << 33) - 1;
        let head = |size: u64| tar_header("", "a", size, b'0', 0);
        assert_eq!(&head(most)[124..136], b"77777777777\0");
        let h = head(most + 1);
        assert_eq!(h[124], 0x80, "the base-256 mark");
        assert_eq!(h[125..128], [0, 0, 0]);
        assert_eq!(h[128..136], (most + 1).to_be_bytes());
    }

    #[cfg(unix)]
    #[test]
    fn an_archive_is_for_the_server_only_and_goes_when_it_fails() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("2026-11-23T03-00-00Z");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("meta.db"), b"db").unwrap();
        let out = d.path().join("x.tar.gz");
        archive(&src, &out).unwrap();
        let mode = std::fs::metadata(&out).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "{mode:o}");
        std::fs::remove_file(&out).unwrap();
        // A file that cannot be opened, whoever runs this.
        std::os::unix::fs::symlink("loop", src.join("loop")).unwrap();
        assert!(packed(&src).is_err());
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
    }

    #[test]
    fn archives_a_copy_as_tar_gz() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("2026-11-23T03-00-00Z");
        std::fs::create_dir_all(src.join("events/project=p")).unwrap();
        std::fs::write(src.join("events/project=p/a.parquet"), b"hello").unwrap();
        std::fs::write(src.join("meta.db"), b"db").unwrap();
        let first = std::fs::File::options()
            .write(true)
            .open(src.join("events/project=p/a.parquet"));
        let then = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        first.unwrap().set_modified(then).unwrap();
        let out = d.path().join("x.tar.gz");
        archive(&src, &out).unwrap();
        let mut raw = Vec::new();
        std::io::Read::read_to_end(
            &mut flate2::read::GzDecoder::new(std::fs::File::open(&out).unwrap()),
            &mut raw,
        )
        .unwrap();
        assert_eq!(raw.len() % 512, 0);
        let written = format!("{:011o}\0", 1_700_000_000);
        assert_eq!(&raw[136..148], written.as_bytes(), "when it was written");
        let text = String::from_utf8_lossy(&raw);
        assert!(text.contains("2026-11-23T03-00-00Z/events/project=p/a.parquet"));
        assert!(text.contains("hello") && text.contains("ustar"));
        let sum: u32 = raw[..512]
            .iter()
            .enumerate()
            .map(|(i, b)| {
                if (148..156).contains(&i) {
                    32
                } else {
                    u32::from(*b)
                }
            })
            .sum();
        let stored =
            u32::from_str_radix(String::from_utf8_lossy(&raw[148..154]).trim(), 8).unwrap();
        assert_eq!(sum, stored, "checksum");
    }
}
