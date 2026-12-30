//! Tests of the kept boards: when one is computed again, and for whom.

#![allow(clippy::unwrap_used)]
use std::sync::{Arc, Mutex};

use openlens_engine::UnreadReason;

use super::{BoardCache, End};

/// A state over `dir` with the projects of `meta`.
fn state_in(dir: &std::path::Path, meta: openlens_meta::Meta) -> crate::AppState {
    let (writer, _) =
        openlens_storage::Writer::open(dir, openlens_storage::FlushPolicy::default()).unwrap();
    crate::AppState {
        meta: Arc::new(meta),
        writer: Arc::new(Mutex::new(writer)),
        query: openlens_query::QueryEngine::new(dir, openlens_query::Limits::default()),
        data_dir: dir.to_path_buf(),
        admin_token_hash: "x".into(),
        session_key: "k".into(),
        boards: Default::default(),
        flushing: Default::default(),
        metrics: Default::default(),
        disk_space: crate::disk_space,
        session_gen: Default::default(),
        caches: Default::default(),
    }
}

/// The same server, whose queries all fail: the data root is a file.
fn without_queries(state: &crate::AppState) -> crate::AppState {
    let file = state.data_dir.join("not-a-dir");
    std::fs::write(&file, "x").unwrap();
    crate::AppState {
        query: openlens_query::QueryEngine::new(&file, openlens_query::Limits::default()),
        ..state.clone()
    }
}

/// Make the boards kept now look as if they took `d` to compute,
/// however slow the machine that runs the test.
fn set_took(state: &crate::AppState, d: std::time::Duration) {
    for e in state.boards.inner.entries.lock().unwrap().values_mut() {
        (e.took, e.cost) = (d, d);
    }
}

