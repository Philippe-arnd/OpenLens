//! `openlens backup <dest>`: a consistent copy of the data dir, safe while
//! the server runs (D-015).
//!
//! - `meta.db` is copied with SQLite's `VACUUM INTO`.
//! - Parquet segments, WAL segments and replay chunks are files that are
//!   written once and then only deleted, so they are copied as they are.
//!   A flush (WAL segment to Parquet) or a compaction during the copy could
//!   leave an event in both copies, or in neither, so the file lists are
//!   compared before and after. If they changed, what changed is copied too,
//!   until they are the same. A replay chunk that came meanwhile changes
//!   nothing else: it is in the next backup.
//!
//! - `sourcemaps` (original-source frames of older releases) and `cold`
//!   (markers of the days whose only copy is on S3, D-031) are copied too,
//!   and `cold-manifest.json` lists those days with their S3 prefixes
//!   (#419), empty when there are none.
//! - `icons` (the projects' fetched favicons, #488) are copied too.
//! - The session and secret keys (`.session.key`, `.secret.key`) are left
//!   out on purpose: a backup alone must not open sessions or unseal the
//!   S3 secret and the second factors (#440, SECURITY.md).
//!
//! Restore: stop the server, replace the data dir with the backup, start.
//!
//! `openlens backup --into <dir> [--keep N]` names the copy after the UTC
//! time and keeps the newest N copies in `<dir>` (scheduled backups, e.g. a
//! Kubernetes CronJob: the image has no shell for `date` or cleanup). The
//! copy is made under a hidden name and renamed once it is whole, so a
//! folder with a time for a name is a full copy; `meta.db`, copied last,
//! tells the ones an older version left halfway.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

// `rollups` too: they outlive the events and cannot be rebuilt (D-026).
// `sourcemaps` and `cold` (#419): source frames and S3-only day markers.
// `icons` (#488): the projects' favicons. The key files at the root of the
// data dir are not in any tree, so they never reach a backup.
const TREES: [&str; 7] = [
    "wal",
    "events",
    "replay",
    "rollups",
    "sourcemaps",
    "cold",
    "icons",
];

/// The manifest of the cold days in a backup.
pub const COLD_MANIFEST: &str = "cold-manifest.json";

/// Write [`COLD_MANIFEST`] into `dest` from the `cold` markers copied there.
fn write_cold_manifest(dest: &Path) -> Result<(), String> {
    let days: Vec<serde_json::Value> = crate::cold::cold_days(dest)
        .into_iter()
        .map(|(project, day)| {
            serde_json::json!({
                "project": project,
                "date": day.format("%Y-%m-%d").to_string(),
                "s3_prefix": crate::cold::rel(&project, day),
            })
        })
        .collect();
    let doc = serde_json::json!({
        "version": 1,
        "created": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        "days": days,
    });
    let text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
    fs::write(dest.join(COLD_MANIFEST), text).map_err(|e| format!("{COLD_MANIFEST}: {e}"))
}

/// Every file of the trees under `root`. A folder that cannot be read is an
/// error, never a shorter list: the copy would lack it and look complete.
fn files(root: &Path) -> Result<BTreeSet<PathBuf>, String> {
    use std::io::ErrorKind::NotFound;
    let failed = |dir: &Path, e: std::io::Error| format!("{}: {e}", dir.display());
    let mut out = BTreeSet::new();
    let mut stack: Vec<PathBuf> = TREES.iter().map(|t| root.join(t)).collect();
    while let Some(dir) = stack.pop() {
        // No such folder: a tree not made yet, or a day a compaction or a
        // retention pass removed meanwhile (the list check retries).
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == NotFound => continue,
            Err(e) => return Err(failed(&dir, e)),
        };
        for e in entries {
            let p = match e {
                Ok(e) => e.path(),
                Err(e) if e.kind() == NotFound => break,
                Err(e) => return Err(failed(&dir, e)),
            };
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_none_or(|x| x != "tmp")
                && let Ok(rel) = p.strip_prefix(root)
            {
                out.insert(rel.to_path_buf());
            }
        }
    }
    Ok(out)
}

/// Refuse `what`, which takes `need` bytes, when the volume of `dest` has no
/// room for it. One that does not say its free space (`None`) is tried.
pub fn room(what: &str, need: u64, dest: &Path, space: Option<(u64, u64)>) -> Result<(), String> {
    use openlens_engine::capacity::bytes_text;
    match space {
        Some((free, _)) if need > free => Err(format!(
            "not enough disk space for {what}: it takes {}, and the volume of {} has {} left",
            bytes_text(need),
            dest.display(),
            bytes_text(free),
        )),
        _ => Ok(()),
    }
}

