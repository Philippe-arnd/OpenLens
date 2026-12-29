//! Server reach (#959, D-157): the browser's failed requests checked
//! against the server SDK's trace filters. A request in no filter never
//! reached the server: it is counted apart on the Errors page, never
//! fires a rule on failed requests and never counts as a regression;
//! one in a filter is received, with the server's side when an exemplar
//! has its trace id; without a filter it stays unknown.

use super::*;
use chrono::{DateTime, TimeZone};
use openlens_engine::reach::{self, Reach, WINDOW_S};

/// Users whose request failed, one each.
pub(super) const USERS: usize = 6;

fn trace(i: usize) -> String {
    format!(
        "{:032x}",
        0x5b8e_fff7_9803_8103_d269_b633_813f_c600_u128 + i as u128
    )
}

fn event(
    n: &str,
    who: &str,
    session: Option<&str>,
    name: &str,
    at: DateTime<Utc>,
    props: serde_json::Value,
) -> Event {
    Event {
        uuid: format!("reach-{n}"),
        project: "p".into(),
        event: name.into(),
        distinct_id: who.into(),
        session_id: session.map(Into::into),
        timestamp: at,
        received_at: at,
        url: None,
        path: Some("/board".into()),
        feature: None,
        role: Some("member".into()),
        account: None,
        plan: None,
        environment: "production".into(),
        release: Some("v2".into()),
        flags: None,
        properties: props.to_string(),
    }
}