/// A page of `project` seen on `release`, `days` ago.
fn page_view(project: &str, release: &str, days: i64) -> openlens_event::Event {
    let ts = chrono::Utc::now() - chrono::Duration::days(days);
    openlens_event::Event {
        uuid: format!("e-{release}-{days}"),
        project: project.into(),
        event: "$pageview".into(),
        distinct_id: "u1".into(),
        session_id: Some(format!("s-{release}-{days}")),
        timestamp: ts,
        received_at: ts,
        url: None,
        path: Some("/".into()),
        feature: None,
        role: None,
        account: None,
        plan: None,
        environment: "production".into(),
        release: Some(release.into()),
        flags: None,
        properties: "{}".into(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_default_board_is_computed_ahead_once_never_beside_a_rollup_pass() {
    let dir = tempfile::tempdir().unwrap();
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let p = meta.create_project("Ahead", None).unwrap();
    // A zone stored before D-137 (#858) is not read any more.
    assert!(meta.set_project_timezone(&p.id, "Europe/Paris").unwrap());
    let state = state_in(dir.path(), meta);
    // A rollup pass runs: the board waits for the next call.
    {
        let _pass = state.boards.exclusive().await;
        super::prewarm(&state).await;
        assert_eq!(state.boards.computed(), 0);
    }
    super::prewarm(&state).await;
    assert_eq!(state.boards.computed(), 1);
    // The board page's own request is served from the cache.
    // Computed in UTC, whatever zone the project had (D-137).
    let zoned = |tz: &str| {
        crate::board_query::BoardQuery::default()
            .filters(tz)
            .unwrap()
    };
    assert!(super::warm(&state, &p.id, &zoned("UTC"), None));
    assert!(!super::warm(&state, &p.id, &zoned("Europe/Paris"), None));
    // New data, but nobody asked for the board since: not again.
    state.boards.bump(&p.id);
    super::prewarm(&state).await;
    assert_eq!(state.boards.computed(), 1);
    // Asked for lately (as `cached` marks it): computed ahead of the
    // new data, in the zone of the reader who asked.
    let f = zoned("Pacific/Kiritimati");
    state.boards.look_at(&p.id, &f.tz);
    super::prewarm(&state).await;
    assert_eq!(state.boards.computed(), 2);
    assert!(super::warm(&state, &p.id, &f, None));
    // Its compute time is kept, for the next cold page (D-073).
    let r = super::ready(&state, &p.id, &f, None);
    assert!(r.hit && r.estimate.is_some(), "{r:?}");
}

/// D-072: a default board that failed is not computed ahead again at
/// the next call; a page still computes it at once, and its success
/// ends the wait.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_default_board_that_failed_rests_until_a_page_computes_it() {
    let dir = tempfile::tempdir().unwrap();
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let p = meta.create_project("Heavy", None).unwrap();
    let state = state_in(dir.path(), meta);
    // Somebody watches its boards: due at every call.
    state.boards.look_at(&p.id, "UTC");
    let broken = without_queries(&state);
    let failures = || {
        let attempts = state.boards.inner.attempts.lock().unwrap();
        attempts
            .values()
            .filter(|a| matches!(a.end, End::Failed(_)))
            .count()
    };
    super::prewarm(&broken).await;
    assert_eq!((state.boards.computed(), failures()), (0, 1));

    // The queries would work again, but it is too early to try.
    super::prewarm(&state).await;
    assert_eq!(state.boards.computed(), 0, "tried again at once");

    // A page asks for it: computed now.
    let f = crate::board_query::BoardQuery::default()
        .filters("UTC")
        .unwrap();
    super::board(&state, &p.id, &f, None).await.unwrap();
    assert_eq!((state.boards.computed(), failures()), (1, 0));

    // After a success, new data is computed ahead as before.
    set_took(&state, std::time::Duration::ZERO);
    state.boards.bump(&p.id);
    super::prewarm(&state).await;
    assert_eq!(state.boards.computed(), 2);
}

/// D-072: a default board is computed ahead once after startup. When an
/// erasure empties it and nobody looks, it waits for a reader. D-073: how
/// long it took outlives it, and a failure that follows.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_is_known_of_a_board_outlives_it() {
    let dir = tempfile::tempdir().unwrap();
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let p = meta.create_project("Known", None).unwrap();
    let state = state_in(dir.path(), meta);
    super::prewarm(&state).await;
    state.boards.forget(&p.id);
    super::prewarm(&state).await;
    assert_eq!(state.boards.computed(), 1, "nobody asked for it");

    let f = crate::board_query::BoardQuery::default()
        .filters("UTC")
        .unwrap();
    let broken = without_queries(&state);
    super::board(&broken, &p.id, &f, None).await.unwrap_err();
    let r = super::ready(&state, &p.id, &f, None);
    assert!(!r.hit && r.estimate.is_some(), "{r:?}");
}

/// D-313: a board kept from before a failed attempt says why it is not
/// newer, on the page and in the API, until an attempt gives a board. The
/// portfolio says it too, also when no board is kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_board_says_why_it_could_not_be_computed_again() {
    let dir = tempfile::tempdir().unwrap();
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let p = meta.create_project("Stuck", None).unwrap();
    let state = state_in(dir.path(), meta);
    let f = crate::board_query::BoardQuery::default()
        .filters("UTC")
        .unwrap();
    let page = async || super::board(&state, &p.id, &f, None).await.unwrap();
    let whole = async || super::full(&state, &p.id, &f, None).await.unwrap();
    let row = async || super::kept_default(&state, &p, None).await;
    assert!(page().await.refresh_failed.is_none());
    assert!(row().await.failed.is_none());

    // New data came, and the board fails on the memory it needs.
    set_took(&state, std::time::Duration::from_secs(20));
    state.boards.bump(&p.id);
    let failing = crate::AppState {
        query: state.query.failing_for_tests(&["END) AS dau, "]),
        ..state.clone()
    };
    let (generation, key) = (
        state.boards.generation(&p.id),
        super::key_of(&p.id, &f, None),
    );
    let failed = super::compute(&failing, &p.id, &f, None, generation, key).await;
    assert!(failed.is_err());
    let why = Some(UnreadReason::Memory);
    assert_eq!(page().await.refresh_failed, why);
    assert_eq!(whole().await.refresh_failed, why);
    let kept = row().await;
    assert_eq!((kept.board.is_some(), kept.failed), (true, why));

    state.boards.forget(&p.id);
    let none = row().await;
    assert_eq!((none.board.is_none(), none.failed), (true, why));
    assert!(page().await.refresh_failed.is_none(), "computed since");
    assert!(row().await.failed.is_none());
}

/// D-072: the longer the failed attempt ran, the longer the wait; one
/// that failed at once waits too, and the memory of failures is bounded.
#[test]
fn a_failed_board_rests_in_proportion_to_its_attempt() {
    use std::time::{Duration, Instant};
    let at = Instant::now();
    let failed = |ran| super::Attempt {
        at,
        ran,
        end: End::Failed(UnreadReason::Memory),
        took: None,
        own: None,
    };
    let slow = Duration::from_secs(100);
    assert!(failed(slow).rests(at + slow * 3));
    assert!(!failed(slow).rests(at + slow * 5));
    assert!(failed(Duration::ZERO).rests(at + Duration::from_secs(20)));
    assert!(!failed(Duration::ZERO).rests(at + slow));

    let c = BoardCache::default();
    let key = |i: usize| (format!("p{i}"), String::new(), 0);
    let many = super::CAPACITY * 5;
    for i in 0..many {
        c.attempted(key(i), (slow, slow), End::Failed(UnreadReason::Memory));
    }
    assert!(c.inner.attempts.lock().unwrap().len() < many);
    assert!(c.rests(&key(many - 1)), "the newest is kept");
}

