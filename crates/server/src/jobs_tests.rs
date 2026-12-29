//! Tests of the background jobs: they never wait for each other, and a
//! rollup pass does what it can.

#![allow(clippy::unwrap_used)]
use std::sync::{Arc, Mutex};
use std::time::Duration;

use openlens_storage::rollup;

use crate::rollup_pass::Retries;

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
    let mut retries = Retries::default();
    let first = super::roll_up(&state, now, &mut retries).await;
    assert!(first <= super::ROLLUPS_PER_PASS);
    let mut total = first;
    for _ in 0..5 {
        total += super::roll_up(&state, now, &mut retries).await;
    }
    assert_eq!(total, 8);
    assert_eq!(super::roll_up(&state, now, &mut retries).await, 0);
}

/// A server on `dir` whose project has one page view on each of the UTC
/// `days`. Its identities come from the store, as once a server has
/// started: a damaged file then fails its own day only.
pub(crate) async fn server_with(
    dir: &std::path::Path,
    days: &[chrono::NaiveDate],
) -> (crate::AppState, String) {
    let meta = Arc::new(openlens_meta::Meta::in_memory().unwrap());
    let project = meta.create_project("Rolled", None).unwrap().id;
    let policy = openlens_storage::FlushPolicy::default();
    let (mut writer, _) = openlens_storage::Writer::open(dir, policy).unwrap();
    let views: Vec<_> = days
        .iter()
        .map(|day| {
            let t = day.and_hms_opt(12, 0, 0).unwrap().and_utc();
            openlens_event::Event {
                uuid: format!("view-{day}"),
                project: project.clone(),
                event: "$pageview".into(),
                distinct_id: "u1".into(),
                session_id: Some(format!("s-{day}")),
                timestamp: t,
                received_at: t,
                url: None,
                path: Some("/search".into()),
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
    writer.append(&views).unwrap();
    writer.flush().unwrap();
    let query = openlens_query::QueryEngine::new(dir, openlens_query::Limits::default())
        .with_identity(crate::identity::source(meta.clone()));
    let state = crate::AppState {
        meta,
        writer: Arc::new(Mutex::new(writer)),
        query,
        data_dir: dir.to_path_buf(),
        admin_token_hash: "x".into(),
        session_key: "k".into(),
        boards: Default::default(),
        flushing: Default::default(),
        metrics: Default::default(),
        disk_space: crate::disk_space,
        session_gen: Default::default(),
        caches: Default::default(),
    };
    crate::identity::backfill(&state, &project).await.unwrap();
    (state, project)
}

/// A table that fails costs its day neither the other tables, nor a second
/// computation of them (#1196).
#[tokio::test]
async fn a_table_that_fails_leaves_the_others_and_is_the_only_one_done_again() {
    let dir = tempfile::tempdir().unwrap();
    let now: chrono::DateTime<chrono::Utc> = "2026-03-20T12:00:00Z".parse().unwrap();
    let day: chrono::NaiveDate = "2026-03-17".parse().unwrap();
    let (state, project) = server_with(dir.path(), &[day]).await;
    let lacking = || rollup::lacking(dir.path(), &project, day);
    let file = |name: &str| {
        let days = rollup::rollups_dir(dir.path(), &project).unwrap();
        days.join(format!("date={day}"))
            .join(format!("{name}.parquet"))
    };
    // The first table cannot be written: a directory has its name.
    let first = lacking()[0];
    std::fs::create_dir_all(file(first)).unwrap();
    let mut retries = Retries::default();
    let mut complete = 0;
    for _ in 0..3 {
        complete += super::roll_up(&state, now, &mut retries).await;
    }
    assert_eq!((complete, lacking()), (0, vec![first]));
    // A date on the others, which computing them again would change. Their
    // content stays: a table that gained columns is opened to see them.
    let long_ago = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1);
    let dated: Vec<_> = rollup::tables()
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| *name != first)
        .collect();
    for name in &dated {
        let table = std::fs::File::options().write(true).open(file(name));
        table.unwrap().set_modified(long_ago).unwrap();
    }
    std::fs::remove_dir(file(first)).unwrap();
    for _ in 0..3 {
        complete += super::roll_up(&state, now, &mut retries).await;
    }
    assert_eq!((complete, lacking()), (1, vec![]));
    for name in dated {
        let written = std::fs::metadata(file(name)).unwrap().modified().unwrap();
        assert_eq!(written, long_ago, "{name} was computed again");
    }
}

/// Days that always fail, as many as a pass takes and older than one that
/// can be done, do not hold it back (#1196).
#[tokio::test]
async fn days_that_always_fail_do_not_take_every_pass() {
    let dir = tempfile::tempdir().unwrap();
    let now: chrono::DateTime<chrono::Utc> = "2026-03-20T12:00:00Z".parse().unwrap();
    let newest = rollup::last_closed(now);
    let days: Vec<chrono::NaiveDate> = newest
        .iter_days()
        .rev()
        .take(1 + super::ROLLUPS_PER_PASS)
        .collect();
    let (state, project) = server_with(dir.path(), &days).await;
    let events = openlens_storage::project_dir(dir.path(), &project).unwrap();
    for day in days.iter().filter(|d| **d != newest) {
        let damaged = events.join(format!("date={day}")).join("damaged.parquet");
        std::fs::write(damaged, "not a Parquet file").unwrap();
    }
    let mut retries = Retries::default();
    let mut complete = 0;
    for _ in 0..3 {
        complete += super::roll_up(&state, now, &mut retries).await;
    }
    assert!(rollup::has(dir.path(), &project, newest).unwrap());
    assert_eq!(complete, 1, "the damaged days cannot be rolled up");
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
