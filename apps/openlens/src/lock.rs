//! One server per data directory (D-284).
//!
//! Two servers on the same data lose events: the second takes over the
//! first one's write-ahead log. The server holds an advisory lock on
//! `openlens.lock` in the data directory for as long as it runs.
//!
//! The operating system lets the lock go when the process ends, however it
//! ends, so a crash leaves nothing to clean up; the file itself stays, and
//! means nothing. The subcommands do not take it: `backup` works beside a
//! running server.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;
use std::time::{Duration, Instant};

const FILE: &str = "openlens.lock";

/// How long a start waits for the server before it to finish stopping, or
/// for a network filesystem to notice that it is gone.
pub const WAIT: Duration = Duration::from_secs(10);

/// Lock `data`, waiting up to `wait` for another server to let it go. The
/// lock lasts as long as the returned file. `None` when the filesystem has
/// no locks, or does not let the file be made: the server starts without
/// one, as it did before there was a lock, and the log says so.
///
/// # Errors
/// Another server runs on this directory.
pub fn hold(data: &Path, wait: Duration) -> Result<Option<File>, String> {
    let path = data.join(FILE);
    let opened = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path);
    let file = match opened {
        Ok(file) => file,
        Err(err) => {
            tracing::warn!(path = %path.display(), %err, "the data directory cannot be locked: never start a second server on it");
            return Ok(None);
        }
    };
    let since = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(TryLockError::WouldBlock) if since.elapsed() < wait => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(TryLockError::WouldBlock) => {
                return Err(format!(
                    "another OpenLens server runs on {}: only one can, so this one does not start. \
                     Stop the other one first (an update must stop the old server before it starts the new one)",
                    data.display()
                ));
            }
            Err(TryLockError::Error(err)) => {
                tracing::warn!(path = %path.display(), %err, "the data directory cannot be locked: never start a second server on it");
                return Ok(None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn a_second_server_is_refused_until_the_first_one_is_gone() {
        let d = tempfile::tempdir().unwrap();
        let first = hold(d.path(), Duration::ZERO).unwrap();
        assert!(first.is_some());
        let err = hold(d.path(), Duration::ZERO).unwrap_err();
        assert!(err.contains("another OpenLens"), "{err}");
        // What the end of a process does, a crash included: the file stays,
        // and does not block the next start.
        drop(first);
        assert!(d.path().join(FILE).exists());
        assert!(hold(d.path(), Duration::ZERO).unwrap().is_some());
    }

    #[test]
    fn a_start_waits_for_the_server_that_is_stopping() {
        let d = tempfile::tempdir().unwrap();
        let first = hold(d.path(), Duration::ZERO).unwrap();
        std::thread::scope(|s| {
            let next = s.spawn(|| hold(d.path(), Duration::from_secs(60)));
            std::thread::sleep(Duration::from_millis(150));
            drop(first);
            assert!(next.join().unwrap().unwrap().is_some());
        });
    }

    #[test]
    fn a_directory_that_cannot_be_locked_does_not_stop_the_start() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join(FILE)).unwrap();
        assert!(hold(d.path(), Duration::ZERO).unwrap().is_none());
    }
}
