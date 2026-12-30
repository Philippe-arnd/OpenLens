//! Safe upgrades (#199): installs may update themselves, so the binary
//! protects the data on its own.
//!
//! `openlens-version.json` in the data directory records the version that
//! last ran and the data format it wrote:
//! - a newer format than this binary knows (a rollback to an older image)
//!   refuses to start, instead of reading or migrating data it does not
//!   understand;
//! - a different version takes a backup first, in `backups/upgrade/`, named
//!   after the time and the version the data comes from. An upgrade keeps
//!   only its own copy, which is as large as the data; a rollback also keeps
//!   the older ones, which is what it may have to go back to (D-284).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Data format written by this binary. Bump it when a change cannot be read
/// by the previous release (a new required column, a new file layout); the
/// additive migrations in `meta` do not need a bump.
pub const FORMAT: u32 = 1;

const FILE: &str = "openlens-version.json";

#[derive(serde::Serialize, serde::Deserialize)]
struct Stamp {
    version: String,
    format: u32,
}

/// What happened, for the log.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// A new data directory.
    Fresh,
    /// Same version as last time.
    Same,
    /// Another version ran before; a backup was taken.
    Upgraded { from: String, backup: String },
}

/// Check the data directory before anything opens it. `version` is this
/// binary's version.
pub fn prepare(data: &Path, version: &str) -> Result<Outcome, String> {
    let path = data.join(FILE);
    let previous: Option<Stamp> = match fs::read_to_string(&path) {
        Ok(s) => Some(serde_json::from_str(&s).map_err(|e| format!("{}: {e}", path.display()))?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    if let Some(p) = &previous
        && p.format > FORMAT
    {
        return Err(format!(
            "this data was written by OpenLens {} (data format {}), and OpenLens {version} only reads format {FORMAT}: run {} or newer",
            p.version, p.format, p.version
        ));
    }
    // Data from before the stamp existed (v0.1.0) counts as another version.
    let had_data = data.join("meta.db").exists();
    let from = match &previous {
        Some(p) if p.version == version => None,
        Some(p) => Some(p.version.clone()),
        None if had_data => Some("0.1.0 or older".to_owned()),
        None => None,
    };
    let outcome = match from {
        None if previous.is_some() => Outcome::Same,
        None => Outcome::Fresh,
        Some(from) => {
            let into = data.join("backups").join("upgrade");
            fs::create_dir_all(&into).map_err(|e| e.to_string())?;
            remove_unfinished(&into);
            let backup = copy(data, &into, &from)?;
            if is_upgrade(&from, version) {
                remove_other_copies(&into, &backup);
            }
            Outcome::Upgraded {
                from,
                backup: backup.display().to_string(),
            }
        }
    };
    let stamp = Stamp {
        version: version.to_owned(),
        format: FORMAT,
    };
    let tmp = data.join(format!(".{FILE}.tmp"));
    let text = serde_json::to_vec(&stamp).map_err(|e| e.to_string())?;
    // On the disk before it takes the name: an empty file after a power cut
    // would stop every start.
    fs::File::create(&tmp)
        .and_then(|mut f| {
            f.write_all(&text)?;
            f.sync_all()
        })
        .map_err(|e| e.to_string())?;
    fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(outcome)
}

/// Write `meta.db` of `data`, open as `meta`, again without what older
/// versions deleted from it, once in its life (D-370). `true` when it was done
/// now. An error leaves the store as it is, and the next start tries again.
pub fn rewrite_store(
    meta: &openlens_meta::Meta,
    data: &Path,
    space: openlens_server::DiskSpace,
) -> Result<bool, String> {
    if !meta.to_rewrite().map_err(|e| e.to_string())? {
        return Ok(false);
    }
    let size = |name: &str| fs::metadata(data.join(name)).map_or(0, |m| m.len());
    // A temporary file, then the log, each as large as the store at most.
    let need = (size("meta.db") + size("meta.db-wal")).saturating_mul(2);
    openlens_server::backup::room("writing meta.db again", need, data, space(data))?;
    meta.rewrite().map_err(|e| e.to_string())?;
    Ok(true)
}

/// Remove the copies in `into` that a kill cut short, before another one is
/// made: each is up to as large as the data, and a server that is killed
/// again and again while it copies would fill the disk with them. Nothing
/// else writes there, and one server has this data directory (D-284).
fn remove_unfinished(into: &Path) {
    let Ok(entries) = fs::read_dir(into) else {
        return;
    };
    for p in entries.flatten().map(|e| e.path()) {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        if name.starts_with('.')
            && name.ends_with(".partial")
            && let Err(err) = fs::remove_dir_all(&p)
        {
            tracing::warn!(path = %p.display(), %err, "unfinished upgrade backup not removed");
        }
    }
}

/// Between the time and the version in a copy's name. Releases up to 0.19.0
/// count only the names that are a time and nothing else, so going back to
/// one of them does not delete the copy made before the upgrade.
const FROM: &str = "-from-";

/// Characters of the time that starts a copy's name.
const STAMP: usize = "2026-12-29T03-17-00Z".len();

/// Copy `data`, written by version `from`, into `into`.
fn copy(data: &Path, into: &Path, from: &str) -> Result<PathBuf, String> {
    // No copy is removed here: `prepare` decides.
    let (made, _, _) = openlens_server::backup::rotate(data, into, usize::MAX, chrono::Utc::now())
        .map_err(|e| format!("backup before the upgrade failed, not starting: {e}"))?;
    let from: String = from
        .chars()
        .take(64)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let time = made
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let named = into.join(format!("{time}{FROM}{from}"));
    match fs::rename(&made, &named) {
        Ok(()) => Ok(named),
        // The copy is whole, whatever its name.
        Err(err) => {
            tracing::warn!(path = %made.display(), %err, "the backup keeps a name without its version");
            Ok(made)
        }
    }
}

/// Whether going from version `from` to `to` is an upgrade. A version that
/// is not known is not one: nothing is deleted on a guess.
fn is_upgrade(from: &str, to: &str) -> bool {
    matches!((order(from), order(to)), (Some(from), Some(to)) if from < to)
}

/// What versions compare by: `X.Y.Z`, then a release after its builds
/// (`X.Y.Z-YYMMDD-commit`), then the builds by their date.
fn order(version: &str) -> Option<([u64; 3], bool, &str)> {
    let (numbers, build) = version
        .split_once('-')
        .map_or((version, None), |(n, b)| (n, Some(b)));
    let mut it = numbers.split('.').map(|n| n.parse::<u64>().ok());
    let numbers = [it.next()??, it.next()??, it.next()??];
    it.next()
        .is_none()
        .then_some((numbers, build.is_none(), build.unwrap_or_default()))
}

/// Whether `p` is a whole copy made here: its name starts with a time, and
/// holds nothing else or the version it comes from. `meta.db` is copied last.
fn is_copy(p: &Path) -> bool {
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let (Some(time), Some(rest)) = (name.get(..STAMP), name.get(STAMP..)) else {
        return false;
    };
    chrono::NaiveDateTime::parse_from_str(time, "%Y-%m-%dT%H-%M-%SZ").is_ok()
        && (rest.is_empty() || rest.starts_with(FROM))
        && p.join("meta.db").is_file()
}

/// Remove the copies in `into` except `kept`. One that stays is not worth
/// stopping the start for.
fn remove_other_copies(into: &Path, kept: &Path) {
    let entries = match fs::read_dir(into) {
        Ok(entries) => entries,
        Err(err) => {
            tracing::warn!(path = %into.display(), %err, "old upgrade backups not removed");
            return;
        }
    };
    for p in entries.flatten().map(|e| e.path()) {
        if p != kept
            && is_copy(&p)
            && let Err(err) = fs::remove_dir_all(&p)
        {
            tracing::warn!(path = %p.display(), %err, "old upgrade backup not removed");
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn fresh_then_same_then_upgrade_backs_up_and_newer_format_refuses() {
        let d = tempfile::tempdir().unwrap();
        let data = d.path();
        assert_eq!(prepare(data, "0.2.0").unwrap(), Outcome::Fresh);
        openlens_meta::Meta::open(&data.join("meta.db")).unwrap();
        assert_eq!(prepare(data, "0.2.0").unwrap(), Outcome::Same);
        let Outcome::Upgraded { from, backup } = prepare(data, "0.3.0").unwrap() else {
            panic!("expected an upgrade");
        };
        assert_eq!(from, "0.2.0");
        assert!(Path::new(&backup).join("meta.db").exists());
        assert!(backup.ends_with("-from-0.2.0"), "{backup}");
        // Only the latest upgrade backup is kept.
        prepare(data, "0.4.0").unwrap();
        let n = fs::read_dir(data.join("backups/upgrade")).unwrap().count();
        assert_eq!(n, 1);
        // An older binary on newer data refuses to start.
        fs::write(data.join(FILE), r#"{"version":"9.0.0","format":99}"#).unwrap();
        let err = prepare(data, "0.4.0").unwrap_err();
        assert!(err.contains("9.0.0"), "{err}");
    }

    #[test]
    fn a_rollback_keeps_the_copy_made_before_the_upgrade() {
        let d = tempfile::tempdir().unwrap();
        let data = d.path();
        let copies = || fs::read_dir(data.join("backups/upgrade")).unwrap().count();
        openlens_meta::Meta::open(&data.join("meta.db")).unwrap();
        fs::write(data.join(FILE), r#"{"version":"0.18.0","format":1}"#).unwrap();
        let Outcome::Upgraded { backup: good, .. } = prepare(data, "0.19.0").unwrap() else {
            panic!("expected an upgrade");
        };
        // Going back once, then once more, deletes nothing.
        prepare(data, "0.18.0").unwrap();
        prepare(data, "0.17.0").unwrap();
        assert!(Path::new(&good).join("meta.db").exists());
        assert_eq!(copies(), 3);
        // The release before this one, going back, counts only the names
        // that are a time: it cannot take this one for an old copy of its.
        let name = Path::new(&good).file_name().unwrap().to_str().unwrap();
        assert!(chrono::NaiveDateTime::parse_from_str(name, "%Y-%m-%dT%H-%M-%SZ").is_err());
        // The next upgrade keeps its own copy only, and what is not a copy.
        let plain = data.join("backups/upgrade/2026-01-01T00-00-00Z");
        fs::create_dir(&plain).unwrap();
        fs::write(plain.join("meta.db"), b"").unwrap();
        fs::create_dir(data.join("backups/upgrade/mine")).unwrap();
        let Outcome::Upgraded { backup, .. } = prepare(data, "0.19.1").unwrap() else {
            panic!("expected an upgrade");
        };
        assert_eq!(copies(), 2);
        assert!(Path::new(&backup).join("meta.db").exists());
        assert!(data.join("backups/upgrade/mine").exists());
    }

    /// A server killed while it copies leaves a part of the copy.
    #[test]
    fn a_copy_cut_short_goes_at_the_next_start() {
        let d = tempfile::tempdir().unwrap();
        let data = d.path();
        openlens_meta::Meta::open(&data.join("meta.db")).unwrap();
        let into = data.join("backups/upgrade");
        for cut in [
            ".2026-12-29T03-17-00Z.partial",
            ".2026-12-29T03-19-00Z.partial",
        ] {
            fs::create_dir_all(into.join(cut).join("events")).unwrap();
        }
        let Outcome::Upgraded { backup, .. } = prepare(data, "0.19.1").unwrap() else {
            panic!("expected an upgrade");
        };
        let left: Vec<PathBuf> = fs::read_dir(&into)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(left, [PathBuf::from(backup)]);
    }

    /// Without room, nothing is written and the next start tries again.
    #[test]
    fn the_store_is_written_again_once_when_there_is_room() {
        let d = tempfile::tempdir().unwrap();
        let meta = openlens_meta::Meta::open(&d.path().join("meta.db")).unwrap();
        let err = rewrite_store(&meta, d.path(), |_| Some((1000, 1_000_000))).unwrap_err();
        assert!(err.contains("not enough disk space"), "{err}");
        assert!(meta.to_rewrite().unwrap());
        assert!(rewrite_store(&meta, d.path(), |_| None).unwrap());
        // Done: the space is not even read.
        assert!(!rewrite_store(&meta, d.path(), |_| Some((0, 0))).unwrap());
    }

    #[test]
    fn versions_compare_as_releases_do() {
        assert!(is_upgrade("0.9.0", "0.10.0"));
        assert!(is_upgrade("0.19.0", "0.19.1"));
        assert!(!is_upgrade("0.19.1", "0.19.0"));
        // A build comes before its release, and after an older build.
        assert!(is_upgrade("0.19.1-261229-abc1234", "0.19.1"));
        assert!(is_upgrade("0.19.1-261229-fff", "0.19.1-261230-aaa"));
        assert!(!is_upgrade("0.19.1", "0.19.1-261229-abc1234"));
        // Not known: no copy is deleted.
        assert!(!is_upgrade("0.1.0 or older", "0.19.1"));
        assert!(!is_upgrade("0.19.1", "next"));
    }

    #[test]
    fn data_from_before_the_stamp_is_backed_up() {
        let d = tempfile::tempdir().unwrap();
        openlens_meta::Meta::open(&d.path().join("meta.db")).unwrap();
        assert!(matches!(
            prepare(d.path(), "0.2.0").unwrap(),
            Outcome::Upgraded { .. }
        ));
    }
}