/// D-264: a light board follows every batch of new data. A heavy one
/// rests in proportion, and is served until it can be computed again.
#[test]
fn a_board_rests_in_proportion_to_its_compute_time() {
    use std::time::Duration;
    let light = Duration::from_millis(100);
    assert!(super::rest_of(light).is_zero());
    assert_eq!(super::served_for(light, true), super::STALE);
    // One that a reader would wait for is served until the next one is there,
    // though it does not rest (D-483): data lands, then a page is opened.
    let noticed = Duration::from_secs(1);
    assert!(super::rest_of(noticed).is_zero());
    assert!(super::served_for(noticed, true) > super::STALE * 2 + noticed);
    // But not one that lacks a block.
    assert_eq!(super::served_for(noticed, false), super::STALE);
    let mut last = Duration::ZERO;
    for took in [3, 15, 30].map(Duration::from_secs) {
        let rest = super::rest_of(took);
        assert!(rest >= took * 4 && rest > last, "{took:?}: {rest:?}");
        assert!(super::served_for(took, true) > rest + took, "{took:?}");
        last = rest;
    }
    let endless = Duration::from_secs(86_400);
    assert!(super::served_for(endless, true) <= super::MAX_AGE);
}

/// D-316: one computation that the work beside it slowed down does not have
/// the board rest for longer. A board that became heavy does, from its
/// second one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_board_rests_for_the_shorter_of_its_last_two_computations() {
    use std::time::Duration;
    let secs = Duration::from_secs;
    assert_eq!(super::cost_of(None, secs(33)), secs(33), "the first one");
    assert_eq!(super::cost_of(Some(secs(6)), secs(33)), secs(6));
    assert_eq!(super::cost_of(Some(secs(33)), secs(33)), secs(33));
    assert_eq!(super::cost_of(Some(secs(33)), secs(6)), secs(6));

    let dir = tempfile::tempdir().unwrap();
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let p = meta.create_project("Slowed", None).unwrap();
    let state = state_in(dir.path(), meta);
    let f = crate::board_query::BoardQuery::default()
        .filters("UTC")
        .unwrap();
    let key = super::key_of(&p.id, &f, None);
    // The time before this one, as short as can be.
    let end = End::Whole;
    let none = (Duration::ZERO, Duration::ZERO);
    state.boards.attempted(key.clone(), none, end);
    super::board(&state, &p.id, &f, None).await.unwrap();
    let e = state.boards.get(&key).unwrap();
    assert!(e.took > Duration::ZERO, "what it really took is still said");
    assert_eq!(e.cost, Duration::ZERO);
    assert_eq!(state.boards.took(&key), Some(e.took));
}

/// D-360: a board that counts numbers for the next ones too does not rest
/// for them: they already rest, for a hundred times what they cost.
#[test]
fn a_board_does_not_rest_for_the_numbers_it_counts_for_the_next_ones() {
    use std::time::Duration;
    let secs = Duration::from_secs;
    assert_eq!(super::own_part(secs(18), secs(10), secs(8)), secs(10));
    assert_eq!(super::own_part(secs(12), secs(12), secs(0)), secs(12));
    // Two queries at a time ran for longer than the board did.
    assert_eq!(super::own_part(secs(20), secs(10), secs(30)), secs(5));
    // No query ran: its time is its own.
    assert_eq!(super::own_part(secs(2), secs(0), secs(0)), secs(2));
}

/// D-264: neither the server nor a page has a heavy board computed
/// again as soon as new data lands; the kept one is served.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_heavy_board_is_served_while_it_rests() {
    use std::time::Duration;
    let dir = tempfile::tempdir().unwrap();
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let p = meta.create_project("Large", None).unwrap();
    let state = state_in(dir.path(), meta);
    let f = crate::board_query::BoardQuery::default()
        .filters("UTC")
        .unwrap();
    super::board(&state, &p.id, &f, None).await.unwrap();
    set_took(&state, Duration::from_secs(20));
    state.boards.bump(&p.id);
    super::prewarm(&state).await;
    super::board(&state, &p.id, &f, None).await.unwrap();
    assert_eq!(state.boards.computed(), 1, "it rests");
    // The page asked for the next one, which waits for its turn.
    let waiting = state.boards.inner.busy.lock().unwrap().clone();
    let key = super::key_of(&p.id, &f, None);
    assert!(waiting.contains(&super::Work::Refresh(key)));

    // The same board, had it been light.
    set_took(&state, Duration::ZERO);
    super::prewarm(&state).await;
    assert_eq!(state.boards.computed(), 2);
}

