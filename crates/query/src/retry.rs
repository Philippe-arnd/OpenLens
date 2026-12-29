//! A query that lost a file runs once more: a segment (#459), or a daily
//! table made again meanwhile (D-271). So does one that ran out of the
//! shared pool, when more of it can be had (D-071, D-267).
//!
//! Compaction, click trimming and erasure replace a day's files while
//! queries run. A query that listed the day before the rewrite then opens a
//! file that is gone, and failed with a storage error. The listing is not
//! cached (#272), so the same query run again sees the new files, and no
//! file is taken away while it runs.
//!
//! A daily table made again keeps its name. A query that listed it before
//! reads the new file with the size and the footer of the old one, and
//! fails with an error that does not say so. Any error counts then, once a
//! table was written, rewritten without someone or deleted since the query
//! started ([`changes`]), or while it did. No table changes while the query
//! runs again: after a change of the feature map, hundreds are made one after
//! the other, and an erasure changes those of every day, so it could lose
//! another one.
//!
//! A board runs some forty queries, several at a time, in one memory pool
//! (D-033, D-051). A step of a query gets an equal share of the pool, which
//! shrinks with the number of queries and of threads each one runs on. So a
//! query could run out of memory for want of a share, not of a pool, fail
//! the whole board, and leave nothing to cache: the next page computed the
//! board again, and failed again as often. What it gets then ([`Second`]):
//!
//! - a query of the server's own runs again alone and on one thread, which
//!   leaves it the whole pool (D-267);
//! - a free-form one runs again when the others are done, or after
//!   [`CALM`], one at a time (D-071). It may scan anything, so it never
//!   makes the others wait.
//!
//! A query that ran out of memory with nothing more to get is too big: it
//! is not run again.

use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use openlens_storage::rollup::{changes, generation, unchanged};
use tokio::sync::{Notify, Semaphore};

use crate::QueryError;

/// Queries running now, in this process.
static RUNNING: AtomicUsize = AtomicUsize::new(0);
/// Woken when the last running query ends.
static IDLE: Notify = Notify::const_new();
/// One retry after running out of memory at a time.
static RETRY: Semaphore = Semaphore::const_new(1);
/// Longest wait for the other queries before running again anyway.
const CALM: Duration = Duration::from_secs(10);

/// Counts a query as running while it lives.
pub(crate) struct Running;

impl Running {
    pub(crate) fn start() -> Self {
        RUNNING.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if RUNNING.fetch_sub(1, Ordering::SeqCst) == 1 {
            IDLE.notify_waiters();
        }
    }
}

/// Wait until no query runs, for [`CALM`] at most.
async fn calm() {
    let wait = async {
        loop {
            let mut idle = std::pin::pin!(IDLE.notified());
            idle.as_mut().enable();
            if RUNNING.load(Ordering::SeqCst) == 0 {
                return;
            }
            idle.await;
        }
    };
    let _ = tokio::time::timeout(CALM, wait).await;
}

/// The second attempt at a query that ran out of memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Second {
    /// Free-form (cold): as the first one, once the other queries are done.
    AfterOthers,
    /// Any other: alone and on one thread, the first one ran on `threads`.
    Alone {
        /// The threads of the first attempt.
        threads: usize,
    },
}

impl Second {
    /// Whether it can get more memory than the first attempt had, which
    /// ended beside other queries or not (`crowded`).
    fn gets_more(self, crowded: bool) -> bool {
        match self {
            Self::AfterOthers => crowded,
            Self::Alone { threads } => crowded || threads > 1,
        }
    }
}

/// The changes of daily tables so far, and the erasures.
fn replaced_so_far() -> (usize, u64) {
    (changes(), generation())
}

/// Whether `e` is about the text of the query, which DataFusion refuses
/// before it opens a file.
fn of_the_text(e: &QueryError) -> bool {
    const ABOUT: [&str; 4] = [
        "SQL error: ",
        "Error during planning: ",
        "Schema error: ",
        "This feature is not implemented: ",
    ];
    matches!(e, QueryError::Rejected(m) if ABOUT.iter().any(|a| m.starts_with(a)))
}

/// Whether `e` says a listed Parquet file was gone when it was opened.
pub(crate) fn segment_gone(e: &QueryError) -> bool {
    match e {
        QueryError::Rejected(m) | QueryError::Storage(m) => {
            m.contains(".parquet")
                && (m.contains("No such file or directory") || m.contains("not found"))
        }
        _ => false,
    }
}

