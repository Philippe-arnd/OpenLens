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
    let first = crate::jobs::roll_up(&state, now, &mut retries).await;
    assert!(first <= crate::jobs::ROLLUPS_PER_PASS);
    let mut total = first;
    for _ in 0..5 {
        total += crate::jobs::roll_up(&state, now, &mut retries).await;
    }
    assert_eq!(total, 8);
    assert_eq!(crate::jobs::roll_up(&state, now, &mut retries).await, 0);
}

/// The page view of `u1` at noon on the UTC `day`, in a session of its own.
pub(crate) fn view(project: &str, day: chrono::NaiveDate) -> openlens_event::Event {
    let t = day.and_hms_opt(12, 0, 0).unwrap().and_utc();
    openlens_event::Event {
        uuid: format!("view-{day}"),
        project: project.to_owned(),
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
    let views: Vec<_> = days.iter().map(|day| view(&project, *day)).collect();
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
        complete += crate::jobs::roll_up(&state, now, &mut retries).await;
    }
    assert_eq!((complete, lacking()), (0, vec![first]));
    // A date on the others, which computing them again would change. Their
    // content stays: a table that gained columns is opened to see them. With
    // an older date, their events would have them made again (D-272).
    let long_ago = std::time::SystemTime::from(now);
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
        complete += crate::jobs::roll_up(&state, now, &mut retries).await;
    }
    assert_eq!((complete, lacking()), (1, vec![]));
    for name in dated {
        let written = std::fs::metadata(file(name)).unwrap().modified().unwrap();
        assert_eq!(written, long_ago, "{name} was computed again");
    }
}

/// Days that always fail, as many as a pass takes and newer than one that
/// can be done, do not hold it back (#1196).
#[tokio::test]
async fn days_that_always_fail_do_not_take_every_pass() {
    let dir = tempfile::tempdir().unwrap();
    let now: chrono::DateTime<chrono::Utc> = "2026-03-20T12:00:00Z".parse().unwrap();
    let days = last_closed_days(now, 1 + crate::jobs::ROLLUPS_PER_PASS);
    let (oldest, failing) = days.split_last().unwrap();
    let (state, project) = server_with(dir.path(), &days).await;
    let events = openlens_storage::project_dir(dir.path(), &project).unwrap();
    for day in failing {
        let damaged = events.join(format!("date={day}")).join("damaged.parquet");
        std::fs::write(damaged, "not a Parquet file").unwrap();
    }
    let mut retries = Retries::default();
    let mut complete = 0;
    for _ in 0..3 {
        complete += crate::jobs::roll_up(&state, now, &mut retries).await;
    }
    assert!(rollup::has(dir.path(), &project, *oldest).unwrap());
    assert_eq!(complete, 1, "the damaged days cannot be rolled up");
}

/// The last `n` closed days at `now`, newest first.
fn last_closed_days(now: chrono::DateTime<chrono::Utc>, n: usize) -> Vec<chrono::NaiveDate> {
    rollup::last_closed(now).iter_days().rev().take(n).collect()
}

/// Save a feature map whose only feature is `key`, on the page `path`.
fn push_map(state: &crate::AppState, project: &str, key: &str, path: &str) {
    let yaml = format!(
        "features:\n  - key: {key}\n    name: {key}\n    entry: {{ routes: ['{path}'] }}\n    \
         success: found\n"
    );
    state.meta.save_feature_map(project, &yaml).unwrap();
}

