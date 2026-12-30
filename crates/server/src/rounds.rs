//! The rounds of the background jobs. Each loop of [`crate::jobs::run_jobs`] runs
//! for the life of the process: a round that crashes is logged and the next
//! one still comes.

use std::panic::AssertUnwindSafe;

use futures::FutureExt;

/// Run one piece of background work: `None` when it panicked. What it was
/// doing is dropped, with the locks it held; the panic hook has already
/// written the message and its place.
pub(crate) async fn caught<T>(job: &str, work: impl Future<Output = T>) -> Option<T> {
    let done = AssertUnwindSafe(work).catch_unwind().await;
    if done.is_err() {
        tracing::error!(job, "background work crashed");
    }
    done.ok()
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    /// A flush that crashed while it held its lock: the next ones still
    /// store what is buffered.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn events_are_still_stored_after_a_flush_that_crashed() {
        let dir = tempfile::tempdir().unwrap();
        let policy = openlens_storage::FlushPolicy {
            max_events: 1,
            max_age: Duration::from_millis(100),
        };
        let (mut writer, _) = openlens_storage::Writer::open(dir.path(), policy).unwrap();
        let now = chrono::Utc::now();
        let event = openlens_event::Event {
            uuid: "0191f0c0-0000-7000-8000-000000000001".into(),
            project: "p1".into(),
            event: "$pageview".into(),
            distinct_id: "u1".into(),
            session_id: None,
            timestamp: now,
            received_at: now,
            url: None,
            path: None,
            feature: None,
            role: None,
            account: None,
            plan: None,
            environment: "production".into(),
            release: None,
            flags: None,
            properties: "{}".into(),
        };
        writer.append(&[event]).unwrap();
        let state = crate::AppState {
            meta: Arc::new(openlens_meta::Meta::in_memory().unwrap()),
            writer: Arc::new(Mutex::new(writer)),
            query: openlens_query::QueryEngine::new(dir.path(), openlens_query::Limits::default()),
            data_dir: dir.path().to_path_buf(),
            admin_token_hash: "x".into(),
            session_key: "k".into(),
            boards: Default::default(),
            flushing: Default::default(),
            metrics: Default::default(),
            disk_space: crate::disk_space,
            session_gen: Default::default(),
            caches: Default::default(),
        };
        let flushing = state.flushing.clone();
        let crashed = std::thread::spawn(move || {
            let _held = flushing.lock().unwrap();
            panic!("a flush that crashes");
        });
        assert!(crashed.join().is_err() && state.flushing.is_poisoned());
        tokio::spawn(crate::jobs::run_jobs(
            state.clone(),
            |_| Box::pin(std::future::pending()),
            Duration::from_secs(600),
        ));
        for _ in 0..100 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if state.writer.lock().unwrap().buffered() == 0 {
                return;
            }
        }
        panic!("nothing is stored any more");
    }

    #[tokio::test]
    async fn a_round_that_crashes_leaves_the_next_ones_and_its_lock_free() {
        let lock = tokio::sync::Mutex::new(0);
        let mut ended = Vec::new();
        for round in 0..3 {
            let r = super::caught("test", async {
                let mut rounds = lock.lock().await;
                *rounds += 1;
                tokio::task::yield_now().await;
                assert!(round != 1, "the second round crashes");
                round
            });
            ended.push(r.await);
        }
        assert_eq!(ended, [Some(0), None, Some(2)]);
        assert_eq!(*lock.lock().await, 3);
    }
}
