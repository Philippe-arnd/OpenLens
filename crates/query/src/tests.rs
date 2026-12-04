use super::*;

/// A short time limit, for a cold query that must give up waiting.
fn brief() -> Limits {
    Limits {
        timeout: std::time::Duration::from_millis(50),
        ..Limits::default()
    }
}

/// Every cold turn of `q`, held until dropped.
fn all_cold_turns(q: &QueryEngine) -> tokio::sync::SemaphorePermit<'_> {
    q.cold_turn
        .try_acquire_many(u32::try_from(COLD_TURNS).unwrap())
        .unwrap()
}

/// #677: cold queries above the cap wait for a turn instead of running,
/// and run once one is free; hot ones never wait for it.
#[tokio::test]
async fn cold_queries_above_the_cap_wait_and_hot_ones_never_do() {
    let dir = tempfile::tempdir().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let held = q
        .cold_turn
        .clone()
        .try_acquire_many_owned(u32::try_from(COLD_TURNS).unwrap())
        .unwrap();
    let waiting = {
        let q = q.clone();
        tokio::spawn(async move { q.cold().sql("a", "SELECT 1 AS n").await })
    };
    assert_eq!(
        q.sql("a", "SELECT 1 AS n").await.unwrap().rows[0]["n"],
        1,
        "a hot query does not take a cold turn"
    );
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(!waiting.is_finished(), "no turn free, the cold query waits");
    drop(held);
    assert_eq!(waiting.await.unwrap().unwrap().rows[0]["n"], 1);
}

/// #677: the wait is bounded by the time limit, then the query is busy.
#[tokio::test]
async fn a_cold_query_gives_up_waiting_at_its_time_limit() {
    let dir = tempfile::tempdir().unwrap();
    let q = QueryEngine::new(dir.path(), brief());
    let _held = all_cold_turns(&q);
    assert!(matches!(
        q.cold().sql("a", "SELECT 1 AS n").await,
        Err(QueryError::Busy)
    ));
}

/// #458: a cold query on one engine does not make another engine's
/// cold query busy (the server's tests run many engines at once).
#[tokio::test]
async fn engines_take_cold_turns_on_their_own() {
    let dir = tempfile::tempdir().unwrap();
    let a = QueryEngine::new(dir.path(), brief());
    let b = QueryEngine::new(dir.path(), Limits::default());
    let _held = all_cold_turns(&a);
    assert!(matches!(
        a.cold().sql("p", "SELECT 1 AS n").await,
        Err(QueryError::Busy)
    ));
    assert_eq!(
        b.cold().sql("p", "SELECT 1 AS n").await.unwrap().rows[0]["n"],
        1
    );
}

/// #748: hot queries wait for a slot when the slots (from the pool and the
/// query threads) are all taken, and run once one is free; cold ones keep
/// their own turn.
#[tokio::test]
async fn hot_queries_wait_for_a_free_slot() {
    let dir = tempfile::tempdir().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let all = u32::try_from(q.slots.available_permits()).unwrap();
    let held = q.slots.clone().acquire_many_owned(all).await.unwrap();
    let waiting = {
        let q = q.clone();
        tokio::spawn(async move { q.sql("a", "SELECT 1 AS n").await })
    };
    assert_eq!(
        q.cold().sql("a", "SELECT 1 AS n").await.unwrap().rows[0]["n"],
        1,
        "a cold query does not take a slot"
    );
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(!waiting.is_finished(), "no slot free, the hot query waits");
    drop(held);
    assert_eq!(waiting.await.unwrap().unwrap().rows[0]["n"], 1);
}

#[test]
fn running_out_of_memory_is_said_plainly() {
    let e = friendly(QueryError::Rejected(
        "Resources exhausted: Failed to allocate 1 GB for HashJoin".into(),
    ));
    assert!(matches!(e, QueryError::TooBig));
    assert!(matches!(
        friendly(QueryError::Rejected("syntax".into())),
        QueryError::Rejected(_)
    ));
}

/// #515: a query nobody waits for any more (a cancelled board job, a
/// request that timed out) stops on the query runtime instead of running
/// to its end.
#[tokio::test]
async fn a_query_nobody_waits_for_stops() {
    struct Dropped(std::sync::mpsc::Sender<()>);
    impl Drop for Dropped {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }
    let (dropped, gone) = std::sync::mpsc::channel();
    let (started, running) = std::sync::mpsc::channel();
    let waiting = tokio::spawn(offload(async move {
        let _guard = Dropped(dropped);
        let _ = started.send(());
        std::future::pending::<()>().await;
        Ok::<(), QueryError>(())
    }));
    let wait = |rx: std::sync::mpsc::Receiver<()>| {
        tokio::task::spawn_blocking(move || rx.recv_timeout(std::time::Duration::from_secs(10)))
    };
    wait(running).await.unwrap().unwrap();
    waiting.abort();
    assert!(
        wait(gone).await.unwrap().is_ok(),
        "the query task was dropped, not left running"
    );
}
