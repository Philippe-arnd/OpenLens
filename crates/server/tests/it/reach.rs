//! #959, D-157: a browser's failed request, did the server ever see it?
//! What the Node SDK sends through `/capture` (route stats and a trace
//! filter) is checked at ingestion, and `GET /errors`, the `errors` tool
//! and the `routes` tool answer it alike: a request in the filter was
//! received, with the server's side; one absent never reached the server.

use openlens_engine::commands::{Caller, Command, routes};
use openlens_engine::reach;

use super::agent_views::over_mcp;
use super::*;

/// Received by the server: in its filter, and its slowest exemplar.
const SEEN: &str = "4bf92f3577b34da6a3ce929d0e0e4736";
/// Failed in the browser, never received.
const LOST: &str = "0af7651916cd43dd8448eb211c80319c";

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

fn at(t: chrono::DateTime<chrono::Utc>) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

#[tokio::test(flavor = "multi_thread")]
async fn errors_and_routes_say_whether_the_server_saw_a_failed_request() {
    let h = harness();
    // Three hours ago: every window around it is closed and stored.
    let t = chrono::Utc::now() - chrono::Duration::hours(3);
    let window = |t: chrono::DateTime<chrono::Utc>| {
        let s = t.timestamp();
        chrono::DateTime::from_timestamp(s - s.rem_euclid(reach::WINDOW_S), 0).unwrap()
    };
    let mut bits = vec![0u8; reach::BYTES];
    reach::add(&mut bits, SEEN);
    let filter = |w: chrono::DateTime<chrono::Utc>, extra: serde_json::Value| {
        let mut p = serde_json::json!({"$lib": "node", "$environment": "production",
            "$window_s": reach::WINDOW_S, "$filter": reach::ALGORITHM, "bits": b64(&bits),
            "n": 1, "saturated": false});
        for (k, v) in extra.as_object().unwrap() {
            p[k] = v.clone();
        }
        serde_json::json!({"event": "$trace_filter", "distinct_id": "$server", "timestamp": at(w), "properties": p})
    };
    let mut events = vec![
        // The server: its route, with the received request as exemplar.
        serde_json::json!({"event": "$request_stats", "distinct_id": "$server", "timestamp": at(window(t)),
            "properties": {"$lib": "node", "$environment": "production",
                "$metric": "http.server.request.duration", "$unit": "s",
                "http.request.method": "PUT", "http.route": "/api/tasks/:id",
                "http.response.status_code": 200, "count": 40, "sum": 1.2, "min": 0.01, "max": 0.098,
                "bucket_counts": [0,0,10,30,0,0,0,0,0,0,0,0,0,0,0], "$window_s": 600,
                "exemplars": [{"value": 0.098, "time": at(t), "trace_id": SEEN}]}}),
        // A hostile filter: wrong length, from a user: dropped.
        serde_json::json!({"event": "$trace_filter", "distinct_id": "u9", "timestamp": at(window(t)),
            "properties": {"$window_s": 600, "$filter": "ol-bloom-1", "bits": "AAAA", "n": 1, "saturated": false}}),
    ];
    // The filters of the windows around it; one carries a stray property.
    let mut w = window(t - chrono::Duration::minutes(15));
    while w <= t + chrono::Duration::minutes(5) {
        events.push(filter(
            w,
            serde_json::json!({"note": "visitor@example.com"}),
        ));
        w += chrono::Duration::seconds(reach::WINDOW_S);
    }
    // The browser: two PUTs that got no response, 23 s after they were sent.
    for (who, trace, task) in [("u1", SEEN, 667), ("u2", LOST, 668)] {
        events.push(
            serde_json::json!({"event": "$request_failed", "distinct_id": who,
            "session_id": format!("s-{who}"), "timestamp": at(t),
            "properties": {"$method": "PUT", "$path": format!("/api/tasks/{task}"), "$status": 0,
                "$ms": 23000, "trace_id": trace}}),
        );
    }
    let body = serde_json::json!({ "key": h.key, "batch": events }).to_string();
    let (status, v) = post(&h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    openlens_server::flush_now(&h.state).unwrap();

    // Stored: only well-formed filters of `$server`, only their fields.
    let stored = h
        .state
        .query
        .sql(
            "default",
            "SELECT distinct_id, properties FROM raw_events WHERE event = '$trace_filter'",
        )
        .await
        .unwrap()
        .rows;
    assert!(!stored.is_empty());
    for r in &stored {
        assert_eq!(r["distinct_id"], "$server");
        let p: serde_json::Value = serde_json::from_str(r["properties"].as_str().unwrap()).unwrap();
        let mut keys: Vec<&str> = p.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            ["$filter", "$window_s", "bits", "n", "saturated"],
            "{p}"
        );
    }
    // Never user activity.
    let seen = h
        .state
        .query
        .sql(
            "default",
            "SELECT count(*) AS n FROM events WHERE event = '$trace_filter'",
        )
        .await
        .unwrap()
        .rows;
    assert_eq!(seen[0]["n"], 0);

    // `GET /errors`: one received, with the server's side; one not.
    let r = get(&h, "/api/projects/default/errors", None, true).await;
    assert_eq!(r.status(), StatusCode::OK);
    let api: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    let failed = &api["failed_requests"];
    let split = &failed["reach"];
    assert!(split["received"].as_i64() > Some(0), "{failed}");
    assert!(split["not_received"].as_i64() > Some(0), "{failed}");
    assert!(split["not_received_users"].as_i64() > Some(0));
    assert_eq!(
        split["received"].as_i64().unwrap()
            + split["not_received"].as_i64().unwrap()
            + split["unknown"].as_i64().unwrap(),
        failed["failed"].as_i64().unwrap()
    );
    let recent = failed["recent"].as_array().unwrap();
    let of = |trace: &str| recent.iter().find(|c| c["trace_id"] == trace).unwrap();
    assert_eq!(of(LOST)["reach"], "not_received");
    assert!(of(LOST).get("server").is_none());
    assert_eq!(of(SEEN)["reach"], "received");
    assert_eq!(of(SEEN)["server"]["route"], "PUT /api/tasks/:id");

    // The `errors` tool answers what the endpoint does.
    let (_, token) = h
        .state
        .meta
        .create_api_token("read", None, "agent", openlens_meta::OWNER)
        .unwrap();
    let mcp = over_mcp(&h, &token, "errors", serde_json::json!({})).await;
    assert_eq!(mcp, api, "errors");

    // `routes`: the route says it too, over the command and MCP alike.
    let input = routes::ListInput {
        project: "default".into(),
        ..routes::ListInput::default()
    };
    let engine = routes::List::run(&*h.state, &Caller::default(), input)
        .await
        .unwrap();
    let engine = serde_json::to_value(engine).unwrap();
    let mut mcp = over_mcp(&h, &token, "routes", serde_json::json!({})).await;
    // The tool adds the outgoing calls (`dependencies`) beside the routes.
    mcp.as_object_mut().unwrap().remove("dependencies");
    assert_eq!(mcp, engine, "routes");
    let route = mcp["routes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["route"] == "/api/tasks/:id")
        .unwrap();
    assert!(
        route["browser_failed"]["received"].as_i64() > Some(0),
        "{route}"
    );
    assert!(
        route["browser_failed"]["not_received"].as_i64() > Some(0),
        "{route}"
    );
}
