//! What OpenLens sees (#1099, D-241) on stored events: a planted hole
//! shows as coverage and moves no other number of the board.

use super::*;
use openlens_engine::Board;
use openlens_engine::ranges::Range;

fn ev(n: usize, event: &str, who: &str, hours_ago: i64, path: Option<&str>, props: &str) -> Event {
    let ts = Utc::now() - Duration::hours(hours_ago);
    Event {
        uuid: format!("cc-{n}"),
        project: "p".into(),
        event: event.into(),
        distinct_id: who.into(),
        session_id: path.map(|_| format!("s-{who}")),
        timestamp: ts,
        received_at: ts,
        url: None,
        path: path.map(Into::into),
        feature: None,
        role: None,
        account: None,
        plan: None,
        environment: "production".into(),
        release: None,
        flags: None,
        properties: props.into(),
    }
}

/// What the server counted: 100 requests of a page with an id in each
/// period, and an API route.
fn served(first: usize) -> Vec<Event> {
    let point = |i: usize, route: &str, status: i64, count: i64, hours: i64| {
        let p = serde_json::json!({
            "$lib": "node", "http.request.method": "GET", "http.route": route,
            "http.response.status_code": status, "count": count,
        });
        ev(
            first + i,
            "$request_stats",
            "$server",
            hours,
            None,
            &p.to_string(),
        )
    };
    vec![
        point(0, "/orders/:id/lines/:line", 200, 90, 30),
        point(1, "/orders/:id/lines/:line", 304, 10, 30),
        // A redirect and an error serve no page.
        point(2, "/orders/:id/lines/:line", 302, 40, 30),
        point(3, "/orders/:id/lines/:line", 500, 40, 30),
        point(4, "/api/items", 200, 900, 30),
        point(5, "/orders/:id/lines/:line", 200, 100, 24 * 9),
    ]
}

/// Page loads of `n` people `hours` ago, each on an order of its own, and
/// one in-app navigation each.
fn loads(first: usize, n: usize, hours: i64) -> Vec<Event> {
    let load = r#"{"$lib":"web","$lib_version":"0.1.0","$lang":"en","$sw":1440}"#;
    let inner = r#"{"$lib":"web","$lib_version":"0.1.0"}"#;
    (0..n)
        .flat_map(|i| {
            let who = format!("v{}", first + i);
            let path = format!("/orders/{i}/lines/{}", i + 1);
            [
                ev(
                    first + 2 * i,
                    "$pageview",
                    &who,
                    hours,
                    Some(path.as_str()),
                    load,
                ),
                ev(
                    first + 2 * i + 1,
                    "$pageview",
                    &who,
                    hours,
                    Some(path.as_str()),
                    inner,
                ),
            ]
        })
        .collect()
}

async fn read(events: &[Event]) -> Board {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    w.append(events).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let b = board(&q, "p", &Filters::default(), None).await.unwrap();
    b.home
}

#[tokio::test]
async fn a_planted_hole_shows_as_coverage_and_moves_no_kpi() {
    let mut events = loads(1_000, 70, 30);
    events.extend(loads(5_000, 100, 24 * 9));
    let without = read(&events).await;
    events.extend(served(1));
    let with = read(&events).await;

    let c = with.capture_coverage.as_ref().unwrap();
    assert_eq!(c.seen.share, Some(0.7), "{c:?}");
    assert_eq!((c.seen.served, c.seen.reported), (100, 70), "{c:?}");
    let inside = |r: Option<Range>, v: f64| r.is_some_and(|r| r.low < v && v < r.high);
    assert!(inside(c.seen.share_range, 0.7), "{c:?}");
    assert_eq!(c.previous.as_ref().and_then(|p| p.share), Some(1.0));
    assert!(c.change.is_some_and(|d| d < 0.0), "{c:?}");
    assert_eq!(c.pages.len(), 1);
    assert_eq!(c.pages[0].page, "/orders/:id/lines/:line");
    assert_eq!(c.other_routes, 1, "the API is not an unseen page");
    // Every view came from an old SDK; nothing was sampled.
    assert!(c.older_sdk.as_ref().is_some_and(|p| p.count == p.of));
    assert!(!c.left_out.is_empty());

    // Without the server side: unknown, and why.
    let u = without.capture_coverage.as_ref().unwrap();
    assert!(u.seen.share.is_none() && u.why.is_some(), "{u:?}");

    // The numbers themselves are the same.
    let kpis = |b: &Board| serde_json::json!({ "users": b.users, "sessions": b.sessions, "dau": b.dau_series, "features": b.features });
    assert_eq!(kpis(&with), kpis(&without));
}

/// The requests and the errors of Home, against the 7 days before: read
/// without the times, which it does not show.
#[tokio::test]
async fn home_counts_the_requests_without_reading_their_times() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    w.append(&served(1)).unwrap();
    w.flush().unwrap();
    let reads = openlens_query::Reads::default();
    let q = QueryEngine::new(dir.path(), Limits::default()).noting(&reads);
    let b = board(&q, "p", &Filters::default(), None).await.unwrap();
    let server = b.home.server.unwrap();
    assert_eq!((server.requests, server.errors), (1_080, 40));
    let previous = (server.previous_requests, server.previous_errors);
    assert_eq!(previous, (100, 0));
    let read = reads.take();
    assert!(read.iter().any(|r| r.sql.contains("AS requests")));
    assert!(read.iter().all(|r| !r.sql.contains("bucket_counts")));
}
