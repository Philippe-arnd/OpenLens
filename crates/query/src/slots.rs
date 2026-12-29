//! Who runs beside whom: the slots of the hot queries (#748, D-267).

use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::SemaphorePermit;

use crate::QueryEngine;

/// Longest a query that runs alone waits for the memory of those before it
/// (D-267). They give it back within milliseconds, but a free-form one may
/// hold some for as long as it runs.
const MEMORY_BACK: Duration = Duration::from_secs(2);

impl QueryEngine {
    /// This engine, for the second attempt at a query that ran out of
    /// memory (D-267): on one thread, once the other hot queries are done
    /// and before any new one starts.
    ///
    /// The pool gives the same share to every step that can go to disk, and
    /// a query has each of its steps once per thread. On four threads, with
    /// two more queries beside it, a step of a board's query gets a few
    /// megabytes, whatever the pool. Alone on one thread, it gets more than
    /// ten times as much.
    pub(crate) fn alone(&self) -> Self {
        Self {
            alone: true,
            ..self.clone()
        }
    }

    /// Whether a step of a query still counts in the shares of the pool. Each
    /// of them keeps a handle on it, also before it takes any memory.
    pub(crate) fn pool_in_use(&self) -> bool {
        let pool = self.runtime.as_ref().map(|r| &r.memory_pool);
        pool.is_some_and(|pool| Arc::strong_count(pool) > 1)
    }

    /// Wait until the pool is whole again, for [`MEMORY_BACK`] at most. A
    /// query that ran out of memory returns before all its threads have
    /// stopped. Its second attempt has no other hot query beside it, but
    /// would still share the pool with the first one, and fail as well.
    async fn memory_back(&self) {
        let until = Instant::now() + MEMORY_BACK;
        while self.pool_in_use() && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// What a query of this copy holds while it runs. A hot query waits for
    /// a slot before its time limit starts, and one that runs alone for all
    /// of them. Each attempt takes its own, so one that runs again holds none
    /// while it waits. The slots are given in the order they are asked for:
    /// the queries before it end first.
    pub(crate) async fn slot(&self) -> Option<SemaphorePermit<'_>> {
        let slot = if self.cold {
            None
        } else {
            let wanted = if self.alone { self.hot_slots } else { 1 };
            self.slots.acquire_many(wanted).await.ok()
        };
        if self.alone {
            self.memory_back().await;
        }
        slot
    }
}
