//! The impact of a change (#1089, D-247): read with a read token before
//! the merge, recorded with a write token against the commit that ships
//! it, and listed first by the release of that commit.

use super::agent_views::over_mcp;
use super::team::api_as;
use super::*;

const MAP: &str = "features:\n  - key: export\n    name: Export\n    success: exported\n    entry: { routes: ['/export'] }\n    paths: ['src/export/**', 'src/shared/**']\n    targets: { completion: 0.9 }\n  - key: search\n    name: Search\n    entry: { routes: ['/search'] }\n    paths: ['src/search/**', 'src/shared/**']\n";
const URI: &str = "/api/projects/default/impact";
/// People who open the export, of whom DONE complete it.
const PEOPLE: usize = 10;
const DONE: usize = 8;

async fn events(h: &Harness, release: &str, people: usize) {
    // Their sessions are over (D-252).
    let at = (chrono::Utc::now() - chrono::Duration::minutes(40)).to_rfc3339();
    let ev = |name: &str, i: usize, path: &str| {
        serde_json::json!({"event": name, "distinct_id": format!("secret-user-{i}"),
            "session_id": format!("s-{release}-{i}"), "timestamp": at,
            "properties": {"$pathname": path, "$environment": "production", "$release": release,
                "$role": "member", "$account": "Secret Account"}})
    };
    let mut batch = Vec::new();
    for i in 0..people {
        batch.push(ev("$identify", i, "/export"));
        batch.push(ev("$pageview", i, "/export"));
        // Everyone searches too: they still count once.
        batch.push(ev("$pageview", i, "/search"));
        if i < DONE {
            batch.push(ev("exported", i, "/export"));
        }
    }
    let body = serde_json::json!({ "key": h.key, "batch": batch }).to_string();
    let (status, v) = post(h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    openlens_server::flush_now(&h.state).unwrap();
}

fn token(h: &Harness, scope: &str) -> String {
    h.state
        .meta
        .create_api_token(scope, None, "ci", openlens_meta::OWNER)
        .unwrap()
        .1
}

fn guardrail<'a>(v: &'a serde_json::Value, feature: &str, measure: &str) -> &'a serde_json::Value {
    v["guardrails"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["feature"] == feature && g["measure"] == measure)
        .unwrap_or_else(|| panic!("no {measure} of {feature}: {v}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_gets_its_impact_before_the_merge_with_a_read_token() {
    let h = harness();
    h.state.meta.save_feature_map("default", MAP).unwrap();
    events(&h, "v1", PEOPLE).await;
    let read = token(&h, "read");

    let body = r#"{"paths": ["src/shared/a.rs", "README.md"]}"#;
    let (s, v) = api_as(&h, "POST", URI, &read, body).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["state"], "touched", "{v}");
    let features = v["features"].as_array().unwrap();
    assert_eq!(features.len(), 2, "{v}");
    // Each person counts once across the features.
    assert_eq!(v["reach"]["users"], PEOPLE, "{v}");
    assert_eq!(features[0]["users"], PEOPLE, "{v}");
    assert_eq!(v["unmatched_files"], serde_json::json!(["README.md"]));
    let g = guardrail(&v, "export", "completion");
    assert_eq!(g["sample"], PEOPLE, "{g}");
    let share = g["baseline"].as_f64().unwrap();
    assert!((share - DONE as f64 / PEOPLE as f64).abs() < 1e-9, "{g}");
    let (lo, hi) = (
        g["interval"][0].as_f64().unwrap(),
        g["interval"][1].as_f64().unwrap(),
    );
    assert!(lo < share && share < hi, "{g}");
    assert_eq!(g["target"], 0.9, "{g}");
    // Without a success event only the errors can be read.
    guardrail(&v, "search", "error_free_sessions");
    // Counts only: nobody is named.
    let text = v.to_string();
    assert!(!text.contains("secret-user") && !text.contains("Secret Account"));
    assert!(v["markdown"].as_str().unwrap().contains("`export`"), "{v}");

    // No feature touched is an answer of its own.
    let (s, none) = api_as(&h, "POST", URI, &read, r#"{"paths": ["README.md"]}"#).await;
    assert_eq!(s, StatusCode::OK, "{none}");
    assert_eq!(none["state"], "no_feature", "{none}");
    assert!(none["guardrails"].as_array().unwrap().is_empty());

    // MCP reads the same.
    let args = serde_json::json!({"paths": ["src/shared/a.rs", "README.md"]});
    let mcp = over_mcp(&h, &read, "change_impact", args).await;
    assert_eq!(mcp["reach"], v["reach"], "{mcp}");

    // A read token records nothing, and bad input is refused.
    let arm = format!("{URI}/aaaaaaa1");
    let (s, _) = api_as(&h, "PUT", &arm, &read, body).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    for bad in [r#"{"paths": []}"#, "{}", "not json"] {
        let (s, _) = api_as(&h, "POST", URI, &read, bad).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}");
    }
    let (s, _) = api_as(&h, "POST", URI, "olt_nope", body).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_map_the_impact_is_unknown_not_empty() {
    let h = harness();
    let body = r#"{"paths": ["src/a.rs"]}"#;
    let (s, v) = api_as(&h, "POST", URI, "adm_test", body).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["state"], "no_map", "{v}");
    let bare = "features:\n  - key: a\n    name: A\n";
    h.state.meta.save_feature_map("default", bare).unwrap();
    let (_, v) = api_as(&h, "POST", URI, "adm_test", body).await;
    assert_eq!(v["state"], "no_paths", "{v}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_release_of_the_commit_lists_its_guardrails_first() {
    let h = harness();
    h.state.meta.save_feature_map("default", MAP).unwrap();
    events(&h, "v1", PEOPLE).await;
    let write = token(&h, "write");
    let body = r#"{"paths": ["src/export/a.rs"]}"#;
    let arm = format!("{URI}/AAAAAAA1");
    let (s, first) = api_as(&h, "PUT", &arm, &write, body).await;
    assert_eq!(s, StatusCode::OK, "{first}");
    assert_eq!(first["duplicate"], false, "{first}");
    assert_eq!(first["armed"]["commit"], "aaaaaaa1", "{first}");
    let (s, _) = api_as(&h, "PUT", &format!("{URI}/nope"), &write, body).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // The commit ships, people use it, and a late second record changes
    // nothing: the values stay those from before.
    let release = r#"{"release": "v2", "commit": "aaaaaaa1"}"#;
    let releases = "/api/projects/default/releases";
    let (s, v) = api_as(&h, "POST", releases, &write, release).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    events(&h, "v2", 2).await;
    let (_, again) = api_as(&h, "PUT", &arm, &write, body).await;
    assert_eq!(again["duplicate"], true, "{again}");
    assert_eq!(again["armed"], first["armed"]);

    let report = format!("{releases}/v2/report");
    let (s, v) = api_as(&h, "GET", &report, "adm_test", "").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["armed"], first["armed"], "{v}");
    assert_eq!(
        guardrail(&v["armed"], "export", "completion")["sample"],
        PEOPLE
    );
    // The comparison starts with the feature it touched.
    assert_eq!(v["current"]["touched"][0], "export", "{v}");
    // The release before has none of its own.
    let (_, old) = api_as(&h, "GET", &format!("{releases}/v1/report"), "adm_test", "").await;
    assert!(old["armed"].is_null(), "{old}");

    let cookie = login_cookie(&h).await;
    let page = body_text(get(&h, "/p/default/releases", Some(&cookie), false).await).await;
    assert!(page.contains("Read first"), "the card");
}
