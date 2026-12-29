//! The copy job: closed days and the day's metadata snapshot go up, and what
//! they replace is deleted there (D-016, D-270).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::{Config, delete, list_sized, put_file, reachable};

/// In a day directory, what was last uploaded and where to ([`mark`]).
pub(crate) const MARK: &str = ".s3-uploaded";
/// In a day directory of events, the names S3 may hold: every file sent, up
/// to its deletion there. The proof that an object is an older version of
/// what the disk holds, and not data that only S3 has.
pub(crate) const SENT: &str = ".s3-sent";

/// The Parquet files of a local day, sorted, without those that a new one is
/// replacing. A folder that cannot be read whole is an error: a missing name
/// here deletes an object there.
pub(crate) fn day_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let all: Result<Vec<PathBuf>, std::io::Error> =
        fs::read_dir(dir).and_then(|day| day.map(|e| e.map(|e| e.path())).collect());
    let all = all.map_err(|e| e.to_string())?;
    let mut files = openlens_storage::replaced::current(all).map_err(|e| e.to_string())?;
    files.sort();
    Ok(files)
}

pub(crate) fn name_of(file: &Path) -> String {
    file.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The names of `files`, one per line.
pub(crate) fn listing(files: &[PathBuf]) -> String {
    files.iter().map(|f| name_of(f) + "\n").collect()
}

/// [`listing`] with sizes and times: a file rewritten under the same name
/// counts as changed.
fn stamped(files: &[PathBuf]) -> String {
    files
        .iter()
        .filter_map(|f| {
            let m = fs::metadata(f).ok()?;
            let t = m
                .modified()
                .ok()?
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?
                .as_nanos();
            Some(format!("{} {} {t}\n", name_of(f), m.len()))
        })
        .collect()
}

/// The content of [`MARK`]: the destination, then the files. Another
/// bucket, endpoint or prefix gets every day again. Before 0.19.1 the mark
/// held the files only.
pub(crate) fn mark(cfg: &Config, listing: &str) -> String {
    format!("{}\n{listing}", destination(cfg))
}

/// The line that names the destination `cfg` in a [`MARK`].
pub(crate) fn destination(cfg: &Config) -> String {
    format!(
        "{TO}{}/{}/{}",
        cfg.endpoint.as_deref().unwrap_or("aws"),
        cfg.bucket,
        cfg.prefix
    )
}

/// What starts a [`destination`].
pub(crate) const TO: &str = "to ";

/// The Parquet names in a [`MARK`], a [`SENT`] or a cold marker.
pub(crate) fn names_in(text: &str) -> BTreeSet<String> {
    text.lines()
        .filter(|l| l.ends_with(".parquet"))
        .map(str::to_owned)
        .collect()
}

/// What S3 may hold of the day `dir`.
pub(crate) fn sent_names(dir: &Path) -> BTreeSet<String> {
    [SENT, MARK]
        .iter()
        .filter_map(|f| fs::read_to_string(dir.join(f)).ok())
        .flat_map(|t| names_in(&t))
        .collect()
}

pub(crate) fn write_sent(dir: &Path, names: &BTreeSet<String>) -> Result<(), String> {
    let text: String = names.iter().map(|n| format!("{n}\n")).collect();
    fs::write(dir.join(SENT), text).map_err(|e| e.to_string())
}

/// `(file name, size)` of the Parquet objects of the day `base`
/// (`events/project=…/date=…`).
pub(crate) fn objects(cfg: &Config, base: &str) -> Result<Vec<(String, u64)>, String> {
    let prefix = format!("{base}/");
    Ok(list_sized(cfg, &prefix)?
        .into_iter()
        .filter_map(|(key, size)| {
            let name = key.strip_prefix(&prefix)?;
            (name.ends_with(".parquet") && !name.contains('/')).then(|| (name.to_owned(), size))
        })
        .collect())
}

/// Is `file` among `objects`, at the same size?
pub(crate) fn holds(objects: &[(String, u64)], file: &Path) -> bool {
    let name = name_of(file);
    fs::metadata(file).is_ok_and(|m| {
        objects
            .iter()
            .any(|(o, size)| *o == name && *size == m.len())
    })
}

/// Upload the closed days of one tree (`<tree>/project=…/date=…/*.parquet`)
/// whose files changed since the last upload. With `stamp`, a file
/// rewritten under the same name counts as changed. A day that fails does
/// not stop the others: the first error is returned at the end.
fn sync_tree(
    cfg: &Config,
    root: &Path,
    tree: &Path,
    today: &str,
    stamp: bool,
) -> Result<usize, String> {
    let (mut sent, mut failed) = (0, None);
    let Ok(projects) = fs::read_dir(tree) else {
        return Ok(0);
    };
    for p in projects.flatten() {
        let project = p.file_name().to_string_lossy().into_owned();
        let project = project.strip_prefix("project=").unwrap_or(&project);
        let Ok(days) = fs::read_dir(p.path()) else {
            continue;
        };
        for d in days.flatten() {
            let name = d.file_name().to_string_lossy().into_owned();
            if name == format!("date={today}") {
                continue;
            }
            let Some(day) = crate::cold::day_of(&name) else {
                continue;
            };
            // The objects of a deleted project of this id go first.
            if crate::purge::copy_pending(root, project) {
                break;
            }
            match copy_day(cfg, root, &d.path(), (project, day), stamp) {
                Ok(n) => sent += n,
                Err(err) => {
                    tracing::warn!(%project, %day, %err, "S3 copy of a day failed");
                    if !reachable(cfg) {
                        return Err(err);
                    }
                    failed = failed.or(Some(err));
                }
            }
        }
    }
    failed.map_or(Ok(sent), Err)
}

/// Upload one closed day if its files changed since the last upload, then
/// delete the objects they replace. Returns the files uploaded.
fn copy_day(
    cfg: &Config,
    root: &Path,
    dir: &Path,
    (project, day): (&str, chrono::NaiveDate),
    stamp: bool,
) -> Result<usize, String> {
    let files = day_files(dir)?;
    let listing = if stamp {
        stamped(&files)
    } else {
        listing(&files)
    };
    let want = mark(cfg, &listing);
    let have = fs::read_to_string(dir.join(MARK)).unwrap_or_default();
    let base = dir
        .strip_prefix(root)
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .replace('\\', "/");
    let mut sent = 0;
    if have != want {
        // A table has the same name whoever made it: what a deleted project
        // left goes before or after, not meanwhile (`cold::leftovers`).
        let _turn = stamp.then(crate::cold::turn);
        if !stamp {
            // A day that comes back from S3 writes this list too. Not held
            // for the transfer below (D-306).
            let _guard = crate::privacy::MAINTENANCE
                .lock()
                .map_err(|_| "maintenance lock poisoned")?;
            let mut names = sent_names(dir);
            names.extend(files.iter().map(|f| name_of(f)));
            write_sent(dir, &names)?;
        }
        // What S3 has need not go again: an events file never changes under
        // its name, and a rollup did not when only the mark is of an older
        // version. A key that may not list sends everything.
        let there = if !stamp || have == listing {
            objects(cfg, &base).unwrap_or_default()
        } else {
            Vec::new()
        };
        for f in files.iter().filter(|f| !holds(&there, f)) {
            match put_file(cfg, &format!("{base}/{}", name_of(f)), f) {
                Ok(()) => sent += 1,
                // Deleted since the listing, as an import does with the
                // tables of its days (D-272). The next copy sees it.
                Err(_) if !f.exists() => {}
                Err(e) => return Err(e),
            }
        }
        fs::write(dir.join(MARK), want).map_err(|e| e.to_string())?;
    }
    // Also when nothing was sent: S3 may have refused it last time.
    if !stamp && !replaced(root, dir, (project, day), &files)?.is_empty() {
        drop_replaced(cfg, root, dir, &base, (project, day), &files)?;
    }
    Ok(sent)
}

/// The names sent to S3 that are neither in `files`, the day's files now,
/// nor in the day's cold part.
fn replaced(
    root: &Path,
    dir: &Path,
    (project, day): (&str, chrono::NaiveDate),
    files: &[PathBuf],
) -> Result<BTreeSet<String>, String> {
    let mut names = sent_names(dir);
    for f in files {
        names.remove(&name_of(f));
    }
    for cold in crate::cold::marked(root, project, day)? {
        names.remove(&cold);
    }
    Ok(names)
}

/// Delete the objects of the day `base` that [`replaced`] names (D-270),
/// only once S3 lists all of `files`. Nothing is deleted when the day
/// changed during the upload: the next copy does it.
fn drop_replaced(
    cfg: &Config,
    root: &Path,
    dir: &Path,
    base: &str,
    day: (&str, chrono::NaiveDate),
    files: &[PathBuf],
) -> Result<(), String> {
    // Nobody reads the day from S3 meanwhile. The maintenance lock is held to
    // look at the disk only: a name that was replaced never comes back.
    let _turn = crate::cold::turn();
    let now = objects(cfg, base)?;
    let locked = || {
        let lock = crate::privacy::MAINTENANCE.lock();
        lock.map_err(|_| "maintenance lock poisoned")
    };
    let guard = locked()?;
    if !dir.is_dir() || day_files(dir)? != files {
        return Ok(());
    }
    let old = replaced(root, dir, day, files)?;
    if !files.iter().all(|f| holds(&now, f)) {
        // The next copy sends the day again.
        let _ = fs::remove_file(dir.join(MARK));
        return Err(format!("{base}: S3 does not list every file sent"));
    }
    drop(guard);
    for (name, _) in now.iter().filter(|(n, _)| old.contains(n)) {
        delete(cfg, &format!("{base}/{name}"))?;
    }
    let _guard = locked()?;
    if !dir.is_dir() {
        return Ok(());
    }
    let left = sent_names(dir).difference(&old).cloned().collect();
    write_sent(dir, &left)
}

/// Upload closed days whose files changed since the last upload, and the
/// day's metadata snapshot, after deleting the objects of deleted projects.
/// Returns the number of objects uploaded. One failure does not stop the
/// rest, unless S3 does not answer.
pub(crate) fn sync(
    cfg: &Config,
    root: &Path,
    meta: &openlens_meta::Meta,
    today: &str,
) -> Result<usize, String> {
    // The rollups outlive the events (D-026): copy them too. They are
    // rewritten in place when someone is erased, so their mark records
    // sizes and times, not only names.
    let rollups = root
        .join("rollups")
        .join(format!("v{}", openlens_storage::rollup::ROLLUP_VERSION));
    let steps: [&dyn Fn() -> Result<usize, String>; 4] = [
        &|| crate::purge::purge_copies(cfg, root).map(|()| 0),
        &|| sync_tree(cfg, root, &root.join("events"), today, false),
        &|| sync_tree(cfg, root, &rollups, today, true),
        &|| copy_meta(cfg, root, meta, today),
    ];
    let (mut sent, mut failed) = (0, None);
    for step in steps {
        match step() {
            Ok(n) => sent += n,
            Err(err) => {
                if !reachable(cfg) {
                    return Err(err);
                }
                failed = failed.or(Some(err));
            }
        }
    }
    failed.map_or(Ok(sent), Err)
}

/// The day's snapshot of `meta.db`, once a day.
fn copy_meta(
    cfg: &Config,
    root: &Path,
    meta: &openlens_meta::Meta,
    today: &str,
) -> Result<usize, String> {
    let snap_mark = root.join(".s3-meta-day");
    let want = mark(cfg, today);
    if fs::read_to_string(&snap_mark).ok().as_deref() == Some(want.as_str()) {
        return Ok(0);
    }
    let tmp = root.join(format!(".meta-snapshot-{today}.db"));
    let _ = fs::remove_file(&tmp);
    let sent = meta
        .backup_to(&tmp)
        .map_err(|e| e.to_string())
        .and_then(|()| put_file(cfg, &format!("meta/meta-{today}.db"), &tmp));
    let _ = fs::remove_file(&tmp);
    sent?;
    fs::write(&snap_mark, want).map_err(|e| e.to_string())?;
    Ok(1)
}