/// Refuse a copy of the data dir `src` that the volume of `dest` has no room
/// for, before it is made: stopped halfway, it has filled the volume, which is
/// often the one that takes the events. No other limit is set here, and a
/// volume that does not say its free space (`None`) is tried.
fn fits(src: &Path, dest: &Path, space: Option<(u64, u64)>) -> Result<(), String> {
    if space.is_none() {
        return Ok(());
    }
    let size = |rel: &Path| fs::metadata(src.join(rel)).map_or(0, |m| m.len());
    let trees: u64 = files(src)?.iter().map(|rel| size(rel)).sum();
    let need = trees + size(Path::new("meta.db"));
    room("the copy", need, dest, space)
        .map_err(|e| format!("{e}. Free some space, or keep fewer copies there"))
}

/// Copy the data dir `src` into `dest`. Returns the number of files copied.
pub fn run(src: &Path, dest: &Path) -> Result<usize, String> {
    run_with(src, dest, crate::disk_space)
}

/// [`run`], with what tells the free space of a volume.
fn run_with(src: &Path, dest: &Path, space: crate::DiskSpace) -> Result<usize, String> {
    let src = fs::canonicalize(src).map_err(|e| format!("data dir {}: {e}", src.display()))?;
    if dest.exists()
        && fs::read_dir(dest)
            .map_err(|e| e.to_string())?
            .next()
            .is_some()
    {
        return Err(format!("{} exists and is not empty", dest.display()));
    }
    fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let dest = fs::canonicalize(dest).map_err(|e| e.to_string())?;
    if TREES.iter().any(|t| dest.starts_with(src.join(t))) || dest == src {
        return Err("the backup cannot go inside the data trees".into());
    }
    fits(&src, &dest, space(&dest))?;
    let mut copied = BTreeMap::new();
    for attempt in 1..=10 {
        if catch_up(&src, &dest, &mut copied)? {
            write_cold_manifest(&dest)?;
            let store = src.join("meta.db");
            if !store.exists() {
                // Nothing was stored yet: the copy has an empty one.
                openlens_meta::Meta::open(&store).map_err(|e| e.to_string())?;
            }
            // As it is: before an upgrade, an older version wrote it.
            openlens_meta::copy_store(&store, &dest.join("meta.db"))
                .map_err(|e| format!("meta.db: {e}"))?;
            return Ok(copied.len() + 2);
        }
        tracing::info!(attempt, "data changed during the backup copy, going on");
    }
    Err("the data kept changing during the copy; try again when ingestion is quieter".into())
}

/// The length and the time of a file: another one that takes its name has
/// others.
type Stamp = (u64, std::time::SystemTime);

/// Give `dest` the files that `src` has now, knowing those `copied` before:
/// only what changed since then is copied, or a large data dir would never
/// be, as a flush changes it every ten seconds. Returns whether no file came
/// or went meanwhile, but for new chunks of replays, which come all the time
/// while visits are recorded: the copy is then of one moment.
fn catch_up(
    src: &Path,
    dest: &Path,
    copied: &mut BTreeMap<PathBuf, Stamp>,
) -> Result<bool, String> {
    let now = files(src)?;
    let gone: Vec<PathBuf> = copied
        .keys()
        .filter(|rel| !now.contains(*rel))
        .cloned()
        .collect();
    for rel in gone {
        fs::remove_file(dest.join(&rel)).map_err(|e| format!("{}: {e}", rel.display()))?;
        // Its folders too, once empty: the one of a day says that it has files.
        for dir in rel.ancestors().skip(1) {
            if dir.as_os_str().is_empty() || fs::remove_dir(dest.join(dir)).is_err() {
                break;
            }
        }
        copied.remove(&rel);
    }
    for rel in &now {
        let (from, to) = (src.join(rel), dest.join(rel));
        // Read before the copy: a file replaced meanwhile is copied again.
        let copy = || -> std::io::Result<Option<Stamp>> {
            let meta = fs::metadata(&from)?;
            let stamp = (meta.len(), meta.modified()?);
            if copied.get(rel) == Some(&stamp) {
                return Ok(None);
            }
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(&from, &to)?;
            if rel.starts_with("replay") {
                // The age of a recording is that of its last chunk.
                let copied = fs::File::options().write(true).open(&to)?;
                copied.set_modified(stamp.1)?;
            }
            Ok(Some(stamp))
        };
        match copy() {
            Ok(None) => {}
            Ok(Some(stamp)) => {
                copied.insert(rel.clone(), stamp);
            }
            // Deleted by a flush or compaction meanwhile: the list says so.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", rel.display())),
        }
    }
    let after = files(src)?;
    let mut came = after.difference(&now);
    Ok(now.is_subset(&after) && came.all(|rel| rel.starts_with("replay")))
}

