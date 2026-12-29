//! What a crash leaves half done.
//!
//! A file is written under a `.tmp` name, then renamed. One that a crash cut
//! short stays under that name: nothing reads it, and nothing used to delete
//! it. It holds people's rows, and an erasure looks into whole files only.
//! A file that was replacing others can have left some of them
//! ([`crate::replaced`]).

use std::fs;
use std::path::{Path, PathBuf};

use crate::replaced::settle;
use crate::segments::listed;
use crate::{Result, StorageError, events_dir, rollup};

/// Delete the first and finish the second, in the days of every project.
/// Called before anything is written, or it would take a file that is being
/// written. A day that fails does not keep the others from it. Returns the
/// half-written files deleted, and the first error.
pub(crate) fn sweep(root: &Path) -> (usize, Result<()>) {
    let (mut deleted, mut failed) = (0, None);
    for (tree, events) in [(events_dir(root), true), (rollup::tree(root), false)] {
        for project in or_note(inside(&tree), &mut failed) {
            for day in or_note(inside(&project), &mut failed) {
                deleted += or_note(sweep_day(&day, events), &mut failed);
            }
        }
    }
    (deleted, failed.map_or(Ok(()), Err))
}

/// What `done` holds, or nothing and its error in `failed`, if it is the
/// first.
fn or_note<T: Default>(done: Result<T>, failed: &mut Option<StorageError>) -> T {
    done.unwrap_or_else(|err| {
        failed.get_or_insert(err);
        T::default()
    })
}

fn sweep_day(day: &Path, events: bool) -> Result<usize> {
    let mut deleted = 0;
    for file in inside(day)? {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with('.') && name.ends_with(".tmp") {
            fs::remove_file(&file)?;
            deleted += 1;
        }
    }
    if events && day.is_dir() {
        settle(day)?;
    }
    Ok(deleted)
}

/// What the directory `dir` holds; nothing when it is not one.
fn inside(dir: &Path) -> Result<Vec<PathBuf>> {
    if dir.is_dir() {
        listed(dir)
    } else {
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use arrow::array::RecordBatch;

    use super::*;

    /// A write that fails is tried again every few seconds. It must leave
    /// nothing, or a full disk would never have room again.
    #[test]
    fn a_table_that_could_not_be_written_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        // A directory where the file goes: only the last step fails.
        fs::create_dir_all(dir.path().join("t.parquet/x")).unwrap();
        let table = RecordBatch::new_empty(crate::event_schema());
        assert!(crate::write_parquet_as(dir.path(), "t", &table).is_err());
        assert_eq!(listed(dir.path()).unwrap().len(), 1);
    }
}