/// What the next pass has to do.
async fn to_do(
    state: &crate::AppState,
    project: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> Vec<(chrono::NaiveDate, &'static str)> {
    let tables = crate::rollup_pass::to_do(state, project, now).await;
    tables.unwrap()
}

/// The board with the feature map in force: its numbers, and how many of
/// its queries read the events of closed days.
async fn board(state: &crate::AppState, project: &str) -> (String, usize) {
    let map = crate::read_map(state, project).await.unwrap();
    let map = map.as_ref().map(|(m, v)| (m, *v));
    let reads = openlens_query::Reads::default();
    let q = state.query.noting(&reads);
    let b = openlens_engine::board(&q, project, &Default::default(), map)
        .await
        .unwrap();
    let features: Vec<_> = b
        .features
        .iter()
        .map(|f| (&f.key, f.uses, f.users, f.completed, f.user_days))
        .collect();
    let users = (b.users.wau, b.users.anonymous, &b.dau_series);
    let last = rollup::last_closed(chrono::Utc::now()).to_string();
    let closed = |r: &openlens_query::QueryReads| r.event_days.iter().any(|d| *d <= last);
    (
        format!("{features:?} {users:?} {} sessions", b.sessions.count),
        reads.take().iter().filter(|r| closed(r)).count(),
    )
}

/// A new feature map sends the board back to the events of every closed day.
/// Once a pass has made their tables again, it reads them as before, and its
/// numbers are those that the events gave (#1212, D-271).
#[tokio::test]
async fn a_board_reads_the_daily_tables_again_after_a_change_of_the_map() {
    let dir = tempfile::tempdir().unwrap();
    let now = chrono::Utc::now();
    let days = last_closed_days(now, 3);
    let (state, project) = server_with(dir.path(), &days).await;
    // Two users, and one success, on one of the days only.
    let identified = ["u1", "u2"].map(|who| openlens_event::Event {
        uuid: format!("identify-{who}"),
        event: "$identify".into(),
        distinct_id: who.into(),
        session_id: None,
        timestamp: now,
        ..view(&project, now.date_naive())
    });
    crate::identity::record(&state, &project, &identified, &[]).unwrap();
    let mut events = identified.to_vec();
    events.push(openlens_event::Event {
        uuid: "found".into(),
        event: "found".into(),
        distinct_id: "u2".into(),
        session_id: Some("s-u2".into()),
        ..view(&project, days[1])
    });
    {
        let mut writer = state.writer.lock().unwrap();
        writer.append(&events).unwrap();
        writer.flush().unwrap();
    }
    let mut retries = Retries::default();
    push_map(&state, &project, "search", "/search");
    crate::jobs::roll_up(&state, now, &mut retries).await;
    let (_, usual) = board(&state, &project).await;

    push_map(&state, &project, "find", "/search");
    let (from_events, more) = board(&state, &project).await;
    assert!(from_events.contains("find"), "{from_events}");
    assert!(more > usual, "{more} queries read closed days, not {usual}");
    // The days had every table: none of them got its last one.
    assert_eq!(crate::jobs::roll_up(&state, now, &mut retries).await, 0);
    assert_eq!(board(&state, &project).await, (from_events, usual));
}

/// A pass does what the days lack, then what another map made, the newest
/// days first and as much as it may. It does a table once, even one that has
/// no row to say which map made it (#1212, D-271).
#[tokio::test]
async fn a_pass_does_what_days_lack_then_what_another_map_made() {
    let dir = tempfile::tempdir().unwrap();
    let now: chrono::DateTime<chrono::Utc> = "2026-03-20T12:00:00Z".parse().unwrap();
    let days = last_closed_days(now, 16);
    let (state, project) = server_with(dir.path(), &days).await;
    // An older release rolled up every day but one: its files have no mark,
    // and these have no row either.
    let (oldest, rolled) = days.split_last().unwrap();
    for day in rolled {
        let before = rollup::erasures(dir.path(), &project);
        let written = rollup::write(dir.path(), &project, *day, before, &rollup::empty());
        assert!(written.unwrap());
    }
    // No event fits this map: days without a feature nor a success.
    push_map(&state, &project, "ghost", "/nowhere");
    let listed = to_do(&state, &project, now).await;
    let most = crate::jobs::ROLLUPS_PER_PASS * rollup::tables().len();
    assert!(listed.len() > most, "more than a pass does");
    let (lacking, outdated) = listed.split_at(rollup::tables().len());
    assert!(lacking.iter().all(|(day, _)| day == oldest));
    assert!(outdated.is_sorted_by(|a, b| a.0 >= b.0), "newest first");

    let mut retries = Retries::default();
    assert_eq!(crate::jobs::roll_up(&state, now, &mut retries).await, 1);
    assert_eq!(to_do(&state, &project, now).await, listed[most..]);
    assert_eq!(crate::jobs::roll_up(&state, now, &mut retries).await, 0);
    assert!(to_do(&state, &project, now).await.is_empty());
}

/// A map pushed while a pass runs: the tables it has not made yet are made
/// with the new map, and the next pass makes the others again.
#[tokio::test]
async fn a_map_pushed_during_a_pass_is_taken_into_account() {
    let dir = tempfile::tempdir().unwrap();
    let now: chrono::DateTime<chrono::Utc> = "2026-03-20T12:00:00Z".parse().unwrap();
    let (state, project) = server_with(dir.path(), &last_closed_days(now, 3)).await;
    crate::jobs::roll_up(&state, now, &mut Retries::default()).await;
    push_map(&state, &project, "search", "/search");
    let listed = to_do(&state, &project, now).await;
    // The pass makes a table each time the test lets go of the lock.
    let mut turn = state.boards.exclusive().await;
    let pass = tokio::spawn({
        let state = state.clone();
        async move { crate::jobs::roll_up(&state, now, &mut Retries::default()).await }
    });
    while to_do(&state, &project, now).await.len() == listed.len() {
        drop(turn);
        tokio::task::yield_now().await;
        turn = state.boards.exclusive().await;
    }
    push_map(&state, &project, "find", "/search");
    drop(turn);
    pass.await.unwrap();
    let again = to_do(&state, &project, now).await;
    assert!((1..listed.len()).contains(&again.len()), "{again:?}");
    assert_eq!(again, listed[..again.len()]);
    crate::jobs::roll_up(&state, now, &mut Retries::default()).await;
    assert!(to_do(&state, &project, now).await.is_empty());
}

/// A day whose events are gone, or on S3, keeps the tables it has whatever
/// their map: nothing could make them again (#1212, D-271).
#[tokio::test]
async fn a_day_without_its_events_keeps_its_tables() {
    let dir = tempfile::tempdir().unwrap();
    let now: chrono::DateTime<chrono::Utc> = "2026-03-20T12:00:00Z".parse().unwrap();
    let days = last_closed_days(now, 3);
    let (state, project) = server_with(dir.path(), &days).await;
    let mut retries = Retries::default();
    crate::jobs::roll_up(&state, now, &mut retries).await;
    let tables = || {
        let of = rollup::rollups_dir(dir.path(), &project).unwrap();
        let of_day = |day: &chrono::NaiveDate| {
            let day = of.join(format!("date={day}"));
            rollup::tables()
                .map(|(name, _)| std::fs::read(day.join(format!("{name}.parquet"))).unwrap())
        };
        days.iter().map(of_day).collect::<Vec<_>>()
    };
    let before = tables();
    // The first keeps its events and the second loses them. Those of the
    // third are on S3: it gets them back one file at a time.
    let events = openlens_storage::project_dir(dir.path(), &project).unwrap();
    std::fs::remove_dir_all(events.join(format!("date={}", days[1]))).unwrap();
    let cold = dir.path().join(format!("cold/project={project}"));
    std::fs::create_dir_all(&cold).unwrap();
    std::fs::write(cold.join(format!("date={}", days[2])), "").unwrap();

    push_map(&state, &project, "search", "/search");
    crate::jobs::roll_up(&state, now, &mut retries).await;
    let after = tables();
    assert!(after[0] != before[0], "made again with the map");
    assert!(after[1..] == before[1..], "nothing to make them from");
    assert!(to_do(&state, &project, now).await.is_empty());
}

/// Import `lines` into the project, as one chunk of the CLI.
async fn import(state: &crate::AppState, project: &str, lines: &str) {
    use tower::ServiceExt;
    let state = crate::AppState {
        admin_token_hash: openlens_meta::sha256_hex("adm_test").into(),
        ..state.clone()
    };
    let chunk = axum::http::Request::post(format!("/api/projects/{project}/import"))
        .header("authorization", "Bearer adm_test")
        .body(axum::body::Body::from(lines.to_owned()))
        .unwrap();
    let answer = crate::router(state).oneshot(chunk).await.unwrap();
    assert_eq!(answer.status(), axum::http::StatusCode::OK);
}

/// Make users of `who`, with no event of theirs in the files: the board
/// counts nobody else.
fn identify(state: &crate::AppState, project: &str, who: &[&str]) {
    let events: Vec<_> = who
        .iter()
        .map(|who| openlens_event::Event {
            event: "$identify".into(),
            distinct_id: (*who).into(),
            ..view(project, chrono::Utc::now().date_naive())
        })
        .collect();
    crate::identity::record(state, project, &events, &[]).unwrap();
}

/// The line of an import where `who` succeeds on the search page on the UTC
/// `day`.
fn found(who: &str, day: chrono::NaiveDate) -> String {
    serde_json::json!({
        "event": "found",
        "distinct_id": who,
        "session_id": format!("s-{who}"),
        "timestamp": format!("{day}T12:00:00Z"),
        "properties": { "$pathname": "/search" },
    })
    .to_string()
}

/// The numbers kept for an hour are counted again after an import: the days
/// it fills can be any of those they cover (#1215, D-272).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_import_empties_the_numbers_kept_longer_than_a_board() {
    let dir = tempfile::tempdir().unwrap();
    let day = last_closed_days(chrono::Utc::now(), 1)[0];
    let (state, project) = server_with(dir.path(), &[day]).await;
    let users = async |n: i64| {
        let hour = |_| Duration::from_secs(3_600);
        let count = async { Ok::<_, ()>(n) };
        let kept = state.query.kept();
        let r = kept.get(&project, "users", String::new(), hour, count);
        r.await.unwrap().value
    };
    assert_eq!((users(1).await, users(2).await), (1, 1));
    import(&state, &project, &found("u2", day)).await;
    assert_eq!(users(3).await, 3);
}

