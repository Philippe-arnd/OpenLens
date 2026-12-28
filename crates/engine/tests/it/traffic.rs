//! *Traffic stopped* (#1151, D-196): an alert for the team, raised only
//! when a regular flow stops, closed in silence once the hour has no usual
//! level, and never a sign that the app is down.

use chrono::{DateTime, Duration, Utc};
use openlens_engine::commands::Host;
use openlens_engine::commands::alerts::{Traffic, status, track_traffic, traffic_stopped_at};
use openlens_engine::commands::status_page::{self, Component};
use openlens_event::Event;

use super::lifecycle::{ev, store};
use super::maintenance::TestHost;

/// Yesterday at 12:30 UTC, so a week's events stay within one hour.
fn half_past_noon() -> DateTime<Utc> {
    let day = Utc::now().date_naive() - Duration::days(1);
    day.and_hms_opt(12, 30, 0).unwrap().and_utc()
}

/// `n` events within the 20 minutes before `now`, `weeks` weeks earlier.
fn busy(now: DateTime<Utc>, weeks: i64, n: i64) -> Vec<Event> {
    (0..n)
        .map(|i| {
            let mut e = ev("u1", "$pageview", "s1", 0, "/", "{}");
            e.uuid = format!("w{weeks}-{i}");
            e.timestamp = now - Duration::days(7 * weeks) - Duration::minutes(i % 20);
            e.received_at = e.timestamp;
            e
        })
        .collect()
}

#[tokio::test]
async fn a_regular_flow_that_stops_is_announced() {
    let now = half_past_noon();
    let evs: Vec<Event> = (1..=4).flat_map(|w| busy(now, w, 40)).collect();
    let (_dir, q) = store(&evs);
    let seen = traffic_stopped_at(&q, "p", None, now).await;
    assert!(seen.stopped(), "{seen:?}");
    let (h, p) = TestHost::new();
    // The first pass opens the incident, the next one announces it.
    track_traffic(&h, &p, &seen).await;
    track_traffic(&h, &p, &seen).await;
    let sent = h.sent();
    assert!(
        sent.iter().any(|m| m.0.contains("gets no traffic")),
        "{sent:?}"
    );
}

#[tokio::test]
async fn one_busy_week_is_not_a_usual_level() {
    let now = half_past_noon();
    // More events than the four regular weeks above, all in one week.
    let (_dir, q) = store(&busy(now, 4, 400));
    let seen = traffic_stopped_at(&q, "p", None, now).await;
    assert_eq!(seen, Traffic::NoUsualLevel);
    let (h, p) = TestHost::new();
    track_traffic(&h, &p, &seen).await;
    assert!(h.meta().open_incident(&p.id, "traffic").unwrap().is_none());
}

#[tokio::test]
async fn an_hour_without_a_usual_level_closes_the_incident_with_no_message() {
    let (h, p) = TestHost::new();
    let now = Utc::now().timestamp();
    let id = h
        .meta()
        .start_incident(&p.id, "traffic", now - 7200, "no event for 60 min")
        .unwrap();
    h.meta().incident_notified(id, now - 7200).unwrap();
    track_traffic(&h, &p, &Traffic::NoUsualLevel).await;
    assert!(h.meta().open_incident(&p.id, "traffic").unwrap().is_none());
    assert!(
        h.sent().is_empty(),
        "nobody knows it is back: {:?}",
        h.sent()
    );
}

#[tokio::test]
async fn a_failed_read_leaves_the_incident_as_it_is() {
    let (_dir, q) = store(&busy(half_past_noon(), 1, 1));
    // A project id that no directory can have: the read fails.
    let seen = traffic_stopped_at(&q, "../p", None, Utc::now()).await;
    assert_eq!(seen, Traffic::Unread);
    let (h, p) = TestHost::new();
    h.meta()
        .start_incident(&p.id, "traffic", Utc::now().timestamp() - 7200, "x")
        .unwrap();
    track_traffic(&h, &p, &seen).await;
    assert!(h.meta().open_incident(&p.id, "traffic").unwrap().is_some());
}

/// The page of a project that shows production only.
fn page(h: &TestHost, project: &str) -> status_page::Public {
    let app = Component {
        environment: "production".into(),
        name: "App".into(),
        response_time: false,
    };
    status_page::public(h.meta(), project, "Shop", &[app], true, Utc::now()).unwrap()
}

#[tokio::test]
async fn missing_traffic_never_shows_an_app_as_down() {
    let (h, p) = TestHost::new();
    let m = h.meta();
    let now = Utc::now().timestamp();
    // One incident over, one open.
    let past = m
        .start_incident(&p.id, "traffic", now - 90_000, "no event")
        .unwrap();
    m.end_incident(past, now - 80_000).unwrap();
    m.start_incident(&p.id, "traffic", now - 7200, "no event")
        .unwrap();
    assert_eq!(status(m, &p.id).state, "off", "no address, no check");
    assert_eq!(page(&h, &p.id).components[0].state, "unknown");
    for k in 0..10 {
        m.record_check(&p.id, now - 60 * k, true, Some(200), Some(80), None)
            .unwrap();
    }
    let v = page(&h, &p.id);
    assert_eq!(
        (v.state, v.components[0].state),
        ("operational", "operational")
    );
    assert!(
        v.incidents.is_empty(),
        "an internal alert: {:?}",
        v.incidents
    );
    let s = status(m, &p.id);
    assert_eq!((s.state, s.since), ("up", None));
    assert_eq!(s.open.len(), 1, "still an open incident inside");
    // The probe's own incident still says down, and since when.
    m.start_incident(&p.id, "down", now - 120, "HTTP 503")
        .unwrap();
    assert_eq!(page(&h, &p.id).state, "down");
    let s = status(m, &p.id);
    assert_eq!((s.state, s.since), ("down", Some(now - 120)));
}