/// Run `attempt`, and again if a file was replaced meanwhile (D-271), or if
/// it ran out of memory and can get more of it as `second` says: once for
/// each reason. `attempt` is told whether to run alone.
pub(crate) async fn once_more<T, F, Fut>(second: Second, mut attempt: F) -> Result<T, QueryError>
where
    F: FnMut(bool) -> Fut,
    Fut: Future<Output = Result<T, QueryError>>,
{
    let before = replaced_so_far();
    let (mut replaced, mut starved, mut alone) = (false, false, false);
    // Held until the end: by a query that lost a file, so that no daily
    // table is written, and by a free-form one that ran out of memory. The
    // turn is always taken first. In the other order, one could wait for the
    // turn of another that waits for a table to be written, which waits for
    // the first one.
    let (mut no_table, mut _turn) = (None, None);
    loop {
        let (r, crowded) = {
            let _running = Running::start();
            let r = attempt(alone).await;
            // Others were running when it ended (itself still counted).
            (r, RUNNING.load(Ordering::SeqCst) > 1)
        };
        match r {
            Err(e @ (QueryError::Rejected(_) | QueryError::Storage(_))) if !replaced => {
                // An import can write for minutes: whoever mistyped a query
                // does not wait for it.
                if of_the_text(&e) && replaced_so_far() == before {
                    return Err(e);
                }
                // Taken once the change under way, if any, is made: it counts
                // then, also when the query started in the middle of it.
                let held = unchanged().await;
                if !segment_gone(&e) && replaced_so_far() == before {
                    return Err(e);
                }
                tracing::debug!(%e, "a file was replaced during the query; running it again");
                no_table = Some(held);
                replaced = true;
            }
            Err(QueryError::TooBig) if !starved && second.gets_more(crowded) => {
                starved = true;
                if second == Second::AfterOthers {
                    tracing::info!(
                        "a query ran out of memory beside others; running it again after them"
                    );
                    let held = no_table.take().is_some();
                    _turn = RETRY.acquire().await.ok();
                    calm().await;
                    if held {
                        no_table = Some(unchanged().await);
                    }
                } else {
                    tracing::info!("a query ran out of memory; running it again alone");
                    alone = true;
                }
            }
            r => return r,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use openlens_storage::rollup::replacing;

    use super::*;

    /// The message DataFusion gave when compaction replaced a day during a
    /// board (2026-11-25).
    const GONE: &str = "Parquet error: Parquet error: Failed to fetch metadata for file \
        tmp/data/events/project=default/date=2026-08-31/01a212d1.parquet: Object Store error: \
        Object at location /tmp/data/events/project=default/date=2026-08-31/01a212d1.parquet \
        not found: No such file or directory (os error 2)";

    #[tokio::test]
    async fn a_lost_segment_runs_once_more_and_nothing_else_does() {
        let mut calls = 0;
        let r = once_more(Second::AfterOthers, |_| {
            calls += 1;
            let first = calls == 1;
            async move {
                if first {
                    Err(QueryError::Storage(GONE.into()))
                } else {
                    Ok(7)
                }
            }
        })
        .await;
        assert_eq!(r.unwrap(), 7);
        assert_eq!(calls, 2);

        // Other errors, and a second loss in a row, are returned as they are.
        let mut calls = 0;
        let r: Result<i32, _> = once_more(Second::AfterOthers, |_| {
            calls += 1;
            async { Err(QueryError::Rejected("syntax error".into())) }
        })
        .await;
        assert!(r.is_err());
        assert_eq!(calls, 1);
        let mut calls = 0;
        let r: Result<i32, _> = once_more(Second::AfterOthers, |_| {
            calls += 1;
            async { Err(QueryError::Storage(GONE.into())) }
        })
        .await;
        assert!(r.is_err());
        assert_eq!(calls, 2);
        assert!(!segment_gone(&QueryError::TooBig));

        // A daily table written meanwhile (D-271), whatever the error says.
        let mut calls = 0;
        let r = once_more(Second::AfterOthers, |_| {
            calls += 1;
            let first = calls == 1;
            async move {
                if first {
                    let write = || replacing(|| ());
                    tokio::task::spawn_blocking(write).await.unwrap();
                    Err(QueryError::Rejected("Corrupt footer".into()))
                } else {
                    Ok(7)
                }
            }
        })
        .await;
        assert_eq!(r.unwrap(), 7);
        assert_eq!(calls, 2);

        // Or an erasure, which rewrites old tables: this one stops at once,
        // and counts all the same.
        let mut calls = 0;
        let r = once_more(Second::AfterOthers, |_| {
            calls += 1;
            let first = calls == 1;
            async move {
                if first {
                    let (root, ids) = (
                        std::path::Path::new(""),
                        [("bob".to_owned(), i64::MAX)].into(),
                    );
                    assert!(openlens_storage::erase(root, "not a project", &ids).is_err());
                    Err(QueryError::Rejected("Corrupt footer".into()))
                } else {
                    Ok(7)
                }
            }
        })
        .await;
        assert_eq!(r.unwrap(), 7);
        assert_eq!(calls, 2);
    }

    /// A daily table that is being written until the first result is dropped,
    /// and its thread.
    async fn writing() -> (std::sync::mpsc::Sender<()>, tokio::task::JoinHandle<()>) {
        let (end, ended) = std::sync::mpsc::channel::<()>();
        let (began, begun) = tokio::sync::oneshot::channel();
        let table = move || {
            replacing(|| {
                let _ = began.send(());
                let _ = ended.recv();
            });
        };
        let thread = tokio::task::spawn_blocking(table);
        begun.await.unwrap();
        (end, thread)
    }

    /// A query can start while a table is being replaced, and read the new
    /// file with the size of the old one: it runs again all the same.
    #[tokio::test]
    async fn a_query_that_starts_during_a_change_runs_once_more() {
        let (end, table) = writing().await;
        let mut runs = 0;
        let query = tokio::spawn(once_more(Second::AfterOthers, move |_| {
            runs += 1;
            let run = runs;
            async move {
                if run == 1 {
                    Err(QueryError::Rejected("Corrupt footer".into()))
                } else {
                    Ok(run)
                }
            }
        }));
        tokio::time::sleep(Duration::from_millis(50)).await;
        drop(end);
        table.await.unwrap();
        assert_eq!(query.await.unwrap().unwrap(), 2);
    }

    /// A mistake in the query is told at once, also while a table is being
    /// written or an import stores its events. Any other error waits: the
    /// table may be the reason.
    #[tokio::test]
    async fn a_mistake_in_the_query_does_not_wait_for_a_table() {
        let dir = tempfile::tempdir().unwrap();
        let q = crate::QueryEngine::new(dir.path(), crate::Limits::default());
        let (end, table) = writing().await;
        for sql in [
            "SELCT 1",
            "SELECT count(*) FROM nowhere",
            "SELECT sesion_id FROM events",
        ] {
            let told = tokio::time::timeout(CALM, q.sql("p", sql)).await;
            assert!(matches!(told, Ok(Err(QueryError::Rejected(_)))), "{sql}");
        }
        let footer = || {
            once_more(Second::AfterOthers, |_| async {
                Err::<i32, _>(QueryError::Rejected("Corrupt footer".into()))
            })
        };
        let soon = Duration::from_millis(200);
        assert!(tokio::time::timeout(soon, footer()).await.is_err());
        drop(end);
        table.await.unwrap();
        assert!(footer().await.is_err());
    }

    /// Two free-form queries that each lose a file and run out of memory, in
    /// opposite orders, with a table waiting to be written: none of the three
    /// waits for the others for ever.
    #[tokio::test]
    async fn queries_that_run_again_for_both_reasons_do_not_block_each_other() {
        // Another query beside them, so that more memory can be had.
        let other = Running::start();
        let (go, wait) = tokio::sync::oneshot::channel::<()>();
        fn gone() -> Result<i32, QueryError> {
            Err(QueryError::Storage(GONE.into()))
        }
        let mut wait = Some(wait);
        let mut runs = 0;
        // Loses a file, then runs out of memory once told to.
        let file_first = tokio::spawn(once_more(Second::AfterOthers, move |_| {
            runs += 1;
            let (run, wait) = (runs, (runs == 2).then(|| wait.take()).flatten());
            async move {
                if let Some(wait) = wait {
                    let _ = wait.await;
                }
                match run {
                    1 => gone(),
                    2 => Err(QueryError::TooBig),
                    _ => Ok(run),
                }
            }
        }));
        let mut runs = 0;
        // Runs out of memory, then loses a file.
        let memory_first = tokio::spawn(once_more(Second::AfterOthers, move |_| {
            runs += 1;
            let run = runs;
            async move {
                match run {
                    1 => Err(QueryError::TooBig),
                    2 => gone(),
                    _ => Ok(run),
                }
            }
        }));
        let pause = || tokio::time::sleep(Duration::from_millis(100));
        pause().await;
        let table = tokio::task::spawn_blocking(|| replacing(|| ()));
        pause().await;
        go.send(()).unwrap();
        pause().await;
        drop(other);
        let all = async {
            assert_eq!(file_first.await.unwrap().unwrap(), 3);
            assert_eq!(memory_first.await.unwrap().unwrap(), 3);
            table.await.unwrap();
        };
        tokio::time::timeout(CALM * 3, all).await.unwrap();
    }

    /// D-071: out of memory while another query ran, the query runs again
    /// once the other is done.
    #[tokio::test]
    async fn out_of_memory_beside_another_query_runs_again_after_it() {
        let (end, ended) = tokio::sync::oneshot::channel::<()>();
        let (go, started) = tokio::sync::oneshot::channel::<()>();
        let mut ended = Some(ended);
        let mut go = Some(go);
        // Another query, running until it is told to end. It says when it
        // runs: `RUNNING` is shared with the other tests of this binary, so
        // reading it could see their queries instead (#533).
        let other = tokio::spawn(once_more(Second::AfterOthers, move |_| {
            let e = ended.take();
            let g = go.take();
            async move {
                if let Some(g) = g {
                    let _ = g.send(());
                }
                if let Some(e) = e {
                    let _ = e.await;
                }
                Ok::<_, QueryError>(1)
            }
        }));
        started.await.unwrap();
        let mut end = Some(end);
        let mut calls = 0;
        let r = once_more(Second::AfterOthers, |_| {
            calls += 1;
            let first = calls == 1;
            let end = end.take();
            async move {
                if first {
                    // The other ends once this one has failed.
                    tokio::spawn(async move {
                        if let Some(end) = end {
                            let _ = end.send(());
                        }
                    });
                    Err(QueryError::TooBig)
                } else {
                    Ok(2)
                }
            }
        })
        .await;
        assert_eq!(r.unwrap(), 2);
        assert_eq!(calls, 2, "run once more");
        assert_eq!(other.await.unwrap().unwrap(), 1);
    }

    /// D-267: a query of the server's own runs again alone, once.
    #[tokio::test]
    async fn out_of_memory_on_several_threads_runs_again_alone() {
        let second = Second::Alone { threads: 4 };
        let mut asked = Vec::new();
        let r = once_more(second, |alone| {
            asked.push(alone);
            async move {
                if alone {
                    Ok(1)
                } else {
                    Err(QueryError::TooBig)
                }
            }
        })
        .await;
        assert_eq!(r.unwrap(), 1);
        assert_eq!(asked, [false, true]);

        let mut asked = Vec::new();
        let r: Result<i32, _> = once_more(second, |alone| {
            asked.push(alone);
            async { Err(QueryError::TooBig) }
        })
        .await;
        assert!(matches!(r, Err(QueryError::TooBig)));
        assert_eq!(asked, [false, true], "too big alone is too big");
    }

    /// A long query may lose a segment and run out of memory: each has its
    /// second attempt, and neither gives the other one more.
    #[tokio::test]
    async fn a_lost_segment_and_no_memory_left_each_run_it_again_once() {
        let mut asked = Vec::new();
        let r: Result<i32, _> = once_more(Second::Alone { threads: 4 }, |alone| {
            asked.push(alone);
            let first = asked.len() == 1;
            async move {
                Err(if first {
                    QueryError::Storage(GONE.into())
                } else {
                    QueryError::TooBig
                })
            }
        })
        .await;
        assert!(matches!(r, Err(QueryError::TooBig)));
        assert_eq!(asked, [false, false, true]);
    }

    /// What ran alone on one thread, or free-form with nothing beside it,
    /// had all there is.
    #[test]
    fn a_second_attempt_that_gets_no_more_memory_is_not_made() {
        for second in [Second::AfterOthers, Second::Alone { threads: 1 }] {
            assert!(second.gets_more(true) && !second.gets_more(false));
        }
        assert!(Second::Alone { threads: 2 }.gets_more(false));
    }
}
