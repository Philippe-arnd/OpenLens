//! Files of a day that a new one is replacing.
//!
//! A new file comes by one rename and the ones it replaces go by as many
//! removals. A query that listed the day in between read both, and counted
//! the events twice; so did every query after a crash, until the day was
//! compacted again. The names of the files that go are therefore written
//! beside them first, in a list called after the new file:
//! `.<id>.replaces` goes with `<id>.parquet`.
//!
//! | In the directory | The day is |
//! |---|---|
//! | the list alone | every file there: the new one never came |
//! | the list and its new file | the files there, but those in the list |
//!
//! The list goes last. Whatever the moment, one look at the directory is
//! enough to read each event once.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use crate::rollup::changing;
use crate::segments::listed;
use crate::{Result, sync_dir};

/// The end of a list's name.
const LIST: &str = ".replaces";

/// The new file of the list called `name`; `None` for any other file.
pub fn new_file(name: &str) -> Option<String> {
    let id = name.strip_prefix('.')?.strip_suffix(LIST)?;
    Some(format!("{id}.parquet"))
}

/// The files that a list says are replaced. A name is only ever one of a
/// Parquet file of the same directory.
pub fn names(list: &str) -> impl Iterator<Item = &str> {
    list.lines()
        .filter(|n| n.ends_with(".parquet") && !n.contains(['/', '\\']))
}

/// The Parquet files of a day among `all`, what its directory holds, without
/// the replaced ones. Nothing is changed: readers call it at any time.
pub fn current(all: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    let mut gone: HashSet<OsString> = HashSet::new();
    for list in &all {
        let Some(new) = new_of(list) else { continue };
        if !all.contains(&new) {
            continue;
        }
        match fs::read_to_string(list) {
            Ok(text) => gone.extend(names(&text).map(OsString::from)),
            // The last one to go: so are the files it named.
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    let there = |p: &PathBuf| {
        p.extension().is_some_and(|x| x == "parquet")
            && p.file_name().is_some_and(|n| !gone.contains(n))
    };
    Ok(all.into_iter().filter(there).collect())
}

/// The path of the new file of `list`; `None` when it is not a list.
fn new_of(list: &Path) -> Option<PathBuf> {
    Some(list.with_file_name(new_file(list.file_name()?.to_str()?)?))
}

/// Finish the replacements that a crash or a failed removal cut short in the
/// directory `dir`, then return the Parquet files of the day. The caller
/// holds the maintenance lock, or is alone.
pub(crate) fn settle(dir: &Path) -> Result<Vec<PathBuf>> {
    let all = listed(dir)?;
    let mut settled = false;
    for list in &all {
        let Some(new) = new_of(list) else { continue };
        if all.contains(&new) {
            for name in names(&fs::read_to_string(list)?) {
                remove(&dir.join(name))?;
            }
            // Durable before the list goes, or they could come back alone.
            sync_dir(dir)?;
        }
        remove(list)?;
        settled = true;
    }
    if !settled {
        return current(all);
    }
    sync_dir(dir)?;
    current(listed(dir)?)
}

/// Put `tmp`, finished and synced, in place as `dst`, then remove the files
/// `old` that it replaces. The new file is durable before an old one goes,
/// and the list of the old ones before the new one comes, so neither a crash
/// nor a query in the middle loses an event or reads it twice.
///
/// `dst` must be a new name: backups and the copy on S3 know a day's files
/// by their names, so a name never changes its content. On an error before
/// `dst` is there, nothing is left of it.
pub(crate) fn replace<P: AsRef<Path>>(
    dir: &Path,
    tmp: &Path,
    dst: &Path,
    old: impl IntoIterator<Item = P>,
) -> Result<()> {
    let old: Vec<PathBuf> = old.into_iter().map(|p| p.as_ref().to_owned()).collect();
    let id = dst.file_stem().unwrap_or_default().to_string_lossy();
    let list = dir.join(format!(".{id}{LIST}"));
    let come = || -> Result<()> {
        let mut text = String::new();
        for name in old.iter().filter_map(|p| p.file_name()?.to_str()) {
            text += name;
            text.push('\n');
        }
        let mut file = File::create(&list)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        sync_dir(dir)?;
        Ok(fs::rename(tmp, dst)?)
    };
    if let Err(err) = come() {
        let _ = fs::remove_file(tmp);
        let _ = fs::remove_file(&list);
        return Err(err);
    }
    sync_dir(dir)?;
    // A query that runs again may have listed them before the new one came.
    changing(|| old.iter().try_for_each(|f| remove(f)))?;
    sync_dir(dir)?;
    remove(&list)
}

fn remove(file: &Path) -> Result<()> {
    match fs::remove_file(file) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(dir: &Path, name: &str, text: &str) {
        fs::write(dir.join(name), text).unwrap();
    }

    fn left(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = (listed(dir).unwrap().iter())
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// Each step of a replacement, as a query or a crash can find it.
    #[test]
    fn a_day_is_its_old_files_or_the_new_one_at_every_step() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let read = || {
            let mut files = current(listed(d).unwrap()).unwrap();
            files.sort();
            files
        };
        let is = |names: &[&str]| names.iter().map(|n| d.join(n)).collect::<Vec<_>>();
        put(d, "a.parquet", "");
        put(d, "b.parquet", "");
        put(d, ".n.replaces", "a.parquet\nb.parquet\n");
        assert_eq!(read(), is(&["a.parquet", "b.parquet"]), "not there yet");
        put(d, "n.parquet", "");
        assert_eq!(read(), is(&["n.parquet"]), "both are there");
        fs::remove_file(d.join("a.parquet")).unwrap();
        assert_eq!(read(), is(&["n.parquet"]), "one is left");
        // A file that came meanwhile is a part of the day.
        put(d, "late.parquet", "");
        assert_eq!(read(), is(&["late.parquet", "n.parquet"]));
        assert_eq!(settle(d).unwrap().len(), 2);
        assert_eq!(left(d), ["late.parquet", "n.parquet"]);
    }

    /// The new file never came: the old ones are all there is.
    #[test]
    fn a_list_without_its_new_file_deletes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        put(d, "a.parquet", "");
        put(d, ".n.replaces", "a.parquet\n");
        assert_eq!(settle(d).unwrap(), [d.join("a.parquet")]);
        assert_eq!(left(d), ["a.parquet"]);
    }

    /// A list names files of its own directory, and nothing else.
    #[test]
    fn a_list_reaches_no_other_directory() {
        let dir = tempfile::tempdir().unwrap();
        let day = dir.path().join("date=2026-01-02");
        fs::create_dir(&day).unwrap();
        put(dir.path(), "other.parquet", "");
        put(&day, "n.parquet", "");
        put(&day, ".n.replaces", "../other.parquet\n.clicks-trimmed\n\n");
        put(&day, ".clicks-trimmed", "");
        settle(&day).unwrap();
        assert_eq!(left(dir.path()), ["date=2026-01-02", "other.parquet"]);
        assert_eq!(left(&day), [".clicks-trimmed", "n.parquet"]);
    }

    /// A replacement that cannot finish leaves the day as it was.
    #[test]
    fn a_new_file_that_cannot_come_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        put(d, "a.parquet", "");
        // A directory where the file goes.
        fs::create_dir_all(d.join("n.parquet/x")).unwrap();
        put(d, ".n.tmp", "");
        let old = [d.join("a.parquet")];
        assert!(replace(d, &d.join(".n.tmp"), &d.join("n.parquet"), &old).is_err());
        assert_eq!(left(d), ["a.parquet", "n.parquet"]);
    }
}
