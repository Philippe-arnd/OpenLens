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

/// D-267: a query that runs alone starts once the hot ones before it are
/// done, and those that come after it wait, even for a slot that is free.
#[tokio::test]
async fn a_query_alone_runs_with_no_other_hot_query() {
    let dir = tempfile::tempdir().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let config = |q: &QueryEngine| q.session().unwrap().copied_config();
    assert_eq!(config(&q.alone()).target_partitions(), 1);
    assert_eq!(config(&q).target_partitions(), host::query_threads());

    let running = q.slots.clone().acquire_owned().await.unwrap();
    let alone = {
        let q = q.alone();
        tokio::spawn(async move { q.sql_here("a", "SELECT 1 AS n").await })
    };
    let pause = || tokio::time::sleep(std::time::Duration::from_millis(200));
    pause().await;
    let next = {
        let q = q.clone();
        tokio::spawn(async move { q.sql("a", "SELECT 2 AS n").await })
    };
    pause().await;
    assert!(!alone.is_finished(), "a hot query still runs");
    assert!(!next.is_finished(), "its turn comes after the one alone");
    drop(running);
    assert_eq!(alone.await.unwrap().unwrap().rows[0]["n"], 1);
    assert_eq!(next.await.unwrap().unwrap().rows[0]["n"], 2);
}

/// A query that needs memory: the values of a group are held until its count
/// is known.
const NEEDS_MEMORY: &str = "SELECT value % 3 AS k, count(DISTINCT value) AS a, \
    count(DISTINCT -value) AS b FROM generate_series(1, 60000) GROUP BY value % 3";

/// D-267: the threads of a query that ran out of memory stop after it has
/// returned. What they still hold is missing to its second attempt, so that
/// one waits for it. It does not wait for ever for what a free-form query
/// holds.
#[tokio::test]
async fn a_query_alone_waits_for_the_memory_of_the_one_before_it() {
    use datafusion::execution::memory_pool::MemoryConsumer;
    let dir = tempfile::tempdir().unwrap();
    let limits = Limits::default();
    let q = QueryEngine::new(dir.path(), limits);
    assert!(!q.pool_in_use());
    let hold = |bytes| {
        let pool = &q.runtime.as_ref().unwrap().memory_pool;
        let held = MemoryConsumer::new("before").register(pool);
        held.try_grow(bytes).unwrap();
        held
    };
    let held = hold(limits.memory);
    assert!(q.pool_in_use());
    let beside = q.sql_here("a", NEEDS_MEMORY).await;
    assert!(matches!(beside, Err(QueryError::TooBig)), "{beside:?}");
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        drop(held);
    });
    let rows = q.alone().sql_here("a", NEEDS_MEMORY).await.unwrap().rows;
    assert_eq!(rows.len(), 3);
    let _held = hold(1);
    let rows = q.alone().sql_here("a", "SELECT 1 AS n").await.unwrap().rows;
    assert_eq!(rows[0]["n"], 1);
}

/// D-267: the pool is shared out between the steps of the queries, and a
/// query has each step once per thread. So a query fits a smaller pool on
/// one thread than on several, and one that ran out of memory gets there by
/// its second attempt.
#[tokio::test]
async fn a_query_too_big_on_several_threads_is_answered_alone() {
    if host::query_threads() == 1 {
        return; // nothing to compare
    }
    const SQL: &str = NEEDS_MEMORY;
    let dir = tempfile::tempdir().unwrap();
    let engine = |memory| {
        let limits = Limits {
            memory,
            ..Limits::default()
        };
        QueryEngine::new(dir.path(), limits)
    };
    // From 512 KiB up, a quarter more each time: the smallest pool that is
    // enough for one thread, and the largest that is too small for several.
    let sizes = std::iter::successors(Some(512 * 1024_usize), |m| Some(m + m / 4)).take(32);
    let (mut alone, mut too_small) = (None, 0);
    for memory in sizes {
        let q = engine(memory);
        if alone.is_none() && q.alone().sql_here("a", SQL).await.is_ok() {
            alone = Some(memory);
        }
        if q.sql_here("a", SQL).await.is_ok() {
            break;
        }
        too_small = memory;
    }
    let alone = alone.unwrap();
    assert!(alone < too_small, "{alone} and {too_small} bytes");
    let rows = engine(too_small).sql("a", SQL).await.unwrap().rows;
    assert_eq!(rows.len(), 3);
}

/// D-267: what the server computes once and keeps may take longer than what
/// someone waits for each time, with the same memory.
#[test]
fn a_patient_engine_only_waits_longer() {
    let dir = tempfile::tempdir().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let patient = q.patient();
    assert!(patient.limits.timeout > q.limits.timeout);
    assert_eq!(patient.limits.memory, q.limits.memory);
    assert_eq!(patient.limits.max_rows, q.limits.max_rows);
    let long = Limits {
        timeout: 2 * patient.limits.timeout,
        ..Limits::default()
    };
    let q = QueryEngine::new(dir.path(), long);
    assert_eq!(q.patient().limits.timeout, long.timeout, "never shorter");
}

/// D-267: queries that fail one after the other, each after its own limit,
/// do not keep the others waiting for as long as there are queries.
#[tokio::test]
async fn the_queries_of_a_board_stop_together() {
    let dir = tempfile::tempdir().unwrap();
    let mut board = QueryEngine::new(dir.path(), Limits::default()).patient();
    assert!(board.time_left() <= board.limits.timeout);
    assert!(board.sql("p", "SELECT 1 AS n").await.is_ok());
    let started = board.end.unwrap() - TOGETHER;
    board.end = Some(started);
    let late = board.sql("p", "SELECT 1 AS n").await;
    assert!(matches!(late, Err(QueryError::Timeout(_))), "{late:?}");
    let alone = board.alone().sql("p", "SELECT 1 AS n").await;
    assert!(alone.is_err(), "nor does a second attempt");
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

/// A query too big for its memory writes rows in files. They are in the data
/// directory, where the next start deletes the ones a crash left (#1227).
#[test]
fn the_temporary_files_of_queries_do_not_outlive_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    let place = dir.path().join(SPILLED);
    let left = place.join("datafusion-1").join("rows");
    std::fs::create_dir_all(left.parent().unwrap()).unwrap();
    std::fs::write(&left, "someone's").unwrap();
    delete_spilled(dir.path());
    let q = QueryEngine::new(dir.path(), Limits::default());
    assert!(!left.exists());
    let disk = &q.runtime.as_ref().unwrap().disk_manager;
    let now = disk.temp_dir_paths();
    assert!(!now.is_empty() && now.iter().all(|p| p.starts_with(&place)));
    // They leave room on that disk for the events.
    assert_eq!(disk.max_temp_directory_size(), SPILLED_AT_MOST);
}

/// An export has an engine of its own on the data of the server (#1227): the
/// queries of the server go on writing in their files.
#[test]
fn another_engine_leaves_the_temporary_files_of_the_first() {
    let dir = tempfile::tempdir().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let disk = &q.runtime.as_ref().unwrap().disk_manager;
    let running = disk.create_tmp_file("a query").unwrap();
    drop(QueryEngine::new(dir.path(), Limits::default()));
    assert!(running.path().is_some_and(Path::exists));
    assert!(disk.create_tmp_file("the next one").is_ok());
}