/// D-264: nobody looks at a board that a job asks for: it is not computed
/// ahead of new data for that. D-311: the hourly pass over the goals asks
/// for none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_board_that_a_job_asks_for_is_not_watched() {
    let dir = tempfile::tempdir().unwrap();
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let p = meta.create_project("Quiet", None).unwrap();
    let state = state_in(dir.path(), meta);
    let jobs = crate::AppState {
        boards: state.boards.for_jobs(),
        ..state.clone()
    };
    let watched = || {
        let projects = state.boards.inner.projects.lock().unwrap();
        projects.get(&p.id).is_some_and(|p| p.viewed.is_some())
    };
    crate::goals::hourly(&jobs, &p).await;
    assert_eq!(state.boards.computed(), 0, "it reads its few numbers");
    openlens_engine::commands::goals::evaluate(&jobs, &p, "UTC")
        .await
        .unwrap();
    assert!(state.boards.computed() > 0, "it asked for a board");
    assert!(!watched(), "a job is not a reader");
    openlens_engine::commands::goals::evaluate(&state, &p, "UTC")
        .await
        .unwrap();
    assert!(watched(), "the same read, for a page");
}

/// D-264: after an erasure, nothing computed before it is served, nor
/// kept when its computation ends later. Other projects keep theirs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_erasure_empties_the_kept_boards_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let a = meta.create_project("Erased", None).unwrap();
    let b = meta.create_project("Other", None).unwrap();
    let state = state_in(dir.path(), meta);
    let f = crate::board_query::BoardQuery::default()
        .filters("UTC")
        .unwrap();
    let warm = |project: &str| super::warm(&state, project, &f, None);
    for p in [&a, &b] {
        super::board(&state, &p.id, &f, None).await.unwrap();
    }
    let before = state.boards.generation(&a.id);
    state.boards.forget(&a.id);
    assert!(!warm(&a.id) && warm(&b.id));

    // A computation that had started before the erasure ends now.
    let key = super::key_of(&a.id, &f, None);
    super::compute(&state, &a.id, &f, None, before, key)
        .await
        .unwrap();
    assert!(!warm(&a.id), "it may have read what was erased");
    super::board(&state, &a.id, &f, None).await.unwrap();
    assert!(warm(&a.id));
}

/// D-267: a board is computed once for everyone, so its queries are not
/// held to the time of a page's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_board_has_more_time_than_a_page() {
    let dir = tempfile::tempdir().unwrap();
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let p = meta.create_project("Large", None).unwrap();
    let state = state_in(dir.path(), meta);
    // Files to read, on several days: a query without any can be over before
    // its time is looked at once (#1515).
    {
        let views: Vec<_> = (1..=20).map(|day| page_view(&p.id, "v1", day)).collect();
        let mut writer = state.writer.lock().unwrap();
        writer.append(&views).unwrap();
        writer.flush().unwrap();
    }
    let hurried = crate::AppState {
        query: openlens_query::QueryEngine::new(
            dir.path(),
            openlens_query::Limits {
                timeout: std::time::Duration::from_nanos(1),
                ..Default::default()
            },
        ),
        ..state
    };
    let f = crate::board_query::BoardQuery::default()
        .filters("UTC")
        .unwrap();
    let page = openlens_engine::retention_cohorts(&hurried.query, &p.id, &f, None);
    assert!(page.await.is_err(), "no time to answer a page");
    super::board(&hurried, &p.id, &f, None).await.unwrap();
    assert_eq!(hurried.boards.computed(), 1);
}

