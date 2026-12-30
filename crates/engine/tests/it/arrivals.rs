//! What arrives (#1334): each kind over the last 24 hours, with its last
//! time.

use chrono::{DateTime, Duration, Utc};
use openlens_engine::commands::alerts::ProjectInput;
use openlens_engine::commands::setup::{Arrivals, GetArrivals};
use openlens_engine::commands::{Caller, Command, Error};
use openlens_event::Event;

use super::alert_rules::{ev, store};
use super::maintenance::TestHost;

async fn read(h: &TestHost, project: &str) -> Result<Arrivals, Error> {
    let input = ProjectInput {
        project: project.to_owned(),
    };
    GetArrivals::run(h, &Caller::default(), input).await
}

fn ago(minutes: i64) -> DateTime<Utc> {
    Utc::now() - Duration::minutes(minutes)
}

/// One message of a server: how many requests it counted.
fn requests(n: usize, minutes: i64, count: i64) -> Event {
    let props = serde_json::json!({ "http.route": "/api/items", "count": count });
    let mut e = ev(
        n,
        "$request_stats",
        "$server",
        ago(minutes),
        &props.to_string(),
    );
    e.path = None;
    e
}

#[tokio::test]
async fn each_kind_has_its_count_and_its_last_time() {
    let (h, p) = TestHost::new();
    h.set_map(
        openlens_featuremap::parse(
            "version: 1\nfeatures:\n  - key: orders\n    name: Orders\n    entry: {routes: ['/orders']}\n  - key: export\n    name: Export\n    success: exported\n  - key: unused\n    name: Unused\n    entry: {routes: ['/unused']}\n",
        )
        .map
        .unwrap(),
    );
    let on = |mut e: Event, path: &str| {
        e.path = Some(path.into());
        e
    };
    let server_error = r#"{"$kind":"server","$message":"db down"}"#;
    let repeats = r#"{"$message":"x","$repeat":true,"$repeats":4}"#;
    let mut evs = vec![
        on(ev(1, "$pageview", "u1", ago(90), "{}"), "/orders"),
        on(ev(2, "$pageview", "u1", ago(30), "{}"), "/orders"),
        ev(3, "$click", "u1", ago(20), "{}"),
        ev(4, "$error", "u1", ago(50), r#"{"$message":"x"}"#),
        ev(5, "$error", "u1", ago(45), repeats),
        ev(6, "$error", "$server", ago(10), server_error),
        ev(7, "exported", "u1", ago(40), "{}"),
        ev(8, "$identify", "u1", ago(95), "{}"),
        // Two messages, 57 requests.
        requests(9, 60, 50),
        requests(10, 15, 7),
        // Too old, another project.
        on(ev(11, "$pageview", "u1", ago(60 * 26), "{}"), "/unused"),
    ];
    evs[1].release = Some("v2".into());
    evs[2].environment = "staging".into();
    evs[0].role = Some("owner".into());
    let mut elsewhere = ev(12, "$click", "u9", ago(1), "{}");
    elsewhere.project = "other".into();
    evs.push(elsewhere);
    store(&h, &evs);

    let a = read(&h, &p.id).await.unwrap();
    let near = |at: Option<i64>, minutes: i64| (at.unwrap() - ago(minutes).timestamp()).abs() < 30;
    assert_eq!(a.pages.count, 2);
    assert!(near(a.pages.last_at, 30), "{a:?}");
    assert_eq!(a.clicks.count, 1, "of every environment, of this project");
    assert!(near(a.clicks.last_at, 20), "{a:?}");
    assert_eq!(a.browser_errors.count, 5, "the repeats, not the server's");
    assert!(near(a.browser_errors.last_at, 45), "{a:?}");
    assert_eq!(a.server_requests.count, 57, "requests, not messages");
    assert!(near(a.server_requests.last_at, 15), "{a:?}");
    assert_eq!(a.events.count, 8, "the servers' counters are no events");
    assert!(near(a.events.last_at, 10), "{a:?}");
    assert_eq!((a.releases.count, a.logins.count), (1, 1));
    assert!(near(a.releases.last_at, 30), "{a:?}");
    assert_eq!(a.with_role.count, 1);
    let f = a.features.unwrap();
    assert_eq!((f.count, f.of), (2, 3), "{a:?}");
    assert!(near(f.last_at, 30), "{a:?}");
}

#[tokio::test]
async fn an_app_that_sends_nothing_has_zeros_and_no_time() {
    let (h, p) = TestHost::new();
    let a = read(&h, &p.id).await.unwrap();
    assert_eq!((a.events.count, a.events.last_at), (0, None));
    assert_eq!((a.server_requests.count, a.browser_errors.count), (0, 0));
    assert!(a.features.is_none() && a.map_version.is_none());
}

#[tokio::test]
async fn what_cannot_be_read_is_an_error_and_not_zeros() {
    let (mut h, p) = TestHost::new();
    store(&h, &[ev(1, "$pageview", "u1", ago(5), "{}")]);
    h.fail_queries(&["AS server_requests"]);
    assert!(matches!(read(&h, &p.id).await, Err(Error::Unavailable(_))));
    let (h, p) = TestHost::new();
    h.lose_map();
    assert!(read(&h, &p.id).await.is_err());
    assert_eq!(read(&h, "nope").await, Err(Error::NotFound));
}