/// The days of an import are read from their events at once, although they
/// were rolled up. They are rolled up again when the import is over, and not
/// between two of its chunks (#1215, D-272).
#[tokio::test]
async fn an_import_into_rolled_up_days_counts_before_and_after_the_next_pass() {
    let dir = tempfile::tempdir().unwrap();
    let now = chrono::Utc::now();
    let days = last_closed_days(now, 3);
    let (state, project) = server_with(dir.path(), &days).await;
    identify(&state, &project, &["u1", "u2"]);
    push_map(&state, &project, "search", "/search");
    let mut retries = Retries::default();
    assert_eq!(crate::jobs::roll_up(&state, now, &mut retries).await, 3);
    let (before, usual) = board(&state, &project).await;
    // What the boards keep of a past window goes with the tables.
    let past = state.boards.closed();
    let (key, window) = ((project.clone(), "past".to_owned(), 1), (days[2], days[0]));
    past.put(key.clone(), window, past.mark(), Default::default());
    assert!(past.get(&key, window).is_some());

    import(&state, &project, &found("u2", days[1])).await;
    assert!(past.get(&key, window).is_none());
    let (at_once, more) = board(&state, &project).await;
    assert_ne!(at_once, before);
    assert!(more > usual, "{more} queries read closed days, not {usual}");

    // The next chunk may bring more to the same day: it waits.
    assert_eq!(crate::jobs::roll_up(&state, now, &mut retries).await, 0);
    import(&state, &project, &found("u1", days[1])).await;
    let (whole, _) = board(&state, &project).await;
    assert_ne!(whole, at_once);
    let later = chrono::Utc::now() + chrono::Duration::minutes(2);
    let restarted = crate::AppState {
        caches: Default::default(),
        ..state.clone()
    };
    for state in [&state, &restarted] {
        let day = to_do(state, &project, later).await;
        assert_eq!(day.len(), rollup::tables().len(), "one day, once");
        assert!(day.iter().all(|(day, _)| *day == days[1]));
    }
    assert_eq!(crate::jobs::roll_up(&state, later, &mut retries).await, 1);
    assert_eq!(board(&state, &project).await, (whole, usual));
}

