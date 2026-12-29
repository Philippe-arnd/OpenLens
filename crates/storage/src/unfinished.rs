//! What a crash leaves half written.
//!
//! A file is written under a `.tmp` name, then renamed. One that a crash cut
//! short stays under that name: nothing reads it, and nothing used to delete
//! it. It holds people's rows, and an erasure looks into whole files only.

use std::fs;
use std::path::{Path, PathBuf};

use crate::segments::listed;
use crate::{Result, events_dir, rollup};

/// Delete them from the days of every project. Called before anything is
/// written, or it would take a file that is being written.
pub(crate) fn sweep(root: &Path) -> Result<usize> {
    let mut deleted = 0;
    for tree in [events_dir(root), rollup::tree(root)] {
        for project in inside(&tree)? {
            for day in inside(&project)? {
                for file in inside(&day)? {
                    let name = file.file_name().unwrap_or_default().to_string_lossy();
                    if name.starts_with('.') && name.ends_with(".tmp") {
                        fs::remove_file(&file)?;
                        deleted += 1;
                    }
                }
            }
        }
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
