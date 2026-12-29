//! Who runs beside whom: the slots of the hot queries (#748, D-267), and
//! the one that the server's own work always leaves to the pages (D-310).
//!
//! A small server has two slots. A board computed again in the background, a
//! daily table or the alerts took both, and a page that someone had just
//! opened waited for a query of theirs. These queries now take a turn before
//! their slot, and there is one turn less than there are slots.
//!
//! A turn is held while a query runs, never between two of them, and always
//! taken after the locks of the caller: whoever holds one waits for nothing
//! but a slot, so it always comes back.

use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::SemaphorePermit;

use crate::QueryEngine;

/// Longest a query that runs alone waits for the memory of those before it
/// (D-267). They give it back within milliseconds, but a free-form one may
/// hold some for as long as it runs.
const MEMORY_BACK: Duration = Duration::from_secs(2);

/// The turns of the background queries over `slots` hot ones: all but one,
/// and at least one.
pub(crate) fn background_turns(slots: u32) -> u32 {
    slots.saturating_sub(1).max(1)
}

/// What a query holds while it runs: its turn, when it is a background one,
/// and its slots. A free-form query has neither (D-029).
#[derive(Debug)]
pub(crate) struct Held<'a> {
    _turn: Option<SemaphorePermit<'a>>,
    _slot: Option<SemaphorePermit<'a>>,
}

impl QueryEngine {
    /// This engine, for the work that no page waits for (D-310): the daily
    /// tables, a board computed again or ahead, the alerts, the goals, the
    /// digest. Its hot queries leave one slot free, whatever their number, so
    /// a page never waits for them. A free-form query has its own turn, here
    /// too.
    pub fn behind_pages(&self) -> Self {
        Self {
            background: true,
            ..self.clone()
        }
    }

    /// Whether this engine is one of [`Self::behind_pages`]. What it computes
    /// can wait long for a turn: a page must not wait for the same result.
    #[must_use]
    pub fn is_behind_pages(&self) -> bool {
        self.background
    }

    /// This engine, for the second attempt at a query that ran out of
    /// memory (D-267): on one thread, once the other hot queries are done
    /// and before any new one starts.
    ///
    /// The pool gives the same share to every step that can go to disk, and
    /// a query has each of its steps once per thread. On four threads, with
    /// two more queries beside it, a step of a board's query gets a few
    /// megabytes, whatever the pool. Alone on one thread, it gets more than
    /// ten times as much.
    ///
    /// A background query has no other background one beside it, but leaves
    /// the pages their slot: at worst it fails again, and its caller tries
    /// later.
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
    ///
    /// A background one waits for a turn first ([`Self::behind_pages`]). One
    /// that runs alone takes every turn, and a single slot.
    pub(crate) async fn slot(&self) -> Held<'_> {
        if self.cold {
            return Held {
                _turn: None,
                _slot: None,
            };
        }
        let all = |count| if self.alone { count } else { 1 };
        let (turn, wanted) = if self.background {
            let turns = all(background_turns(self.hot_slots));
            (self.turns.acquire_many(turns).await.ok(), 1)
        } else {
            (None, all(self.hot_slots))
        };
        let slot = self.slots.acquire_many(wanted).await.ok();
        if self.alone {
            self.memory_back().await;
        }
        Held {
            _turn: turn,
            _slot: slot,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::{Limits, QueryResult};

    /// Long enough for a query that nothing holds back to end.
    const PAUSE: Duration = Duration::from_millis(200);

    fn engine(dir: &tempfile::TempDir) -> QueryEngine {
        QueryEngine::new(dir.path(), Limits::default())
    }

    /// `SELECT 1` on `q`, in a task.
    fn one(q: &QueryEngine) -> tokio::task::JoinHandle<Result<QueryResult, crate::QueryError>> {
        let q = q.clone();
        tokio::spawn(async move { q.sql_here("a", "SELECT 1 AS n").await })
    }

    /// The smallest server has two slots, and any has at least one turn.
    #[test]
    fn the_background_has_one_turn_less_than_there_are_slots() {
        assert_eq!(background_turns(2), 1);
        for slots in 2..=8 {
            assert_eq!(background_turns(slots), slots - 1);
        }
        assert_eq!(background_turns(1), 1, "else no background query would run");
    }

    /// D-310: with every background turn taken and more background queries
    /// waiting, a page's query still finds a slot.
    #[tokio::test]
    async fn background_queries_never_hold_back_a_page() {
        let dir = tempfile::tempdir().unwrap();
        let q = engine(&dir);
        let jobs = q.behind_pages();
        let mut running = Vec::new();
        for _ in 0..background_turns(q.hot_slots) {
            running.push(jobs.slot().await);
        }
        let waiting: Vec<_> = (0..4).map(|_| one(&jobs)).collect();
        tokio::time::sleep(PAUSE).await;
        assert!(waiting.iter().all(|w| !w.is_finished()), "no turn left");
        assert_eq!(q.slots.available_permits(), 1, "the pages' one");
        assert!(one(&q).await.unwrap().is_ok());
        drop(running);
        for w in waiting {
            assert!(w.await.unwrap().is_ok(), "each has its turn in the end");
        }
    }

    /// A second attempt in the background runs beside no other background
    /// query, and beside a page's. The pages' own still runs alone.
    #[tokio::test]
    async fn a_background_query_alone_leaves_the_pages_their_slot() {
        let dir = tempfile::tempdir().unwrap();
        let q = engine(&dir);
        let jobs = q.behind_pages();
        let alone = jobs.alone();
        let held = alone.slot().await;
        assert_eq!(q.slots.available_permits() + 1, q.hot_slots as usize);
        assert_eq!(q.turns.available_permits(), 0);
        let next = one(&jobs);
        assert!(one(&q).await.unwrap().is_ok());
        assert!(!next.is_finished());
        drop(held);
        assert!(next.await.unwrap().is_ok());
        let page = q.alone();
        let _held = page.slot().await;
        assert_eq!(q.slots.available_permits(), 0);
    }

    /// The copies made from a background engine are background ones, and a
    /// free-form query takes neither a turn nor a slot there either.
    #[tokio::test]
    async fn what_is_made_from_a_background_engine_stays_behind() {
        let dir = tempfile::tempdir().unwrap();
        let q = engine(&dir);
        assert!(!q.background && !q.patient().background);
        let jobs = q.behind_pages();
        assert!(jobs.patient().background && jobs.alone().background);
        let params = openlens_sqlgen::Params::default();
        assert!(jobs.with_params(&params).background);
        let _all = q.slots.acquire_many(q.hot_slots).await.unwrap();
        let _turns = q.turns.acquire_many(background_turns(q.hot_slots)).await;
        assert!(jobs.cold().sql("a", "SELECT 1 AS n").await.is_ok());
    }

    /// D-310: a daily table is as heavy as a board's query, and waits for a
    /// turn like the others.
    #[tokio::test]
    async fn a_daily_table_waits_for_a_background_turn() {
        let dir = tempfile::tempdir().unwrap();
        let q = engine(&dir);
        let held = q.turns.acquire_many(background_turns(q.hot_slots)).await;
        let table = {
            let q = q.clone();
            tokio::spawn(async move {
                let features = crate::DayFeatures::default();
                q.rollup_day("a", "2026-03-17", Some(&["person_day"]), &features)
                    .await
                    .is_ok()
            })
        };
        tokio::time::sleep(PAUSE).await;
        assert!(!table.is_finished(), "no turn left");
        drop(held);
        assert!(table.await.unwrap());
    }
}
