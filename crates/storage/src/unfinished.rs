//! What a crash leaves half written.
//!
//! A file is written under a `.tmp` name, then renamed. One that a crash cut
//! short stays under that name: nothing reads it, and nothing used to delete
//! it. It holds people's rows, and an erasure looks into whole files only.

use std::fs;
use std::path::{Path, PathBuf};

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
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    fs::read_dir(dir)?.map(|e| Ok(e?.path())).collect()
}
