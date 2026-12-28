//! The journeys people really take, over the API and MCP (#1093, D-248).

use super::agent_views::over_mcp;
use super::team::api_as;
use super::*;

const MAP: &str = "features:\n  - key: export\n    name: Export\n    success: exported\n    entry: { routes: ['/export'] }\n";
const URI: &str = "/api/projects/default/journeys";

#[tokio::test(flavor = "multi_thread")]
async fn a_read_token_gets_the_journeys_and_mcp_answers_the_same() {
    let h = harness();
    h.state.meta.save_feature_map("default", MAP).unwrap();
    let now = chrono::Utc::now();
    let mut batch = Vec::new();
    for i in 0..5 {
        for (n, name, path) in [
            (3, "$pageview", "/secret-page"),
            (2, "$click", "/secret-page"),
            (1, "$pageview", "/export"),
            (0, "exported", "/export"),
        ] {
            let at = (now - chrono::Duration::minutes(10 + n)).to_rfc3339();
            batch.push(serde_json::json!({"event": name,
                "distinct_id": format!("secret-user-{i}"), "session_id": format!("secret-s-{i}"),
                "timestamp": at, "properties": {"$pathname": path, "$environment": "production",
                    "$tag": "a", "$label": "Export", "$id": "secret-id"}}));
        }
    }
    let body = serde_json::json!({ "key": h.key, "batch": batch }).to_string();
    let (s, v) = post(&h, "/capture", body.into_bytes(), false).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    openlens_server::flush_now(&h.state).unwrap();
    let read = h
        .state
        .meta
        .create_api_token("read", None, "tests", openlens_meta::OWNER)
        .unwrap()
        .1;

    let (s, v) = api_as(&h, "GET", URI, &read, "").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["version"], 1, "{v}");
    let path = &v["successes"][0]["paths"][0];
    assert_eq!(path["sessions"], 5, "{v}");
    assert_eq!(path["steps"][0]["page"], "/:id", "{v}");
    assert_eq!(path["steps"][0]["clicks"][0]["label"], "Export", "{v}");
    assert_eq!(path["steps"][1]["page"], "/export", "{v}");
    assert!(!v.to_string().contains("secret"), "{v}");

    let mcp = over_mcp(&h, &read, "real_journeys", serde_json::json!({})).await;
    assert_eq!(mcp["successes"], v["successes"], "{mcp}");

    // Another environment has none of them.
    let (s, other) = api_as(&h, "GET", &format!("{URI}?env=staging"), &read, "").await;
    assert_eq!(s, StatusCode::OK, "{other}");
    assert_eq!(other["successes"][0]["sessions"], 0, "{other}");
    let (s, _) = api_as(&h, "GET", URI, "olt_nope", "").await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}
