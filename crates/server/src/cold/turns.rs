//! What is held while the cold tier works (D-306).
//!
//! A transfer lasts as long as the network takes. The maintenance lock is
//! never held meanwhile: erasures, compaction and the daily tables wait for
//! it. What is read before a transfer can therefore have changed after it,
//! and each change of the disk looks first ([`locked`]).

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Held by whoever changes what S3 has of a cold day, or needs the days to
/// stay where they are: the hourly pass, one day at a time; an export, until
/// it has read the days it brought back; an admin's action. Taken before the
/// maintenance lock, never after it.
static TIER: Mutex<()> = Mutex::new(());

/// The days stay where they are while it lives.
pub(crate) type Turn = MutexGuard<'static, ()>;

/// Wait for one's turn.
pub(crate) fn turn() -> Turn {
    // It protects no data: whoever crashed with it left files that the next
    // pass finds as after a stop of the server.
    TIER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Run `change`, which changes the days of `project` on the disk, under the
/// maintenance lock. An error, with nothing changed, when the project was
/// deleted meanwhile: its folders are gone, or go next.
pub(super) fn locked<T, E: From<String>>(
    root: &Path,
    project: &str,
    change: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    let _guard = crate::privacy::MAINTENANCE
        .lock()
        .map_err(|_| "maintenance lock poisoned".to_owned())?;
    if crate::purge::copy_pending(root, project) {
        return Err(format!("the project {project} was deleted meanwhile").into());
    }
    change()
}
