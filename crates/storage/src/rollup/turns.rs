//! Queries that run again and the changes of the files they read take turns.
//!
//! A query lists a daily table or a file of events, then opens it. When the
//! file is replaced or deleted in between it fails, and runs once more
//! (D-271). No file goes away while it does, or the second time could fail as
//! the first one: an erasure goes from day to day, and changes the files of
//! each.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use tokio::sync::{RwLock, RwLockReadGuard};

/// Held to change daily tables or to delete files of events, and shared by the queries that run again
/// because a file was replaced.
static TABLES: RwLock<()> = RwLock::const_new(());
/// Changes so far. It moves while [`TABLES`] is held, so whoever takes a
/// turn sees the change that went before.
static CHANGES: AtomicUsize = AtomicUsize::new(0);

/// How long [`changing`] waits for its turn, then the change is made all the
/// same. A protection: an erasure must not depend on how long an import or a
/// query lasts, and a query that then fails says so.
const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// Write a daily table with `write`, over the one that queries may be
/// reading: those that fail for it run once more. Call it on a blocking
/// thread, since it waits for the queries already running again.
pub fn replacing<T>(write: impl FnOnce() -> T) -> T {
    let _alone = TABLES.blocking_write();
    let done = write();
    CHANGES.fetch_add(1, Ordering::SeqCst);
    done
}

/// [`replacing`] for the erasures and the compaction, which take a turn for
/// each file and wait for [`LONGEST_WAIT`] at most. Not to be called inside
/// [`replacing`].
pub(crate) fn changing<T>(change: impl FnOnce() -> T) -> T {
    let since = Instant::now();
    let mut alone = TABLES.try_write();
    while alone.is_err() && since.elapsed() < LONGEST_WAIT {
        std::thread::sleep(Duration::from_millis(5));
        alone = TABLES.try_write();
    }
    let done = change();
    CHANGES.fetch_add(1, Ordering::SeqCst);
    done
}

/// How many times a turn was taken to change a file so far.
pub fn changes() -> usize {
    CHANGES.load(Ordering::SeqCst)
}

/// Wait for the change being made, if any, then keep the next ones away as
/// long as the result lives.
pub async fn unchanged() -> RwLockReadGuard<'static, ()> {
    TABLES.read().await
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use super::*;

    /// An erasure waits for the queries that run again, and counts as a
    /// change for the ones that started before its end.
    #[test]
    fn an_erasure_takes_its_turn_and_counts() {
        // Others of this process may be changing theirs.
        let reading = loop {
            if let Ok(turn) = TABLES.try_read() {
                break turn;
            }
        };
        let (before, done) = (changes(), AtomicBool::new(false));
        std::thread::scope(|s| {
            s.spawn(|| changing(|| done.store(true, Ordering::SeqCst)));
            std::thread::sleep(Duration::from_millis(100));
            assert!(!done.load(Ordering::SeqCst), "a query is running again");
            assert_eq!(changes(), before);
            drop(reading);
        });
        assert!(done.load(Ordering::SeqCst));
        assert!(changes() > before);
    }
}