/// D-266: a number that took long to count is given again with the boards
/// that follow, until an erasure: it is then counted again at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_long_number_outlives_its_board_but_not_an_erasure() {
    use openlens_engine::{EngineError, Long, Money, Revenue};
    let dir = tempfile::tempdir().unwrap();
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let p = meta.create_project("Paid", None).unwrap();
    let state = state_in(dir.path(), meta);
    let state = crate::AppState {
        query: state.query.clone().keeping_long(),
        ..state
    };
    let f = crate::board_query::BoardQuery::default()
        .filters("UTC")
        .unwrap();
    // An earlier board of a large app counted its payments.
    let earlier = Long::of(&state.query, &p.id, &f, None).await;
    let paid = async {
        openlens_query::ran_for(std::time::Duration::from_millis(300));
        let total = Money {
            currency: "EUR".into(),
            total: 120.0,
            orders: 3,
            payers: 2,
            per_active_user: 4.0,
        };
        Ok::<_, EngineError>(Some(Revenue {
            totals: vec![total],
            ..Revenue::default()
        }))
    };
    earlier.read("revenue", paid).await.unwrap();

    let orders = async || {
        let (_, revenue) = super::with_revenue(&state, &p.id, &f, None).await.unwrap();
        revenue.unwrap().map(|r| r.totals[0].orders)
    };
    assert_eq!(orders().await, Some(3));
    crate::privacy::erased(&state, &p.id);
    assert_eq!(orders().await, None, "nothing was paid");
}

/// D-264: a board tells the time from which events are missing, which is
/// when its computation started: a large app's runs for half a minute.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_board_behind_its_data_counts_the_time_it_took_to_compute() {
    use std::time::Duration;
    let dir = tempfile::tempdir().unwrap();
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let p = meta.create_project("Behind", None).unwrap();
    let state = state_in(dir.path(), meta);
    let f = crate::board_query::BoardQuery::default()
        .filters("UTC")
        .unwrap();
    super::board(&state, &p.id, &f, None).await.unwrap();
    let e = state.boards.get(&super::key_of(&p.id, &f, None)).unwrap();
    let took = |took: Duration| super::Entry { took, ..e.clone() };
    let ended = chrono::Utc::now();
    assert!(
        took(Duration::ZERO)
            .behind_since(e.generation + 1)
            .is_none()
    );
    let slow = took(super::LIVE);
    let since = slow.behind_since(e.generation + 1).unwrap();
    assert!(since <= ended - chrono::Duration::from_std(super::LIVE).unwrap());
    assert!(slow.behind_since(e.generation).is_none(), "nothing newer");
}

/// D-266: a board says when its long numbers were counted once that is over
/// a minute ago. Before, nobody needs to know.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_board_dates_its_long_numbers_after_a_minute() {
    let dir = tempfile::tempdir().unwrap();
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let p = meta.create_project("Dated", None).unwrap();
    let state = state_in(dir.path(), meta);
    let f = crate::board_query::BoardQuery::default()
        .filters("UTC")
        .unwrap();
    super::board(&state, &p.id, &f, None).await.unwrap();
    let e = state.boards.get(&super::key_of(&p.id, &f, None)).unwrap();
    let said = async |secs: i64| {
        let at = chrono::Utc::now() - chrono::Duration::seconds(secs);
        let board = openlens_engine::Board {
            long_computed_at: Some(at),
            ..(*e.board).clone()
        };
        let e = super::Entry {
            board: Arc::new(board),
            ..e.clone()
        };
        let b = super::served(&state, &p.id, &f, None, &e).await;
        b.long_computed_at == Some(at)
    };
    assert!(!said(20).await);
    assert!(said(120).await);
}

/// D-266: the first events of a release have the kept releases read again,
/// once with the next board, however many new names came in. More of the
/// same, or those of a server that nobody used yet, do not.
#[tokio::test]
async fn a_release_never_seen_has_the_kept_ones_read_again() {
    let dir = tempfile::tempdir().unwrap();
    let state = state_in(dir.path(), openlens_meta::Meta::in_memory().unwrap());
    // Each event goes to the files at once.
    let policy = openlens_storage::FlushPolicy {
        max_events: 1,
        ..Default::default()
    };
    let (writer, _) = openlens_storage::Writer::open(dir.path(), policy).unwrap();
    let state = crate::AppState {
        writer: Arc::new(Mutex::new(writer)),
        ..state
    };
    let kept = async |n: i64| {
        let hour = |_| std::time::Duration::from_secs(3_600);
        let read = async { Ok::<_, ()>(n) };
        let store = state.query.kept();
        let r = store.get("p1", "releases", String::new(), hour, read);
        r.await.unwrap().value
    };
    let land_in = |project: &str, who: &str, environment: &str, release: &str| {
        let now = chrono::Utc::now();
        let ev = openlens_event::Event {
            uuid: format!("{project} {who} {environment} {release}"),
            project: project.into(),
            event: "$pageview".into(),
            distinct_id: who.into(),
            session_id: None,
            timestamp: now,
            received_at: now,
            url: None,
            path: None,
            feature: None,
            role: None,
            account: None,
            plan: None,
            environment: environment.into(),
            release: Some(release.into()),
            flags: None,
            properties: "{}".into(),
        };
        state.writer.lock().unwrap().append(&[ev]).unwrap();
        crate::flush(&state).unwrap();
    };
    let land = |who: &str, environment: &str, release: &str| {
        land_in("p1", who, environment, release);
    };
    assert_eq!(kept(1).await, 1);
    land_in("p2", "ann", "production", "v1");
    assert_eq!(kept(2).await, 1, "of another project");
    land("ann", "production", "v1");
    assert_eq!(kept(2).await, 2, "never seen");
    land("bob", "production", "v1");
    land("$server", "production", "v2");
    assert_eq!(kept(3).await, 2, "nothing new");
    land("ann", "production", "v2");
    assert_eq!(kept(4).await, 4, "its first person");
    land("ann", "staging", "v2");
    assert_eq!(kept(5).await, 5, "never seen there");
    for name in ["x1", "x2", "x3"] {
        land("eve", "production", name);
    }
    assert_eq!(kept(6).await, 6);
    assert_eq!(kept(7).await, 6, "read once for all three");
}

