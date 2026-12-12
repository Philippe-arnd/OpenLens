//! Server reach (#959, D-157): the filter algorithm against the shared
//! test vector, saturation, and the classification relations.

use chrono::{DateTime, Duration, TimeZone, Utc};
use openlens_event::Event;

use super::*;

const VECTOR: &str = include_str!("../../../../sdk/trace-filter-vector.json");
const A: &str = "4bf92f3577b34da6a3ce929d0e0e4736";
const B: &str = "0af7651916cd43dd8448eb211c80319c";

fn vector() -> serde_json::Value {
    serde_json::from_str(VECTOR).unwrap()
}

/// Standard base64 with padding: what every SDK sends.
fn b64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn props(bits: &[u8], n: u64, saturated: bool) -> String {
    serde_json::json!({"$filter": ALGORITHM, "$window_s": WINDOW_S, "bits": b64(bits), "n": n, "saturated": saturated})
        .to_string()
}

#[test]
fn the_filter_matches_the_shared_test_vector() {
    let v = vector();
    assert_eq!(v["algorithm"], ALGORITHM);
    assert_eq!(v["bits"].as_u64(), Some(BITS as u64));
    assert_eq!(v["hashes"].as_u64(), Some(HASHES as u64));
    assert_eq!(v["capacity"].as_u64(), Some(CAPACITY));
    for f in v["fnv1a32"].as_array().unwrap() {
        let input = f["input"].as_str().unwrap();
        assert_eq!(
            u64::from(fnv1a32(input.bytes())),
            f["value"].as_u64().unwrap(),
            "{input}"
        );
    }
    let mut bits = vec![0u8; BYTES];
    for id in v["ids"].as_array().unwrap() {
        let t = id["trace_id"].as_str().unwrap();
        let want: Vec<usize> = id["positions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p.as_u64().unwrap() as usize)
            .collect();
        assert_eq!(positions(t).to_vec(), want, "{t}");
        add(&mut bits, t);
    }
    let nonzero: Vec<serde_json::Value> = bits
        .iter()
        .enumerate()
        .filter(|(_, b)| **b != 0)
        .map(|(i, b)| serde_json::json!([i, b]))
        .collect();
    assert_eq!(serde_json::Value::Array(nonzero), v["filter_nonzero_bytes"]);
    // Read back as the server reads what an SDK sent.
    let f = Filter::parse(Utc::now(), &props(&bits, 5, false)).unwrap();
    for id in v["ids"].as_array().unwrap() {
        assert!(f.contains(id["trace_id"].as_str().unwrap()));
    }
    for id in v["absent"].as_array().unwrap() {
        assert!(!f.contains(id.as_str().unwrap()));
    }
}

#[test]
fn base64_is_read_strictly() {
    assert_eq!(decode_base64("TWFu").unwrap(), b"Man");
    assert_eq!(decode_base64("TWE=").unwrap(), b"Ma");
    assert_eq!(decode_base64("TQ==").unwrap(), b"M");
    for bad in ["TQ=", "T===", "TQ==TWFu", "TW-u", "TWF\u{e9}"] {
        assert!(decode_base64(bad).is_none(), "{bad}");
    }
    let bytes: Vec<u8> = (0..=255u8).cycle().take(1000).collect();
    assert_eq!(decode_base64(&b64(&bytes)).unwrap(), bytes);
}

#[test]
fn a_filter_of_another_shape_is_not_read() {
    let bits = vec![0u8; BYTES];
    let ok = props(&bits, 0, false);
    assert!(Filter::parse(Utc::now(), &ok).is_some());
    let mut p: serde_json::Value = serde_json::from_str(&ok).unwrap();
    for (k, v) in [
        ("$filter", serde_json::json!("ol-bloom-2")),
        ("$window_s", serde_json::json!(60)),
        ("bits", serde_json::json!(b64(&bits[1..]))),
        ("n", serde_json::json!(CAPACITY + 1)),
        ("saturated", serde_json::json!("no")),
    ] {
        let old = p[k].clone();
        p[k] = v;
        assert!(Filter::parse(Utc::now(), &p.to_string()).is_none(), "{k}");
        p[k] = old;
    }
}

fn event(name: &str, who: &str, properties: String) -> Event {
    Event {
        uuid: "u".into(),
        project: "p".into(),
        event: name.into(),
        distinct_id: who.into(),
        session_id: Some("s1".into()),
        timestamp: Utc::now(),
        received_at: Utc::now(),
        url: None,
        path: Some("/x".into()),
        feature: None,
        role: Some("admin".into()),
        account: None,
        plan: None,
        environment: "production".into(),
        release: None,
        flags: None,
        properties,
    }
}

#[test]
fn ingestion_keeps_only_well_formed_filters_with_canonical_properties() {
    let bits = vec![0u8; BYTES];
    let mut extra: serde_json::Value = serde_json::from_str(&props(&bits, 3, false)).unwrap();
    extra["email"] = "someone@example.com".into();
    let mut events = vec![
        event(names::TRACE_FILTER, "$server", extra.to_string()),
        event(names::TRACE_FILTER, "u1", props(&bits, 3, false)),
        event(names::TRACE_FILTER, "$server", "{\"bits\":\"AAAA\"}".into()),
        event("$pageview", "u1", "{}".into()),
    ];
    let dropped = sanitize(&mut events);
    assert_eq!(dropped, 2);
    assert_eq!(events.len(), 2);
    let kept = &events[0];
    assert!(
        !kept.properties.contains("email"),
        "only the filter's fields"
    );
    assert!(kept.session_id.is_none() && kept.role.is_none() && kept.path.is_none());
    assert!(Filter::parse(kept.timestamp, &kept.properties).is_some());
    assert_eq!(events[1].event, "$pageview", "other events untouched");
    assert_eq!(events[1].session_id.as_deref(), Some("s1"));

    let mut flood: Vec<Event> = (0..MAX_PER_BATCH + 5)
        .map(|_| event(names::TRACE_FILTER, "$server", props(&bits, 0, false)))
        .collect();
    sanitize(&mut flood);
    assert_eq!(flood.len(), MAX_PER_BATCH, "bounded per batch");
}

/// The failed request of the examples: sent at `at - 23 s`.
fn asked<'a>(trace: Option<&'a str>, at: DateTime<Utc>) -> Asked<'a> {
    Asked {
        trace,
        at,
        ms: Some(23_000.0),
        method: Some("PUT"),
        path: Some("/api/tasks/667"),
    }
}

