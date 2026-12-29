//! What tells that a table was computed with events that are gone since.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

/// How often events of a project were erased or moved, or left the disk, since
/// the server started. Read before a table is computed, and given to
/// [`write`](super::write), which refuses the table when it changed. Each
/// project has its own: someone erased from one does not hold back the
/// tables of the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Erasures(u64);

/// Per data directory and project.
static SO_FAR: Mutex<BTreeMap<(PathBuf, String), u64>> = Mutex::new(BTreeMap::new());

/// The [`Erasures`] of `project` now.
pub fn erasures(root: &Path, project: &str) -> Erasures {
    let all = SO_FAR.lock().unwrap_or_else(PoisonError::into_inner);
    let so_far = all.get(&(root.to_owned(), project.to_owned()));
    Erasures(so_far.copied().unwrap_or(0))
}

/// Events of `project` were erased or moved, or left the disk: a table
/// computed before is not written any more.
pub fn erased(root: &Path, project: &str) {
    super::bump();
    let mut all = SO_FAR.lock().unwrap_or_else(PoisonError::into_inner);
    *all.entry((root.to_owned(), project.to_owned()))
        .or_default() += 1;
}