/// D-266: an erasure empties all that was made of the events, and what was
/// being made of them when it came is not kept.
#[tokio::test]
async fn an_erasure_empties_what_was_made_of_the_boards() {
    let dir = tempfile::tempdir().unwrap();
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let p = meta.create_project("Erased", None).unwrap();
    let state = state_in(dir.path(), meta);
    let c = &state.caches;
    let page = || "/s/link".to_owned();
    c.share_pages.insert(page(), "40 users".into());
    c.ask_briefs.insert(p.id.clone(), (1, "40 users".into()));
    c.ask_last_sent
        .insert(p.id.clone(), serde_json::json!({"users": 40}));
    let kept = || {
        [
            c.share_pages.get(&page()).is_some(),
            c.ask_briefs.get(&p.id).is_some(),
            c.ask_last_sent.get(&p.id).is_some(),
        ]
    };
    let before = state.boards.generation(&p.id);
    assert_eq!(kept(), [true; 3]);
    crate::privacy::erased(&state, &p.id);
    assert_eq!(kept(), [false; 3]);

    // A page that had read the boards before it ends now.
    let keep = |generation| {
        let (pages, html) = (&c.share_pages, "39 users".to_owned());
        crate::privacy::keep(&state, &p.id, generation, pages, page(), html);
        c.share_pages.get(&page()).is_some()
    };
    assert!(!keep(before));
    assert!(keep(state.boards.generation(&p.id)));
}

/// D-263: the page of a board computes none of the parts it does not show.
/// They are computed once something asks for the whole board, and are kept
/// for as long as that board. When they fail, the API gives the board of the
/// page and names them; what decides from the whole board is refused (D-276).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_parts_of_a_board_are_computed_on_demand_and_kept_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let p = meta.create_project("Whole", None).unwrap();
    let state = state_in(dir.path(), meta);
    let f = crate::board_query::BoardQuery::default()
        .filters("UTC")
        .unwrap();
    let key = super::key_of(&p.id, &f, None);
    let computed = || state.boards.get(&key).unwrap().parts.computed();
    let none = (false, false);
    let lacks_parts = async |state: &crate::AppState| {
        let b = super::full(state, &p.id, &f, None).await.unwrap();
        b.is_unread(openlens_engine::BoardBlock::Detail)
    };
    super::prewarm(&state).await;
    super::board(&state, &p.id, &f, None).await.unwrap();
    assert_eq!(computed(), none, "nothing asked for them");

    let broken = without_queries(&state);
    assert!(lacks_parts(&broken).await);
    super::full_if_read(&broken, &p.id, &f, None)
        .await
        .unwrap_err();
    assert_eq!(computed(), none, "a failure is not kept");
    // A page that shows one of its blocks reads these alone (#1318).
    let (b, _) = super::with_revenue(&state, &p.id, &f, None).await.unwrap();
    assert!(b.home.unread.is_empty());
    assert_eq!(computed(), (true, false));
    assert!(!lacks_parts(&state).await, "nor said again");
    assert_eq!(computed(), (true, true));
    // Where no query works, the kept ones are served.
    assert!(!lacks_parts(&broken).await);
    assert_eq!(state.boards.computed(), 1, "all beside one board");

    state.boards.forget(&p.id);
    super::full(&broken, &p.id, &f, None).await.unwrap_err();
}

/// A piece of the SQL of the board's Web Vitals only.
const VITALS: &str = "approx_percentile_cont(v, 0.75) AS p75, count(*) AS samples";

