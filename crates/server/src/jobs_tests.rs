//! Tests of the background jobs: they never wait for each other.

#![allow(clippy::unwrap_used)]
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[tokio::test]
async fn closed_days_are_rolled_up_a_few_per_pass() {
    let dir = tempfile::tempdir().unwrap();
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let project = meta.create_project("Rolled", None).unwrap();
    let (mut writer, _) =
        openlens_storage::Writer::open(dir.path(), openlens_storage::FlushPolicy::default())
            .unwrap();
    let now: chrono::DateTime<chrono::Utc> = "2026-03-20T12:00:00Z".parse().unwrap();
    let evs: Vec<_> = (0..10)
        .map(|d| {
            let t = now - chrono::Duration::days(d);
            openlens_event::Event {
                uuid: format!("0191f0c0-0000-7000-8000-{d:012}"),
                project: project.id.clone(),
                event: "$pageview".into(),
                distinct_id: "u1".into(),
                session_id: None,
                timestamp: t,
                received_at: t,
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
            }
        })
        .collect();
    writer.append(&evs).unwrap();
    writer.flush().unwrap();
    let state = crate::AppState {
        meta: Arc::new(meta),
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
    // Ten days of events: today and yesterday are not closed yet.
    // A test erasing elsewhere in this process can make a pass skip a
    // day (it is redone next pass): count over passes.
    let first = super::roll_up(&state, now).await;
    assert!(first <= super::ROLLUPS_PER_PASS);
    let mut total = first;
    for _ in 0..5 {
        total += super::roll_up(&state, now).await;
    }
    assert_eq!(total, 8);
    assert_eq!(super::roll_up(&state, now).await, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hung_digest_never_holds_up_the_flush() {
    let dir = tempfile::tempdir().unwrap();
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let policy = openlens_storage::FlushPolicy {
        max_events: 1,
        max_age: Duration::from_millis(100),
    };
    let (writer, _) = openlens_storage::Writer::open(dir.path(), policy).unwrap();
    let state = crate::AppState {
        meta: Arc::new(meta),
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
    // The digest starts at once and never finishes, like an SMTP
    // server that accepts the connection and never answers.
    tokio::spawn(super::run_jobs(
        state.clone(),
        |_| Box::pin(std::future::pending()),
        Duration::ZERO,
    ));
    tokio::time::sleep(Duration::from_millis(300)).await;
    let ev = openlens_event::Event {
        uuid: "0191f0c0-0000-7000-8000-000000000001".into(),
        project: "p1".into(),
        event: "$pageview".into(),
        distinct_id: "u1".into(),
        session_id: None,
        timestamp: chrono::Utc::now(),
        received_at: chrono::Utc::now(),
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
    state.writer.lock().unwrap().append(&[ev]).unwrap();
    // The flush job ticks every 2 s: within 5 s the event is in Parquet.
    let mut flushed = false;
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if state.writer.lock().unwrap().buffered() == 0 {
            flushed = true;
            break;
        }
    }
    assert!(flushed, "the flush waited for the digest");
}

#[test]
fn an_empty_variable_counts_as_not_set() {
    let v = |s: &str| Some(s.to_owned());
    assert_eq!(super::given(v(" ")), None);
    assert_eq!(super::given(v("10.0.0.0/8")), v("10.0.0.0/8"));
    let platform = "https://lens.example.com/";
    let url = super::first_url([v(""), v(platform)]).unwrap();
    assert!(platform.starts_with(&url) && !url.ends_with('/'));
    assert_eq!(
        super::first_url([v("https://a.example"), v(platform)]),
        v("https://a.example")
    );
    assert_eq!(super::first_url([v(""), None]), None);
}