/// The events of an SDK that was offline do not take a day out of use. Its
/// tables are made again with them, once a day at most however often they
/// come, and a restart forgets none (#1215, D-272).
#[tokio::test]
async fn late_events_have_their_day_rolled_up_again_once_a_day_at_most() {
    let dir = tempfile::tempdir().unwrap();
    let now = chrono::Utc::now();
    let days = last_closed_days(now, 2);
    let (state, project) = server_with(dir.path(), &days).await;
    identify(&state, &project, &["u1"]);
    push_map(&state, &project, "search", "/search");
    crate::jobs::roll_up(&state, now, &mut Retries::default()).await;
    let (rolled, usual) = board(&state, &project).await;

    for session in ["late-1", "late-2"] {
        let event = openlens_event::Event {
            uuid: session.into(),
            session_id: Some(session.into()),
            ..view(&project, days[0])
        };
        state.writer.lock().unwrap().append(&[event]).unwrap();
        crate::flush_now(&state).unwrap();
        assert_eq!(board(&state, &project).await, (rolled.clone(), usual));
    }
    let hours = |n| now + chrono::Duration::hours(n);
    assert!(to_do(&state, &project, hours(23)).await.is_empty());
    // A backup that is put back dates the tables after these events: they say
    // when they were made (D-345).
    let of_day = rollup::rollups_dir(dir.path(), &project).unwrap();
    for table in std::fs::read_dir(of_day.join(format!("date={}", days[0]))).unwrap() {
        let table = std::fs::File::options()
            .write(true)
            .open(table.unwrap().path());
        table.unwrap().set_modified(hours(2).into()).unwrap();
    }
    let restarted = crate::AppState {
        boards: Default::default(),
        caches: Default::default(),
        ..state.clone()
    };
    let again = to_do(&restarted, &project, hours(25)).await;
    let tables = rollup::tables().map(|(name, _)| (days[0], name));
    assert_eq!(again, tables);
    crate::jobs::roll_up(&restarted, hours(25), &mut Retries::default()).await;
    assert!(to_do(&restarted, &project, hours(25)).await.is_empty());
    let (with_them, reads) = board(&restarted, &project).await;
    assert_ne!(with_them, rolled);
    assert_eq!(reads, usual);
}