/// D-269: a board that lacks a block is shown while it rests, then computed
/// again with no new data. What decides from a board refuses it, and the
/// portfolio does not read "not measured" from it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_board_that_lacks_a_block_is_never_kept_as_a_whole_one() {
    use openlens_engine::commands::Host;
    let dir = tempfile::tempdir().unwrap();
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let p = meta.create_project("Partial", None).unwrap();
    let state = state_in(dir.path(), meta);
    let failing = crate::AppState {
        query: state.query.failing_for_tests(&[VITALS]),
        ..state.clone()
    };
    let f = crate::board_query::BoardQuery::default()
        .filters("UTC")
        .unwrap();
    let key = super::key_of(&p.id, &f, None);
    let lacks = async || {
        let b = super::board(&failing, &p.id, &f, None).await.unwrap();
        b.is_unread(openlens_engine::BoardBlock::Vitals)
    };
    assert!(lacks().await);
    set_took(&state, std::time::Duration::from_secs(20));
    assert!(lacks().await);
    super::prewarm(&state).await;
    assert_eq!(state.boards.computed(), 1, "it rests, and is served");

    let entry = || state.boards.get(&key).unwrap();
    let refused = Host::board(&failing, &p.id, &f, None).await.unwrap_err();
    assert!(refused.to_string().contains("vitals"), "{refused}");
    Host::full_board(&failing, &p.id, &f, None)
        .await
        .unwrap_err();
    assert_eq!(
        entry().parts.computed(),
        (false, false),
        "its parts were for nothing"
    );
    let portfolio = async || super::kept_default(&state, &p, None).await.board.is_some();
    assert!(!portfolio().await);
    // The API gives the rest of the whole board.
    super::full(&failing, &p.id, &f, None).await.unwrap();

    // It has rested, and no new data came: a whole one takes its place.
    assert!(state.boards.rests(&key), "as a board that failed");
    let whole = std::time::Duration::ZERO;
    state
        .boards
        .attempted(key.clone(), (whole, whole), End::Whole);
    set_took(&state, std::time::Duration::ZERO);
    super::prewarm(&state).await;
    assert_eq!(state.boards.computed(), 2);
    assert!(entry().board.unread.is_empty() && portfolio().await);
    Host::full_board(&state, &p.id, &f, None).await.unwrap();
    super::prewarm(&state).await;
    assert_eq!(state.boards.computed(), 2, "whole, it is up to date");
}

/// D-281: the revenue is read beside the board. When it could not be read,
/// the board says it, and still decides.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_board_says_when_its_revenue_could_not_be_read() {
    use openlens_engine::commands::Host;
    let dir = tempfile::tempdir().unwrap();
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let p = meta.create_project("Beside", None).unwrap();
    let state = state_in(dir.path(), meta);
    let map = "features:\n  - key: buy\n    name: Buy\n    success: order_paid\n    entry: { routes: ['/buy'] }\n";
    let map = openlens_featuremap::parse(map).map.unwrap();
    let map = Some((&map, 1));
    let f = crate::board_query::BoardQuery::default()
        .filters("UTC")
        .unwrap();
    let b = super::board(&state, &p.id, &f, map).await.unwrap();
    assert_eq!(b.unread_beside, openlens_engine::UnreadBeside::default());
    // Nothing kept from the board before.
    crate::privacy::erased(&state, &p.id);
    // A piece of its SQL.
    let sql = "GROUPING SETS ((cur, event), (cur, role), (cur, release))";
    let failing = crate::AppState {
        query: state.query.failing_for_tests(&[sql]),
        ..state.clone()
    };
    let b = super::board(&failing, &p.id, &f, map).await.unwrap();
    assert!(b.unread_beside.revenue);
    assert!(b.unread.is_empty(), "{:?}", b.unread);
    Host::board(&failing, &p.id, &f, map).await.unwrap();
}

/// D-269: the numbers of a past range are not kept from a board that lacks
/// some of them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_past_range_keeps_nothing_of_a_board_that_lacks_a_block() {
    let dir = tempfile::tempdir().unwrap();
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let p = meta.create_project("Past", None).unwrap();
    let state = state_in(dir.path(), meta);
    let failing = crate::AppState {
        query: state.query.failing_for_tests(&[VITALS]),
        ..state.clone()
    };
    let day = |ago| (chrono::Utc::now() - chrono::Duration::days(ago)).date_naive();
    let f = openlens_engine::Filters {
        window: openlens_engine::Window::Range {
            from: day(9),
            to: day(5),
        },
        tz: "UTC".into(),
        ..openlens_engine::Filters::default()
    };
    super::board(&failing, &p.id, &f, None).await.unwrap();
    assert!(state.boards.closed().is_empty());
    state.boards.forget(&p.id);
    super::board(&state, &p.id, &f, None).await.unwrap();
    assert!(!state.boards.closed().is_empty());
}