/// Standard base64, as the SDKs send the filter.
fn b64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i <= c.len() {
                T[((n >> (18 - 6 * i)) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

/// What the server sent, as the filters hold it.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Server {
    /// Filters holding every failed request's trace id.
    Received,
    /// Filters holding other requests only.
    NotReceived,
    /// No filter at all (an app without trace filters).
    NoFilter,
}

/// `USERS` users with a page view and a failed `PUT /api/tasks/:id`
/// (status 0, 23 s after it was sent) at `at`, and the server's route
/// stats and trace filters around it.
pub(super) fn events(at: DateTime<Utc>, server: Server) -> Vec<Event> {
    let mut evs = Vec::new();
    for i in 0..USERS {
        let (who, s) = (format!("u{i}"), format!("s{i}"));
        evs.push(event(
            &format!("pv{i}"),
            &who,
            Some(&s),
            "$pageview",
            at - Duration::minutes(1),
            serde_json::json!({}),
        ));
        evs.push(event(
            &format!("rf{i}"),
            &who,
            Some(&s),
            "$request_failed",
            at,
            serde_json::json!({"$method": "PUT", "$path": format!("/api/tasks/66{i}"), "$status": 0, "$ms": 23000, "trace_id": trace(i)}),
        ));
    }
    let start = |t: DateTime<Utc>| {
        let s = t.timestamp();
        Utc.timestamp_opt(s - s.rem_euclid(WINDOW_S), 0).unwrap()
    };
    // The route, with the received request as its slowest exemplar.
    let mut stats = serde_json::json!({
        "$metric": "http.server.request.duration", "http.request.method": "PUT",
        "http.route": "/api/tasks/:id", "http.response.status_code": 200, "count": 40,
        "sum": 2.0, "min": 0.01, "max": 0.098, "bucket_counts": [0,0,10,30,0,0,0,0,0,0,0,0,0,0,0],
        "$window_s": 600,
    });
    if server == Server::Received {
        stats["exemplars"] =
            serde_json::json!([{"value": 0.098, "time": at.to_rfc3339(), "trace_id": trace(0)}]);
    }
    evs.push(event(
        "stats",
        "$server",
        None,
        "$request_stats",
        start(at),
        stats,
    ));
    if server != Server::NoFilter {
        let mut bits = vec![0u8; reach::BYTES];
        reach::add(&mut bits, "4bf92f3577b34da6a3ce929d0e0e4736");
        if server == Server::Received {
            for i in 0..USERS {
                reach::add(&mut bits, &trace(i));
            }
        }
        let props = serde_json::json!({"$filter": reach::ALGORITHM, "$window_s": WINDOW_S, "bits": b64(&bits), "n": 7, "saturated": false});
        let mut t = start(at - Duration::minutes(15));
        let mut n = 0;
        while t <= at + Duration::minutes(5) {
            evs.push(event(
                &format!("tf{n}"),
                "$server",
                None,
                "$trace_filter",
                t,
                props.clone(),
            ));
            t += Duration::seconds(WINDOW_S);
            n += 1;
        }
    }
    evs
}

/// [`events`], stored.
fn store(at: DateTime<Utc>, server: Server) -> (tempfile::TempDir, QueryEngine) {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    w.append(&events(at, server)).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    (dir, q)
}

async fn errors_page(server: Server) -> openlens_engine::FailedRequests {
    let (_d, q) = store(Utc::now() - Duration::hours(3), server);
    openlens_engine::failed_requests(&q, "p", &openlens_engine::source(None), &Filters::default())
        .await
        .unwrap()
}

#[tokio::test]
async fn absent_from_the_filters_never_reached_the_server_present_was_received() {
    let not = errors_page(Server::NotReceived).await;
    let got = errors_page(Server::Received).await;
    let none = errors_page(Server::NoFilter).await;
    assert_eq!(
        not.failed, got.failed,
        "the failures themselves are the same"
    );
    assert!(
        not.reach.not_received > 0 && not.reach.received == 0,
        "{not:?}"
    );
    assert!(not.reach.not_received_users > 0);
    assert!(
        got.reach.received > 0 && got.reach.not_received == 0,
        "{got:?}"
    );
    assert_eq!(
        none.reach.unknown, none.failed,
        "no filter: unknown, never guessed"
    );
    for r in [&not, &got, &none] {
        assert_eq!(
            r.reach.received + r.reach.not_received + r.reach.unknown,
            r.failed
        );
    }
    // The latest requests carry their verdict; a received one with an
    // exemplar shows the server's side.
    assert!(
        not.recent
            .iter()
            .all(|c| c.reach == Reach::NotReceived && c.server.is_none())
    );
    let with_side = got.recent.iter().find(|c| c.trace_id == trace(0)).unwrap();
    let side = with_side.server.as_ref().unwrap();
    assert_eq!(side.route, "PUT /api/tasks/:id");
    assert!(side.ms > 0.0);
}

#[tokio::test]
async fn requests_that_never_reached_the_server_do_not_fire_a_rule() {
    use openlens_engine::rules::pass::Outcome;
    let at = Utc::now() - Duration::hours(3);
    // Late in the rule's 15 minutes: every window around them is stored.
    let now = at + Duration::minutes(14);
    let rule = serde_json::json!({"measure": "failed_requests", "value": 4, "window_minutes": 15});
    let not = events(at, Server::NotReceived);
    let got = events(at, Server::Received);
    let c = crate::alert_rules::check_of(not, rule.clone(), now).await;
    assert_eq!(c.outcome, Outcome::Ok, "{}", c.text);
    let c = crate::alert_rules::check_of(got, rule, now).await;
    assert_eq!(
        c.outcome,
        Outcome::Firing,
        "the same failures, received by the server, do: {}",
        c.text
    );
}

/// A developer who lost the network is not among the people the rule
/// counts, so nobody is taken off their number for it.
#[tokio::test]
async fn the_team_s_own_network_does_not_silence_a_rule() {
    use openlens_engine::rules::pass::Outcome;
    let at = Utc::now() - Duration::hours(3);
    let mut evs = events(at, Server::Received);
    for (n, name, props) in [
        (
            "dev-id",
            "$identify",
            serde_json::json!({"$internal": true}),
        ),
        (
            "dev-rf",
            "$request_failed",
            serde_json::json!({"$method": "PUT", "$path": "/api/tasks/99", "$status": 0, "$ms": 23000, "trace_id": trace(USERS)}),
        ),
    ] {
        evs.push(event(n, "dev", Some("s-dev"), name, at, props));
    }
    // One less than the people whose request failed.
    let rule =
        serde_json::json!({"measure": "failed_requests", "value": USERS - 1, "window_minutes": 15});
    let c = crate::alert_rules::check_of(evs, rule, at + Duration::minutes(14)).await;
    assert_eq!(c.outcome, Outcome::Firing, "{}", c.text);
}

/// The replay leaves them out as the live rule does.
#[tokio::test]
async fn the_replay_leaves_out_who_never_reached_the_server() {
    use openlens_engine::rules::{Measure, Rule, replay::replay};
    let now = Utc::now();
    // One minute into a window that is over for three hours.
    let at = now - Duration::hours(3) + Duration::minutes(1);
    let rule = Rule {
        measure: Measure::FailedRequests,
        value: Some(4.0),
        window_minutes: 15,
        ..Rule::default()
    };
    for (server, times) in [(Server::Received, 1), (Server::NotReceived, 0)] {
        let (h, p) = crate::maintenance::TestHost::new();
        let mut evs = events(at, server);
        // The app was there before.
        let old = now - Duration::days(10);
        evs.push(event(
            "old",
            "u0",
            Some("s-old"),
            "$pageview",
            old,
            serde_json::json!({}),
        ));
        for e in &mut evs {
            e.project.clone_from(&p.id);
        }
        crate::alert_rules::store(&h, &evs);
        let r = replay(&h, &p, &rule, chrono_tz::UTC, now).await;
        assert!(r.read, "{:?}", r.note);
        assert_eq!(r.times, times, "{:?}", r.firings);
    }
}

#[tokio::test]
async fn requests_that_never_reached_the_server_are_no_regression() {
    let at = Utc::now() - Duration::hours(3);
    let (_n, not) = store(at, Server::NotReceived);
    let b = board(&not, "p", &Filters::default(), None).await.unwrap();
    assert!(
        b.comparisons()
            .iter()
            .filter(|c| c.kind == "release_errors")
            .all(|c| c.difference.is_some_and(|d| d.abs() < f64::EPSILON)),
        "{:?}",
        b.detail.compared
    );
    assert!(b.sessions.error_rate.abs() < f64::EPSILON, "not errors");
}
