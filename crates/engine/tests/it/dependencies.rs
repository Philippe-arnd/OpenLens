//! Outgoing dependencies (#608, D-090): a rule on a host's failures with
//! a wait of 15 minutes is announced once, and closes when the host
//! recovers; only hosts are ever read back, never a path or a query
//! (#630).

use chrono::{DateTime, Duration, Utc};
use openlens_engine::commands::Host;
use openlens_event::Event;
use openlens_meta::Project;

use crate::alert_rules::{ev, set, store, tick};
use crate::maintenance::TestHost;

const RULE: &str = "rule:pay";

fn open(h: &TestHost, p: &Project) -> bool {
    h.meta().open_incident(&p.id, RULE).unwrap().is_some()
}

/// Twelve 10-minute windows from `t0`, of 400 calls each: the first `bad`
/// fail four times out of five.
fn calls(t0: DateTime<Utc>, bad: usize) -> Vec<Event> {
    let mut out = Vec::new();
    for k in 0..12 {
        let failed = if k < bad { 320 } else { 0 };
        for (status, count) in [(200, 400 - failed), (503, failed)] {
            let mut buckets = vec![0; openlens_engine::routes::BUCKETS];
            buckets[3] = count;
            let props = serde_json::json!({
                "http.request.method": "GET", "http.response.status_code": status,
                "server.address": "api.stripe.com", "count": count, "sum": 2.4,
                "max": 0.05, "bucket_counts": buckets, "$window_s": 600,
            });
            let at = t0 + Duration::minutes(10 * k as i64);
            let mut e = ev(
                1000 * k + status,
                "$client_stats",
                "$server",
                at,
                &props.to_string(),
            );
            e.session_id = None;
            if count > 0 {
                out.push(e);
            }
        }
    }
    out
}

async fn watch(h: &TestHost, p: &Project) {
    let rule = serde_json::json!({"measure": "dependency_failures", "value": 25,
        "window_minutes": 20, "min_sample": 10, "wait_minutes": 15});
    set(h, p, "pay", rule).await.unwrap();
}

#[tokio::test]
async fn a_dependency_failing_for_15_minutes_alerts_once_and_closes_on_recovery() {
    let (h, p) = TestHost::new();
    let t0 = Utc::now() - Duration::hours(3);
    store(&h, &calls(t0, 6));
    watch(&h, &p).await;
    // A window is read ten minutes late, once it is closed.
    for m in [15, 20, 25] {
        tick(&h, &p, t0 + Duration::minutes(m)).await;
    }
    assert!(open(&h, &p), "the incident is open from the first failure");
    assert!(h.sent().is_empty(), "not announced before 15 minutes");
    for m in [30, 35, 40, 45] {
        tick(&h, &p, t0 + Duration::minutes(m)).await;
    }
    let sent = h.sent();
    assert_eq!(sent.len(), 1, "announced once: {sent:?}");
    assert!(sent[0].1.contains("api.stripe.com"), "{sent:?}");
    // Recovered: closed, and said once.
    for m in [85, 90, 95] {
        tick(&h, &p, t0 + Duration::minutes(m)).await;
    }
    assert!(!open(&h, &p));
    assert_eq!(h.sent().len(), 2, "nothing more once closed");
}

#[tokio::test]
async fn a_short_failure_is_recorded_but_never_announced() {
    let (h, p) = TestHost::new();
    let t0 = Utc::now() - Duration::hours(3);
    store(&h, &calls(t0, 1));
    watch(&h, &p).await;
    tick(&h, &p, t0 + Duration::minutes(15)).await;
    assert!(open(&h, &p));
    for m in [35, 40] {
        tick(&h, &p, t0 + Duration::minutes(m)).await;
    }
    assert!(!open(&h, &p));
    assert!(h.sent().is_empty(), "ten minutes of failures say nothing");
}

/// Stats stored with a URL in `server.address` (a client that skipped
/// the ingestion's check) are never read back as a host: the Errors
/// page's Dependencies table shows hosts only (#630).
#[tokio::test]
async fn only_hosts_are_read_back_never_a_path_or_a_query() {
    let at = chrono::Utc::now() - chrono::Duration::hours(1);
    let ev = |n: usize, address: &str| {
        let mut buckets = vec![0; openlens_engine::routes::BUCKETS];
        buckets[3] = 60;
        openlens_event::Event {
            uuid: format!("dep-{n}"),
            project: "p".into(),
            event: openlens_event::names::CLIENT_STATS.into(),
            distinct_id: "$server".into(),
            session_id: None,
            timestamp: at,
            received_at: at,
            url: None,
            path: None,
            feature: None,
            role: None,
            account: None,
            plan: None,
            environment: "production".into(),
            release: Some("v1".into()),
            flags: None,
            properties: serde_json::json!({
                "http.request.method": "GET", "http.response.status_code": 200,
                "server.address": address, "count": 60, "sum": 2.4, "max": 0.05,
                "bucket_counts": buckets, "$window_s": 600,
            })
            .to_string(),
        }
    };
    let evs = [
        ev(1, "api.stripe.com"),
        ev(2, "https://api.example.com/v1/users?token=secret"),
        ev(3, "api.example.com/v1/users"),
        ev(4, "api.example.com?token=secret"),
    ];
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) =
        openlens_storage::Writer::open(dir.path(), openlens_storage::FlushPolicy::default())
            .unwrap();
    w.append(&evs).unwrap();
    w.flush().unwrap();
    let q = openlens_query::QueryEngine::new(dir.path(), openlens_query::Limits::default());
    let hosts = openlens_engine::dependencies::list(&q, "p", "production", 1)
        .await
        .unwrap();
    assert!(
        hosts.iter().any(|h| h.host == "api.stripe.com"),
        "{hosts:?}"
    );
    assert!(
        hosts
            .iter()
            .all(|h| !h.host.contains(['/', '?', '=']) && !h.host.contains("secret")),
        "{hosts:?}"
    );
}
