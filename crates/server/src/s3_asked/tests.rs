//! What an admin asks of S3, against an endpoint in memory.

#![allow(clippy::unwrap_used)]
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::*;
use crate::cold::tests::store::{Store, fake_store};

/// A server with the project `p`, and its S3 destination under `prod/`.
fn server(dir: &std::path::Path) -> (AppState, Store) {
    let (url, store) = fake_store();
    let meta = openlens_meta::Meta::in_memory().unwrap();
    meta.create_project("p", None).unwrap();
    let secret = crate::secrets::seal(dir, "sk").unwrap();
    for (key, value) in [
        ("bucket", "lens"),
        ("endpoint", url.as_str()),
        ("prefix", "prod"),
        ("access_key", "ak"),
        ("secret", secret.as_str()),
    ] {
        meta.set_setting(&format!("s3:{key}"), value).unwrap();
    }
    let (writer, _) =
        openlens_storage::Writer::open(dir, openlens_storage::FlushPolicy::default()).unwrap();
    let state = AppState {
        meta: Arc::new(meta),
        writer: Arc::new(Mutex::new(writer)),
        query: openlens_query::QueryEngine::new(dir, openlens_query::Limits::default()),
        data_dir: dir.to_path_buf(),
        admin_token_hash: "x".into(),
        session_key: "k".into(),
        boards: Default::default(),
        flushing: Default::default(),
        metrics: Default::default(),
        disk_space: |_| Some((1 << 40, 1 << 41)),
        session_gen: Default::default(),
        caches: Default::default(),
    };
    (state, store)
}

/// Wait for the action under way: why it stopped, if it did not finish.
async fn over(state: &AppState) -> Option<String> {
    for _ in 0..2_000 {
        let now = asked(state);
        if now.running.is_none() {
            return now.error;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("still running: {:?}", asked(state).running);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_files_of_a_deleted_project_go_and_no_other() {
    let dir = tempfile::tempdir().unwrap();
    let (state, store) = server(dir.path());
    let own = "prod/events/project=p/date=2026-07-01/a.parquet";
    let gone = "prod/events/project=gone/date=2026-07-01/a.parquet";
    let backup = "prod/backups/2026-07-01.tar.gz";
    for key in [own, gone, backup] {
        store.lock().unwrap().insert(key.to_owned(), vec![0; 10]);
    }
    let found = holdings(&state).await.unwrap().leftovers;
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((found[0].project.as_str(), found[0].bytes), ("gone", 10));
    for other in ["p", "nothing", "../p"] {
        let refused = delete_leftovers(&state, other).await;
        assert!(matches!(refused, Err(Error::Invalid(_))), "{other}");
    }
    assert_eq!(delete_leftovers(&state, "gone").await.unwrap(), found[0]);
    assert_eq!(over(&state).await, None);
    let left: Vec<String> = store.lock().unwrap().keys().cloned().collect();
    assert_eq!(left, [backup, own]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_days_come_back_only_with_the_tier_off_and_room_for_them() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, store) = server(dir.path());
    let refused = async |state: &AppState, why: &str| match bring_back(state).await {
        Err(Error::Invalid(m)) => assert!(m.contains(why), "{m}"),
        other => panic!("{why}: {other:?}"),
    };
    refused(&state, "no day").await;
    let key = "prod/events/project=p/date=2026-07-01/a.parquet";
    store.lock().unwrap().insert(key.into(), vec![0; 1_000]);
    state.meta.set_setting(cold::OPT_IN, "on").unwrap();
    refused(&state, "cold tier off").await;
    state.meta.set_setting(cold::OPT_IN, "").unwrap();
    state.disk_space = |_| Some((1_500, 1 << 41));
    refused(&state, "twice").await;

    // An object that is no Parquet: the day stays on S3, and it is said.
    state.disk_space = |_| Some((1 << 40, 1 << 41));
    let days = bring_back(&state).await.unwrap();
    assert_eq!((days.days, days.bytes), (1, 1_000));
    assert!(over(&state).await.is_some());
    assert_eq!(holdings(&state).await.unwrap().cold_days, 1);
}

/// A crash is over too: the next action can start.
#[tokio::test(flavor = "multi_thread")]
async fn an_action_that_crashes_does_not_block_the_next_one() {
    let dir = tempfile::tempdir().unwrap();
    let (state, _store) = server(dir.path());
    let (go, wait) = std::sync::mpsc::channel::<()>();
    start(&state, "a slow one".into(), move |_| {
        wait.recv().unwrap();
        panic!("as a bug would");
    })
    .unwrap();
    let second = start(&state, "another".into(), |_| Ok(()));
    assert!(matches!(&second, Err(Error::Invalid(m)) if m.contains("a slow one")));
    go.send(()).unwrap();
    assert!(over(&state).await.unwrap().contains("crashed"));
    start(&state, "another".into(), |_| Ok(())).unwrap();
    assert_eq!(over(&state).await, None);
}
