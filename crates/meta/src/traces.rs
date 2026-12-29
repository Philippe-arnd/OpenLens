//! What is deleted or replaced in the store does not stay in its files.
//!
//! [`Meta::open`] sets SQLite's `secure_delete`, which writes zeros over a row
//! that goes, and [`Meta::empty_log`] cuts the log to nothing.

use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use rusqlite::{OptionalExtension, params};

use crate::{Meta, Result};

/// How long [`Meta::empty_log`] waits for the reads that use the log. Every
/// write waits meanwhile.
const LOG_WAIT: Duration = Duration::from_millis(300);

/// How long any other write waits: what the connection is opened with.
const WRITE_WAIT: Duration = Duration::from_secs(5);

/// The setting that says that the store was written again (D-370).
const REWRITTEN: &str = "store_rewritten";

impl Meta {
    /// Put the log in the store and cut it to nothing, to call after an
    /// erasure. `false` when a read kept it from it: the log is then still to
    /// empty ([`Meta::log_to_empty`]), and so it is after an error.
    ///
    /// # Errors
    /// When the store cannot be written.
    pub fn empty_log(&self) -> Result<bool> {
        self.with(|c| {
            // Under the lock: what is marked from here on is for the next try.
            let marked = self.log_marks.swap(0, Relaxed);
            let emptied = c
                .busy_timeout(LOG_WAIT)
                .and_then(|()| c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0)))
                .map(|busy: i64| busy == 0);
            if !matches!(emptied, Ok(true)) {
                let failed = marked.max(1).saturating_add(1);
                self.log_marks.fetch_max(failed, Relaxed);
            }
            c.busy_timeout(WRITE_WAIT)?;
            Ok(emptied?)
        })
    }

    /// Say that the log holds something that must go, for a caller that
    /// cannot wait for [`Meta::empty_log`].
    pub fn mark_log(&self) {
        self.log_marks.fetch_max(1, Relaxed);
    }

    /// Whether the log is still to empty, and how many tries failed. A store
    /// that has just been opened says so: the last run may have been stopped
    /// before it did it.
    pub fn log_to_empty(&self) -> Option<u32> {
        self.log_marks.load(Relaxed).checked_sub(1)
    }

    /// Whether [`Meta::rewrite`] is still to do: a version before 0.21 left
    /// what it deleted in the free parts of the file.
    ///
    /// # Errors
    /// When the store cannot be read.
    pub fn to_rewrite(&self) -> Result<bool> {
        Ok(self.setting(REWRITTEN)?.is_none())
    }

    /// Write the whole store again with what it holds and nothing else, then
    /// empty its log. It takes up to the size of the store twice on the disk,
    /// for its temporary file and for its log, and every write waits
    /// meanwhile: once in the life of a store, before the server answers. It
    /// is remembered only when it is done; stopped halfway, the store is as
    /// it was.
    ///
    /// # Errors
    /// When there is no room, or when something else uses the store.
    pub fn rewrite(&self) -> Result<()> {
        // Not in a transaction: SQLite refuses it there.
        self.with(|c| Ok(c.execute_batch("VACUUM")?))?;
        self.set_setting(REWRITTEN, "1")?;
        // When this fails, the mark stays and the pass of each minute does it.
        let _ = self.empty_log();
        Ok(())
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