/// Name of a rotated backup: the UTC time, sortable, safe in paths.
fn stamp(now: chrono::DateTime<chrono::Utc>) -> String {
    now.format("%Y-%m-%dT%H-%M-%SZ").to_string()
}

/// Is `name` one of ours (so rotation never deletes anything else)?
fn is_stamp(name: &str) -> bool {
    chrono::NaiveDateTime::parse_from_str(name, "%Y-%m-%dT%H-%M-%SZ").is_ok()
}

/// Is `p` one of our copies, and whole? `meta.db` is written last.
pub(crate) fn is_copy(p: &Path) -> bool {
    p.file_name().and_then(|n| n.to_str()).is_some_and(is_stamp) && p.join("meta.db").is_file()
}

/// The whole copies in `into`, the oldest first.
pub(crate) fn copies(into: &Path) -> Result<Vec<PathBuf>, String> {
    let mut ours: Vec<PathBuf> = fs::read_dir(into)
        .map_err(|e| format!("{}: {e}", into.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| is_copy(p))
        .collect();
    ours.sort();
    Ok(ours)
}

/// Hours after which what a killed process left halfway is removed: longer
/// than a copy or an upload takes (a protection of the disk).
const LEFTOVER_HOURS: i64 = 24;

/// Is `p` something a backup makes on its way and then renames or removes:
/// a hidden partial copy or archive, or a folder an older version left
/// without its `meta.db`?
fn is_unfinished(p: &Path) -> bool {
    let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if is_stamp(name) {
        return p.is_dir() && matches!(p.join("meta.db").try_exists(), Ok(false));
    }
    name.starts_with('.')
        && name.get(1..21).is_some_and(is_stamp)
        && (name.ends_with(".partial") || name.ends_with(".tar.gz.tmp"))
}

/// Remove from `into` what a killed process left halfway, once it is old
/// enough not to be another process's work.
fn clear_leftovers(into: &Path, now: chrono::DateTime<chrono::Utc>) {
    let Ok(entries) = fs::read_dir(into) else {
        return;
    };
    for p in entries.flatten().map(|e| e.path()) {
        let old = fs::symlink_metadata(&p)
            .and_then(|m| m.modified())
            .is_ok_and(|t| {
                now - chrono::DateTime::<chrono::Utc>::from(t)
                    > chrono::Duration::hours(LEFTOVER_HOURS)
            });
        if !old || !is_unfinished(&p) {
            continue;
        }
        let gone = if p.is_dir() {
            fs::remove_dir_all(&p)
        } else {
            fs::remove_file(&p)
        };
        if let Err(err) = gone {
            tracing::warn!(path = %p.display(), %err, "unfinished backup not removed");
        }
    }
}

/// Back up into `<into>/<UTC time>`, then delete all but the newest `keep`
/// copies there. Returns the new copy, its file count and the removed copies.
/// A copy that fails is removed, and no older one is deleted for it.
pub fn rotate(
    src: &Path,
    into: &Path,
    keep: usize,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<(PathBuf, usize, Vec<PathBuf>), String> {
    if keep == 0 {
        return Err("--keep must be at least 1".into());
    }
    clear_leftovers(into, now);
    // Two starts in the same second (an upgrade, then a rollback) must not
    // collide: take the next free second.
    let mut at = now;
    let mut dest = into.join(stamp(at));
    while dest.exists() || into.join(format!(".{}.partial", stamp(at))).exists() {
        at += chrono::Duration::seconds(1);
        dest = into.join(stamp(at));
    }
    let partial = into.join(format!(".{}.partial", stamp(at)));
    let made = run(src, &partial).and_then(|n| {
        fs::rename(&partial, &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        Ok(n)
    });
    let n = match made {
        Ok(n) => n,
        Err(e) => {
            if let Err(err) = fs::remove_dir_all(&partial)
                && err.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!(path = %partial.display(), %err, "unfinished backup not removed");
            }
            return Err(e);
        }
    };
    let ours = copies(into)?;
    let extra = ours.len().saturating_sub(keep);
    let mut removed = Vec::new();
    for old in ours.into_iter().take(extra) {
        // The new copy is good whatever happens to an old one.
        match fs::remove_dir_all(&old) {
            Ok(()) => removed.push(old),
            Err(err) => tracing::warn!(path = %old.display(), %err, "old backup not removed"),
        }
    }
    Ok((dest, n, removed))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn copies_every_tree_and_the_store_and_refuses_bad_targets() {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        fs::create_dir_all(data.join("events/project=p/date=2026-01-01")).unwrap();
        fs::write(
            data.join("events/project=p/date=2026-01-01/a.parquet"),
            b"x",
        )
        .unwrap();
        fs::create_dir_all(data.join("wal")).unwrap();
        fs::write(data.join("wal/00001.jsonl"), b"{}\n").unwrap();
        fs::write(data.join("wal/00002.tmp"), b"").unwrap();
        fs::create_dir_all(data.join("replay/project=p/s")).unwrap();
        fs::write(data.join("replay/project=p/s/00000.zst"), b"z").unwrap();
        fs::create_dir_all(data.join("rollups/v1/project=p/date=2025-01-01")).unwrap();
        fs::write(
            data.join("rollups/v1/project=p/date=2025-01-01/person_q.parquet"),
            b"r",
        )
        .unwrap();
        fs::create_dir_all(data.join("sourcemaps/project=p/release=r")).unwrap();
        fs::write(
            data.join("sourcemaps/project=p/release=r/app.js.map"),
            b"{}",
        )
        .unwrap();
        fs::create_dir_all(data.join("cold/project=p")).unwrap();
        fs::write(data.join("cold/project=p/date=2025-06-01"), b"a.parquet\n").unwrap();
        fs::create_dir_all(data.join("icons")).unwrap();
        fs::write(data.join("icons/p.img"), b"\x89PNG").unwrap();
        fs::write(data.join("icons/q.tmp"), b"").unwrap();
        fs::write(data.join(".session.key"), [7u8; 32]).unwrap();
        fs::write(data.join(".secret.key"), [9u8; 32]).unwrap();
        let meta = openlens_meta::Meta::open(&data.join("meta.db")).unwrap();
        meta.ensure_default_project(None).unwrap();
        let salt = crate::cookieless::salt(&meta, "2026-12-29");
        meta.set_setting("kept", "in every copy").unwrap();
        drop(meta);

        let out = d.path().join("backup");
        assert_eq!(run(&data, &out).unwrap(), 9);
        // What lasts for one day is not in, not even as deleted bytes.
        let db = fs::read(out.join("meta.db")).unwrap();
        let has = |text: &str| db.windows(text.len()).any(|w| w == text.as_bytes());
        assert!(has("in every copy") && !has(&salt));
        // The icons are in (#488), the keys are not, on purpose.
        assert!(out.join("icons/p.img").exists());
        assert!(!out.join("icons/q.tmp").exists());
        assert!(!out.join(".session.key").exists());
        assert!(!out.join(".secret.key").exists());
        assert!(
            out.join("sourcemaps/project=p/release=r/app.js.map")
                .exists()
        );
        assert!(out.join("cold/project=p/date=2025-06-01").exists());
        let manifest: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(out.join(COLD_MANIFEST)).unwrap()).unwrap();
        assert_eq!(manifest["version"], 1);
        assert_eq!(
            manifest["days"],
            serde_json::json!([{
                "project": "p",
                "date": "2025-06-01",
                "s3_prefix": "events/project=p/date=2025-06-01",
            }])
        );
        assert!(
            out.join("rollups/v1/project=p/date=2025-01-01/person_q.parquet")
                .exists()
        );
        assert!(
            out.join("events/project=p/date=2026-01-01/a.parquet")
                .exists()
        );
        assert!(!out.join("wal/00002.tmp").exists());
        let copy = openlens_meta::Meta::open(&out.join("meta.db")).unwrap();
        assert_eq!(copy.projects().unwrap().len(), 1);

        assert!(run(&data, &out).is_err(), "non-empty target");
        assert!(
            run(&data, &data.join("events/x")).is_err(),
            "inside the data"
        );
        assert!(run(&data, &data.join("cold/x")).is_err(), "inside cold");
    }

    #[test]
    fn a_copy_keeps_the_age_of_the_recordings() {
        let d = tempfile::tempdir().unwrap();
        let (data, out) = (d.path().join("data"), d.path().join("copy"));
        let chunk = "replay/project=p/s1/00000.zst";
        fs::create_dir_all(data.join(chunk).parent().unwrap()).unwrap();
        fs::write(data.join(chunk), "chunk").unwrap();
        let then = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        let file = fs::File::options().write(true).open(data.join(chunk));
        file.unwrap().set_modified(then).unwrap();
        run(&data, &out).unwrap();
        let copied = fs::metadata(out.join(chunk)).unwrap();
        assert_eq!(copied.modified().unwrap(), then);
    }

    /// Recordings write a file every few seconds each. They must not keep a
    /// backup from ending.
    #[test]
    fn a_copy_ends_while_visits_are_recorded() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let d = tempfile::tempdir().unwrap();
        let (data, out) = (d.path().join("data"), d.path().join("copy"));
        let session = data.join("replay/project=p/s1");
        fs::create_dir_all(&session).unwrap();
        fs::write(session.join("0"), "first").unwrap();
        let done = AtomicBool::new(false);
        let made = std::thread::scope(|s| {
            s.spawn(|| {
                for n in 1.. {
                    if done.load(Ordering::SeqCst) {
                        break;
                    }
                    let _ = fs::write(session.join(n.to_string()), "chunk");
                    std::thread::sleep(std::time::Duration::from_micros(100));
                }
            });
            let made = run(&data, &out);
            done.store(true, Ordering::SeqCst);
            made
        });
        made.unwrap();
        assert!(out.join("replay/project=p/s1/0").exists());
    }

    /// The copy made before an upgrade is what a rollback starts from. This
    /// version keeps the webhook of an alert elsewhere.
    #[test]
    fn the_store_of_an_older_version_is_copied_as_it_is() {
        let d = tempfile::tempdir().unwrap();
        let (data, out) = (d.path().join("data"), d.path().join("copy"));
        fs::create_dir(&data).unwrap();
        let old = r#"{"webhook":"https://hook.example/old"}"#;
        let meta = openlens_meta::Meta::open(&data.join("meta.db")).unwrap();
        meta.set_project_setting("shop", "alerts", old).unwrap();
        drop(meta);
        run(&data, &out).unwrap();
        let db = fs::read(out.join("meta.db")).unwrap();
        assert!(db.windows(old.len()).any(|w| w == old.as_bytes()));
    }

    /// A flush changes the files every ten seconds under constant traffic. The
    /// next pass copies what changed and nothing else, so it can end before
    /// the next change, however large the data dir is.
    #[test]
    fn a_copy_goes_on_with_what_changed_meanwhile() {
        let d = tempfile::tempdir().unwrap();
        let (src, dest) = (d.path().join("data"), d.path().join("copy"));
        let segment = |name: &str| format!("events/project=p/date=2026-01-01/{name}.parquet");
        let write = |file: &str, text: &str| {
            let path = src.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write("wal/1.jsonl", "one");
        write(&segment("a"), "a");
        write(&segment("b"), "b");
        let left = "events/project=p/date=2026-01-02";
        write(&format!("{left}/d.parquet"), "d");
        let mut copied = BTreeMap::new();
        assert!(catch_up(&src, &dest, &mut copied).unwrap());
        // It would be "a" again if it was copied again.
        fs::write(dest.join(segment("a")), "not copied again").unwrap();
        write("wal/1.jsonl", "one, two");
        write(&segment("c"), "c");
        fs::remove_file(src.join(segment("b"))).unwrap();
        fs::remove_dir_all(src.join(left)).unwrap();
        assert!(catch_up(&src, &dest, &mut copied).unwrap());
        let read = |file: &str| fs::read_to_string(dest.join(file)).unwrap();
        assert_eq!(read("wal/1.jsonl"), "one, two");
        assert_eq!(read(&segment("a")), "not copied again");
        assert_eq!(read(&segment("c")), "c");
        assert_eq!(files(&dest).unwrap(), files(&src).unwrap());
        assert!(!dest.join(left).exists(), "nor its folder");
    }

    #[test]
    fn rotation_keeps_the_newest_copies_and_nothing_else_is_touched() {
        let src = tempfile::tempdir().unwrap();
        openlens_meta::Meta::open(&src.path().join("meta.db")).unwrap();
        let into = tempfile::tempdir().unwrap();
        fs::create_dir(into.path().join("keep-me")).unwrap();
        let t0 = chrono::DateTime::parse_from_rfc3339("2026-11-20T03:17:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        for d in 0..4 {
            rotate(src.path(), into.path(), 2, t0 + chrono::Duration::days(d)).unwrap();
        }
        let mut names: Vec<String> = fs::read_dir(into.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            ["2026-11-22T03-17-00Z", "2026-11-23T03-17-00Z", "keep-me"]
        );
        assert!(into.path().join("2026-11-23T03-17-00Z/meta.db").exists());
        assert!(rotate(src.path(), into.path(), 0, t0).is_err());
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_failed_copy_leaves_nothing_and_keeps_the_older_ones() {
        let src = tempfile::tempdir().unwrap();
        openlens_meta::Meta::open(&src.path().join("meta.db")).unwrap();
        let into = tempfile::tempdir().unwrap();
        let now = chrono::Utc::now();
        let (good, _, _) = rotate(src.path(), into.path(), 1, now).unwrap();
        // A tree that cannot be listed (this fails for every user).
        fs::write(src.path().join("replay"), b"not a folder").unwrap();
        let err = rotate(
            src.path(),
            into.path(),
            1,
            now + chrono::Duration::minutes(1),
        )
        .unwrap_err();
        assert!(err.contains("replay"), "says which folder: {err}");
        let kept = good.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(names(into.path()), [kept]);
        assert!(good.join("meta.db").exists());
    }

    #[test]
    fn an_unfinished_copy_never_counts_and_goes_after_a_day() {
        let src = tempfile::tempdir().unwrap();
        openlens_meta::Meta::open(&src.path().join("meta.db")).unwrap();
        let into = tempfile::tempdir().unwrap();
        let now = chrono::Utc::now();
        let (good, _, _) = rotate(src.path(), into.path(), 2, now).unwrap();
        // What a killed process leaves: 0.19.0's folder without its store,
        // then a hidden partial copy and a hidden archive.
        let half = into.path().join("2099-01-01T00-00-00Z");
        fs::create_dir_all(half.join("events")).unwrap();
        fs::create_dir(into.path().join(".2026-01-01T00-00-00Z.partial")).unwrap();
        fs::write(into.path().join(".2026-01-01T00-00-00Z.tar.gz.tmp"), b"x").unwrap();
        fs::write(into.path().join(".keep-me.tar.gz.tmp"), b"x").unwrap();
        assert_eq!(copies(into.path()).unwrap(), std::slice::from_ref(&good));

        let soon = now + chrono::Duration::hours(1);
        rotate(src.path(), into.path(), 2, soon).unwrap();
        assert!(good.exists(), "the unfinished one did not take its place");
        assert!(half.exists(), "it could be another process's work");

        let later = now + chrono::Duration::days(3);
        rotate(src.path(), into.path(), 2, later).unwrap();
        assert_eq!(
            names(into.path()),
            [".keep-me.tar.gz.tmp".to_owned(), stamp(soon), stamp(later)]
        );
    }

    #[test]
    fn two_copies_in_the_same_second_do_not_collide() {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        fs::create_dir_all(data.join("wal")).unwrap();
        fs::write(data.join("wal/00001.jsonl"), b"{}\n").unwrap();
        openlens_meta::Meta::open(&data.join("meta.db")).unwrap();
        let into = d.path().join("up");
        let now = chrono::Utc::now();
        let (a, _, _) = rotate(&data, &into, 5, now).unwrap();
        let (b, _, _) = rotate(&data, &into, 5, now).unwrap();
        assert_ne!(a, b);
        // No cold day: the manifest is there, with an empty list.
        let m: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(a.join(COLD_MANIFEST)).unwrap()).unwrap();
        assert_eq!(m["days"], serde_json::json!([]));
        assert!(b.exists());
    }

    /// A copy that cannot fit is refused before its first byte, and one that
    /// just fits is made. The volume may not say what it has left.
    #[test]
    fn a_copy_without_room_is_refused_before_it_starts() {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        fs::create_dir_all(data.join("wal")).unwrap();
        fs::write(data.join("wal/00001.jsonl"), [b'x'; 3000]).unwrap();
        fs::write(data.join("meta.db"), [b'x'; 1000]).unwrap();
        let (short, exact) = (d.path().join("short"), d.path().join("exact"));
        let why = run_with(&data, &short, |_| Some((3999, 1_000_000))).unwrap_err();
        assert!(why.contains("not enough disk space"), "{why}");
        assert_eq!(fs::read_dir(&short).unwrap().count(), 0);

        fs::remove_file(data.join("meta.db")).unwrap();
        run_with(&data, &exact, |_| Some((3000, 1_000_000))).unwrap();
        run_with(&data, &short, |_| None).unwrap();
    }
}
