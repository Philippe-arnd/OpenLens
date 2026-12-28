use super::*;
use crate::audience::Audience;
use crate::routes::{BUCKETS, Exemplar};
use crate::verdict::{NewError, Side, compare};

fn side(release: &str) -> Side {
    Side {
        release: release.into(),
        users: 120,
        sessions: 400,
        bounced: 100,
        error_sessions: 8,
        ended_sessions: 400,
        task_sessions: 200,
        tasks: 400,
        avg_secs: 60.0,
        ..Side::default()
    }
}

fn route(path: &str, errors: i64, key: bool) -> RouteStat {
    let mut buckets = vec![0; BUCKETS];
    if let Some(b) = buckets.get_mut(3) {
        *b = 300;
    }
    RouteStat {
        method: "POST".into(),
        route: path.into(),
        requests: 300,
        errors,
        buckets,
        max_ms: 40,
        key_of: key.then(|| "sign-in".to_owned()),
        ..RouteStat::default()
    }
}

fn against(new: &Side, prev: &Side) -> Report {
    compare(Audience::Normal, "production", new, Some(prev), 30, &[])
}

/// #594's scenario: v2 breaks the sign-in route (5xx 0% → 100%), two
/// other routes do not move.
fn broken() -> Report {
    let mut prev = side("v1");
    prev.routes = vec![
        route("/api/auth/sign-in", 0, true),
        route("/api/a", 3, false),
        route("/api/b", 3, false),
    ];
    let mut new = side("v2");
    let mut sign_in = route("/api/auth/sign-in", 300, true);
    sign_in.first_5xx = Some(Exemplar {
        ms: 30.0,
        time: "2026-11-20T10:00:00.000Z".into(),
        status: 503,
        trace_id: None,
        session_id: Some("browser-1".into()),
        replay: false,
        stores: Vec::new(),
    });
    new.routes = vec![
        sign_in,
        route("/api/a", 3, false),
        route("/api/b", 3, false),
    ];
    new.new_errors.push(NewError {
        fingerprint: "Error: pool @ db.js".into(),
        sample: "Error: pool exhausted".into(),
        users: 3,
        count: 9,
        server: true,
    });
    against(&new, &prev)
}

#[test]
fn the_backend_group_gives_the_key_route_first_with_its_numbers_and_samples() {
    let r = broken();
    let g = backend_layer(&r).unwrap();
    let first = &g.rows[0];
    assert!(first.key && first.label.contains("POST /api/auth/sign-in"));
    assert_eq!(first.from.as_deref(), Some("0.0%"));
    assert_eq!(first.to, "100.0%");
    assert_eq!(first.sample.as_deref(), Some("300 → 300"));
    assert!(first.interval.is_some(), "{first:?}");
    assert!(
        g.rows
            .iter()
            .any(|x| x.label.contains("New server error") && x.label.contains("pool exhausted")),
        "{g:?}"
    );
    // The routes that did not move are there with their numbers too: which
    // one matters is the reader's to say.
    assert!(g.rows.iter().any(|x| x.label.contains("/api/a")), "{g:?}");
    let rows = routes(&r);
    assert_eq!(rows.len(), 3);
    let w = &rows[0];
    assert_eq!(w.route, "/api/auth/sign-in");
    assert_eq!((w.requests, w.previous_requests), (300, Some(300)));
    assert!(w.error_rate > w.previous_error_rate.unwrap());
    assert!(w.interval.is_some_and(|(lo, _)| lo > 0.9), "{w:?}");
    assert!(w.sessions.iter().any(|s| s.session == "browser-1"));
}

#[test]
fn more_routes_than_the_group_holds_are_counted() {
    let mut new = side("v2");
    new.routes = (0..GROUP_ROUTES + 3)
        .map(|i| route(&format!("/api/r{i}"), 0, false))
        .collect();
    let g = backend_layer(&against(&new, &side("v1"))).unwrap();
    assert_eq!(g.more, 3);
    assert!(g.rows.iter().all(|x| x.from.is_none()), "nothing before");
}

#[test]
fn a_release_without_server_stats_has_no_backend_group() {
    let r = against(&side("v2"), &side("v1"));
    assert!(backend_layer(&r).is_none());
    assert!(routes(&r).is_empty());
    assert!(
        crate::board_verdict::layers(&r)
            .iter()
            .all(|l| l.name != "Backend")
    );
}