/// A table that was being computed when an import brought events to its day
/// is without them: it is not written (#1215, D-272).
#[tokio::test]
async fn a_table_is_dropped_when_an_import_comes_while_it_is_computed() {
    let dir = tempfile::tempdir().unwrap();
    let day = last_closed_days(chrono::Utc::now(), 1)[0];
    let (state, project) = server_with(dir.path(), &[day]).await;
    // An erasure under way: the table waits for its end to be written.
    let (started, erasing) = std::sync::mpsc::channel();
    let (finish, finished) = std::sync::mpsc::channel::<()>();
    let erasure = std::thread::spawn(move || {
        let _guard = crate::privacy::MAINTENANCE.lock().unwrap();
        started.send(()).unwrap();
        finished.recv().unwrap();
    });
    erasing.recv().unwrap();
    // The lock is fair: we get it back once the table is computed.
    let turn = state.boards.exclusive().await;
    let table = tokio::spawn({
        let (state, project) = (state.clone(), project.clone());
        async move { crate::rollup_pass::table(&state, &project, day, "person_day").await }
    });
    tokio::task::yield_now().await;
    drop(turn);
    drop(state.boards.exclusive().await);

    import(&state, &project, &found("u2", day)).await;
    finish.send(()).unwrap();
    erasure.join().unwrap();
    assert_eq!(table.await.unwrap(), crate::rollup_write::Outcome::Refused);
    assert!(rollup::lacking(dir.path(), &project, day).contains(&"person_day"));
}

