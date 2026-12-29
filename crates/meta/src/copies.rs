//! Copies of the store, for the backups and the daily snapshot.

use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use crate::{Meta, Result};

impl Meta {
    /// Write a consistent copy of the store to `dest` (which must not
    /// exist), safe while the server is running (`VACUUM INTO`). What is
    /// kept for one day only is not in it.
    pub fn backup_to(&self, dest: &Path) -> Result<()> {
        self.with(|c| vacuum_into(c, dest))?;
        trim(dest)
    }
}

/// [`Meta::backup_to`] for the store at `path`, left as it is. [`Meta::open`]
/// first changes one of an older version to this one, and then its copy is
/// not what that version wrote and can go back to.
///
/// # Errors
/// When there is no store at `path`, or it cannot be read or copied.
pub fn copy_store(path: &Path, dest: &Path) -> Result<()> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    vacuum_into(&Connection::open_with_flags(path, flags)?, dest)?;
    trim(dest)
}

fn vacuum_into(store: &Connection, dest: &Path) -> Result<()> {
    store.execute("VACUUM INTO ?1", [dest.to_string_lossy()])?;
    Ok(())
}

/// Take what is kept for one day only out of the copy `dest`, which goes when
/// that fails.
fn trim(dest: &Path) -> Result<()> {
    let trimmed = Connection::open(dest).and_then(|copy| {
        copy.pragma_update(None, "secure_delete", true)?;
        copy.execute("DELETE FROM settings WHERE key = 'cookieless_salt'", [])
    });
    if trimmed.is_err() {
        let _ = std::fs::remove_file(dest);
    }
    trimmed?;
    Ok(())
}