fn window_of(t: DateTime<Utc>) -> DateTime<Utc> {
    let s = t.timestamp();
    Utc.timestamp_opt(s - s.rem_euclid(WINDOW_S), 0).unwrap()
}

/// Filters around `at` (the window it was sent in and the next one),
/// holding `traces`.
fn evidence(at: DateTime<Utc>, traces: &[&str], saturated: bool) -> Evidence {
    let mut bits = vec![0u8; BYTES];
    for t in traces {
        add(&mut bits, t);
    }
    let start = window_of(at - Duration::seconds(23));
    Evidence {
        filters: [start, start + Duration::seconds(WINDOW_S)]
            .into_iter()
            .map(|start| Filter {
                start,
                bits: bits.clone(),
                saturated,
            })
            .collect(),
        starts: Vec::new(),
        routes: vec![Template {
            method: "PUT".into(),
            route: "/api/tasks/:id".into(),
        }],
    }
}

#[test]
fn absent_is_not_received_present_is_received_and_no_filter_is_unknown() {
    let at = Utc::now() - Duration::hours(2);
    let now = Utc::now();
    let ev = evidence(at, &[A], false);
    assert_eq!(
        classify(&asked(Some(A), at), &ev, now),
        (Reach::Received, None)
    );
    assert_eq!(
        classify(&asked(Some(B), at), &ev, now),
        (Reach::NotReceived, None)
    );
    let none = Evidence {
        filters: Vec::new(),
        ..ev.clone()
    };
    assert_eq!(
        classify(&asked(Some(B), at), &none, now),
        (Reach::Unknown, Some(Why::NoFilter))
    );
    // Filters of other days answer nothing about this request.
    let elsewhere = evidence(at - Duration::days(1), &[], false);
    assert_eq!(
        classify(&asked(Some(B), at), &elsewhere, now).0,
        Reach::Unknown
    );
    assert_eq!(
        classify(&asked(None, at), &ev, now),
        (Reach::Unknown, Some(Why::NoTrace))
    );
}

#[test]
fn a_saturated_filter_answers_unknown_never_not_received() {
    let at = Utc::now() - Duration::hours(2);
    let ev = evidence(at, &[A], true);
    assert_eq!(
        classify(&asked(Some(B), at), &ev, Utc::now()),
        (Reach::Unknown, Some(Why::Saturated))
    );
    // What it holds it still holds: no false negative.
    assert_eq!(
        classify(&asked(Some(A), at), &ev, Utc::now()).0,
        Reach::Received
    );
}

#[test]
fn not_received_needs_a_counted_route_no_restart_and_closed_windows() {
    let at = Utc::now() - Duration::hours(2);
    let now = Utc::now();
    let ev = evidence(at, &[A], false);
    let mut elsewhere = asked(Some(B), at);
    elsewhere.path = Some("/other-service/upload");
    assert_eq!(
        classify(&elsewhere, &ev, now),
        (Reach::Unknown, Some(Why::NotARoute))
    );
    let mut restarted = ev.clone();
    restarted.starts.push(at);
    assert_eq!(
        classify(&asked(Some(B), at), &restarted, now),
        (Reach::Unknown, Some(Why::Restart))
    );
    // Seconds ago: the window it may have finished in is not stored yet.
    let recent = Utc::now() - Duration::seconds(30);
    let ev = evidence(recent, &[], false);
    assert_eq!(
        classify(&asked(Some(B), recent), &ev, Utc::now()),
        (Reach::Unknown, Some(Why::TooRecent))
    );
}

#[test]
fn paths_match_route_templates_by_segment() {
    let t = |method: &str, route: &str| Template {
        method: method.into(),
        route: route.into(),
    };
    let put = t("PUT", "/api/tasks/:id");
    assert!(matches(&put, Some("PUT"), "/api/tasks/667"));
    assert!(matches(&put, None, "/api/tasks/667/"));
    assert!(matches(
        &put,
        Some("put"),
        "api.example.com/api/tasks/667?x=1"
    ));
    assert!(!matches(&put, Some("GET"), "/api/tasks/667"));
    assert!(!matches(&put, Some("PUT"), "/api/tasks"));
    assert!(!matches(&put, Some("PUT"), "/api/tasks/667/comments"));
    assert!(matches(&t("GET", "/entries/{id}"), None, "/entries/3"));
    assert!(matches(&t("GET", "/entries/<int:id>"), None, "/entries/3"));
    assert!(matches(
        &t("GET", "/api/auth/*"),
        None,
        "/api/auth/callback/github"
    ));
    assert!(matches(&t("GET", "/*"), None, "/anything/at/all"));
    assert!(matches(&t("GET", "/"), None, "/"));
    assert!(!matches(&t("GET", "/"), None, "/x"));
    for pseudo in ["(static)", "(unmatched)", "(regex)"] {
        assert!(!matches(&t("GET", pseudo), None, "/x"), "{pseudo}");
    }
}