/// Nothing could make the tables of a day again once its events are on S3 or
/// past their retention: an import leaves them (#1215, D-272).
#[tokio::test]
async fn an_import_leaves_the_tables_that_no_pass_could_make_again() {
    let dir = tempfile::tempdir().unwrap();
    let today = chrono::Utc::now().date_naive();
    let ago = |days| today - chrono::Duration::days(days);
    let (on_s3, expired) = (ago(130), ago(openlens_storage::EVENT_RETENTION_DAYS + 1));
    let (state, project) = server_with(dir.path(), &[on_s3, expired]).await;
    let cold = dir.path().join(format!("cold/project={project}"));
    std::fs::create_dir_all(&cold).unwrap();
    std::fs::write(cold.join(format!("date={on_s3}")), "").unwrap();
    for day in [on_s3, expired] {
        let before = rollup::erasures(dir.path(), &project);
        let written = rollup::write(dir.path(), &project, day, before, &rollup::empty());
        assert!(written.unwrap());
        import(&state, &project, &found("u2", day)).await;
        assert!(rollup::has(dir.path(), &project, day).unwrap(), "{day}");
    }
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
    tokio::spawn(crate::jobs::run_jobs(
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
    let url = crate::public_url::first_url([v(""), v(platform)]).unwrap();
    assert!(platform.starts_with(&url) && !url.ends_with('/'));
    assert_eq!(
        crate::public_url::first_url([v("https://a.example"), v(platform)]),
        v("https://a.example")
    );
    assert_eq!(crate::public_url::first_url([v(""), None]), None);
}

/// A project whose folder cannot be written stops what changes its own files,
/// and nothing of another one (D-293).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_project_that_cannot_be_written_stops_no_other_one() {
    let dir = tempfile::tempdir().unwrap();
    let day = last_closed_days(chrono::Utc::now(), 1)[0];
    let (state, project) = server_with(dir.path(), &[day]).await;
    // A file where the project's directory should be.
    std::fs::write(dir.path().join("events/project=blocked"), "").unwrap();
    let changes = move || {
        let import = |project: &str| {
            let event = openlens_event::Event {
                uuid: format!("late-{project}"),
                ..view(project, day)
            };
            crate::imports::store(&state, project, &[event]).unwrap()
        };
        assert!(import("blocked").is_err(), "its events wait in the log");
        import(&project).unwrap();
        let forgotten = crate::privacy::forget_blocking(
            &state,
            &project,
            "u1",
            vec![],
            openlens_meta::FOR_EVER,
        );
        assert_eq!(forgotten.unwrap().1, 2);
        assert!(crate::flush_now(&state).is_err());
    };
    tokio::task::spawn_blocking(changes).await.unwrap();
}

/// `work` on the server, off the async threads.
async fn blocking(
    state: &crate::AppState,
    project: &str,
    work: impl FnOnce(&crate::AppState, &str) + Send + 'static,
) {
    let (state, project) = (state.clone(), project.to_owned());
    tokio::task::spawn_blocking(move || work(&state, &project))
        .await
        .unwrap();
}

/// D-323: a project counts people by the day while its events of the last 16
/// weeks hold somebody signed in and anonymous, robots left out, and each
/// person once after that.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_note_of_anonymous_users_goes_with_the_last_of_their_events() {
    let id = |n: u8| format!("cku_{n:020x}");
    let dir = tempfile::tempdir().unwrap();
    let today = chrono::Utc::now().date_naive();
    let (state, project) = server_with(dir.path(), &[today]).await;
    let of = |n: u8, ago: i64, environment: &str| openlens_event::Event {
        uuid: format!("anonymous-{n}"),
        distinct_id: id(n),
        environment: environment.into(),
        ..view(&project, today - chrono::Duration::days(ago))
    };
    let since = || state.meta.anonymous_users_since(&project).unwrap();
    let on = async || state.query.daily(&project).await.unwrap().on();

    // One person of this week, a robot, and somebody from before the 16 weeks.
    let events = [
        of(1, 3, "production"),
        of(2, 0, "bot"),
        of(3, 120, "production"),
    ];
    blocking(&state, &project, move |state, project| {
        let stored = crate::imports::store(state, project, &events);
        stored.unwrap().unwrap();
    })
    .await;
    crate::cookieless::hourly(&state, &project).await;
    assert!(since().is_some() && on().await, "one is left");

    // Erased by the id: a trial ends this way.
    let forget = async |n: u8| {
        let who = id(n);
        blocking(&state, &project, move |state, project| {
            let leave = openlens_meta::FOR_EVER;
            crate::privacy::forget_blocking(state, project, &who, vec![], leave).unwrap();
        })
        .await;
    };
    forget(1).await;
    crate::cookieless::hourly(&state, &project).await;
    assert_eq!(since(), None, "a robot, and nobody of the 16 weeks");
    assert!(!on().await, "the totals are back");

    // Somebody new brings it back, and is found while they wait for the
    // next write.
    let event = of(4, 0, "production");
    blocking(&state, &project, move |state, _| {
        crate::capture::store(state, &[event]).unwrap();
    })
    .await;
    assert!(since().is_some() && on().await);
    crate::cookieless::hourly(&state, &project).await;
    assert!(since().is_some(), "what waits is written first");

    // A day on S3 only could hold somebody.
    forget(4).await;
    let day = today - chrono::Duration::days(100);
    let cold = openlens_storage::cold_marker(dir.path(), &project, day);
    std::fs::create_dir_all(cold.parent().unwrap()).unwrap();
    std::fs::write(&cold, "").unwrap();
    crate::cookieless::hourly(&state, &project).await;
    assert!(since().is_some(), "it cannot be told");
    std::fs::remove_file(&cold).unwrap();
    crate::cookieless::hourly(&state, &project).await;
    assert_eq!(since(), None);
}