/// #629: a route names its slowest request on the release.
#[test]
fn a_route_names_its_slowest_request() {
    let slowest = Exemplar {
        ms: 2400.0,
        time: "2026-11-20T10:00:00.000Z".into(),
        session_id: Some("browser-2".into()),
        ..Exemplar::default()
    };
    let mut slow = route("/api/export", 0, false);
    slow.slowest = Some(slowest.clone());
    let mut new = side("v2");
    new.routes = vec![slow, route("/api/a", 0, false)];
    let rows = routes(&against(&new, &side("v1")));
    let of = |p: &str| rows.iter().find(|w| w.route == p).unwrap();
    assert_eq!(of("/api/export").slowest.as_ref(), Some(&slowest));
    assert!(of("/api/a").slowest.is_none());
}

/// #610's crash loop: 1 restart in 48 h on v1, 150 on v2.
#[test]
fn restarts_show_in_the_backend_group_even_without_route_stats() {
    let runtime = |restarts: i64| crate::runtime::RuntimeStat {
        starts: restarts + 2,
        restarts,
        hours: 48.0,
        rss_max_bytes: Some(200 << 20),
        ..crate::runtime::RuntimeStat::default()
    };
    let (mut prev, mut new) = (side("v1"), side("v2"));
    prev.runtime = Some(runtime(1));
    new.runtime = Some(runtime(150));
    let g = backend_layer(&against(&new, &prev)).unwrap();
    assert!(g.rows[0].label.contains("restarts"), "{g:?}");
    assert!(g.rows[0].from.is_some(), "{g:?}");
}

/// #999: a route several features claim names every one of them, the most
/// used first.
#[test]
fn a_shared_route_names_every_feature_that_claims_it() {
    let shared = |errors: i64| RouteStat {
        key_of: Some("move-task".into()),
        shared_with: vec!["complete-task".into(), "reopen-task".into()],
        ..route("/api/tasks/:id", errors, true)
    };
    let (mut prev, mut new) = (side("v1"), side("v2"));
    prev.routes = vec![shared(0)];
    new.routes = vec![shared(300)];
    let r = against(&new, &prev);
    let w = routes(&r);
    assert_eq!(
        w[0].key_names().as_deref(),
        Some("move-task, complete-task, reopen-task")
    );
    let wire = serde_json::to_string(&w).unwrap();
    let note = r
        .checks
        .iter()
        .find(|c| c.kind == "route")
        .map(|c| c.note.clone())
        .unwrap_or_default();
    for n in ["move-task", "complete-task", "reopen-task"] {
        assert!(wire.contains(n), "{n}: {wire}");
        assert!(note.contains(n), "{n}: {note}");
    }
}

/// A route's server errors are read on the release itself: another
/// release's are not mixed in.
#[tokio::test]
async fn a_route_s_errors_are_those_of_the_release() {
    use openlens_event::Event;
    use openlens_query::Limits;
    use openlens_storage::{FlushPolicy, Writer};

    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let ts = chrono::Utc::now() - chrono::Duration::hours(2);
    // Three errors on v2, more on v1 with another message.
    let errors: Vec<Event> = (0..8)
        .map(|u| (u, if u < 3 { "v2" } else { "v1" }))
        .map(|(u, release)| Event {
            uuid: format!("e-{u}"),
            project: "p".into(),
            event: "$error".into(),
            distinct_id: format!("u{u}"),
            session_id: None,
            timestamp: ts,
            received_at: ts,
            url: None,
            path: None,
            feature: None,
            role: None,
            account: None,
            plan: None,
            environment: "production".into(),
            release: Some(release.into()),
            flags: None,
            properties: serde_json::json!({
                "$kind": "server",
                "$message": if release == "v2" { "Error: pool exhausted" } else { "Error: old one" },
                "http.request.method": "POST",
                "http.route": "/api/auth/sign-in",
            })
            .to_string(),
        })
        .collect();
    w.append(&errors).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());

    let shown = latest(&q, dir.path(), "p", "production", &broken()).await;
    let sign_in = shown
        .routes
        .iter()
        .find(|x| x.route == "/api/auth/sign-in")
        .unwrap();
    let e = sign_in.top_error.as_ref().unwrap();
    assert!(e.sample.contains("pool exhausted"), "{shown:?}");
    assert_eq!(e.count, 3);
}