/// D-480: the server's requests and the capture coverage hold no person, so
/// the board of a role takes them from the board of everyone, until a day
/// they read is written.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_board_of_a_role_takes_what_no_role_changes() {
    use openlens_engine::BoardBlock::{CaptureCoverage, Server};
    let dir = tempfile::tempdir().unwrap();
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let p = meta.create_project("Roles", None).unwrap();
    let state = state_in(dir.path(), meta);
    let day = |ago| (chrono::Utc::now() - chrono::Duration::days(ago)).date_naive();
    let of = |role: Option<&str>| openlens_engine::Filters {
        window: openlens_engine::Window::Range {
            from: day(9),
            to: day(5),
        },
        role: role.map(Into::into),
        ..openlens_engine::Filters::default()
    };
    // The two queries they are read with.
    let sql = ["AS route, sum(", "event = '$pageview' AND path IS NOT NULL"];
    let failing = crate::AppState {
        query: state.query.failing_for_tests(&sql),
        ..state.clone()
    };
    let lacks = async |role| {
        let b = super::board(&failing, &p.id, &of(Some(role)), None)
            .await
            .unwrap();
        (b.is_unread(Server), b.is_unread(CaptureCoverage))
    };
    assert_eq!(lacks("admin").await, (true, true), "nothing kept yet");
    super::board(&state, &p.id, &of(None), None).await.unwrap();
    assert_eq!(lacks("member").await, (false, false));
    state.boards.closed().days_changed(&p.id, [day(6)]);
    assert_eq!(lacks("guest").await, (true, true), "a day was written");
}

#[test]
fn a_bump_only_ages_its_own_project() {
    let c = BoardCache::default();
    assert_eq!(c.generation("a"), 0);
    c.bump("a");
    c.bump("a");
    assert_eq!(c.generation("a"), 2);
    assert_eq!(c.generation("b"), 0, "project b is untouched");
}

/// #1367: the list of releases never waits for its better and worse counts.
/// It asks for them, and a later one has them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_releases_are_compared_behind_the_list() {
    use openlens_engine::commands::releases::{List, ListInput};
    use openlens_engine::commands::{Caller, Command};
    use openlens_engine::release_changes::State;
    let dir = tempfile::tempdir().unwrap();
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let p = meta.create_project("Shipped", None).unwrap();
    let state = state_in(dir.path(), meta);
    let state = crate::AppState {
        query: state.query.clone().keeping_long(),
        ..state
    };
    let seen = |release: &str, days: i64| page_view(&p.id, release, days);
    {
        let mut writer = state.writer.lock().unwrap();
        writer.append(&[seen("v1", 9), seen("v2", 6)]).unwrap();
        writer.flush().unwrap();
    }
    let newest = async || {
        let input = ListInput {
            project: p.id.clone(),
            environment: None,
        };
        let r = List::run(&state, &Caller::default(), input).await.unwrap();
        assert_eq!(r.releases[0].release, "v2");
        r.releases[0].changes.clone().unwrap()
    };
    let first = newest().await;
    assert_eq!(first.state, State::NotComparedYet);
    assert_eq!(first.with.as_deref(), Some("v1"));
    let mut later = first;
    for _ in 0..200 {
        if later.state != State::NotComparedYet {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        later = newest().await;
    }
    assert_eq!(later.state, State::Compared);
    assert!(later.better.is_some() && later.worse.is_some());
}

/// D-310: the board of Home that a page asks for beside its own numbers does
/// not take the slot of the pages: a reader who goes from role to role starts
/// one for each, and they go on after the page is gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_board_read_beside_a_page_leaves_a_slot_to_the_pages() {
    let dir = tempfile::tempdir().unwrap();
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let p = meta.create_project("Beside", None).unwrap();
    let state = state_in(dir.path(), meta);
    let f = crate::board_query::BoardQuery::default()
        .filters("UTC")
        .unwrap();
    let (beside, _, asked, _) = super::owned(&state, &p.id, &f, None);
    assert!(beside.query.is_behind_pages() && !state.query.is_behind_pages());
    // It is the board of Home all the same: kept for it.
    super::board(&beside, &p.id, &asked, None).await.unwrap();
    assert!(super::warm(&state, &p.id, &f, None));
}
