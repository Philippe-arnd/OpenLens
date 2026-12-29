//! What is deleted or replaced in the store does not stay in its files.
//!
//! [`Meta::open`] sets SQLite's `secure_delete`, which writes zeros over a row
//! that goes, and [`Meta::empty_log`] cuts the log to nothing.

use rusqlite::{OptionalExtension, params};

use crate::{Meta, Result};

impl Meta {
    /// Put the log in the store and cut it to nothing, to call after an
    /// erasure. `false` when a read kept it from it for as long as a write
    /// waits: the next call does it.
    ///
    /// # Errors
    /// When the store cannot be written.
    pub fn empty_log(&self) -> Result<bool> {
        self.with(|c| {
            let busy: i64 = c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
            Ok(busy == 0)
        })
    }

    /// Change the setting `key` with `change`, which reads the stored value
    /// and gives the new one, or `None` to keep it. Two callers at once go one
    /// after the other: the second one reads what the first one stored. Returns
    /// what is stored in the end.
    ///
    /// # Errors
    /// When the store cannot be read or written.
    pub fn change_setting(
        &self,
        key: &str,
        change: impl FnOnce(Option<&str>) -> Option<String>,
    ) -> Result<Option<String>> {
        self.with(|c| {
            let stored: Option<String> = c
                .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                    r.get(0)
                })
                .optional()?;
            let Some(new) = change(stored.as_deref()) else {
                return Ok(stored);
            };
            c.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, new],
            )?;
            Ok(Some(new))
        })
    }
}
