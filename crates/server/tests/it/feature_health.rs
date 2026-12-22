//! #1062: a feature's health in words (`features.health`, D-169), the same
//! through the API and MCP, on the feature page beside its name, and
//! *Where people struggle* on the Pages page.

use super::agent_views::over_mcp;
use super::*;

/// People who open /checkout; ERRORS of them hit an error there.
const BUYERS: usize = 12;
const ERRORS: usize = 4;

#[tokio::test(flavor = "multi_thread")]
async fn a_feature_with_errors_on_its_page_reads_used_but_painful() {
    let h = harness();
    h.state
        .meta
        .save_feature_map(
            "default",
            "features:\n  - key: checkout\n    name: Checkout\n    entry: { routes: ['/checkout'] }\n  - key: export\n    name: Export\n    entry: { routes: ['/export'] }\n",
        )
        .unwrap();
    let at = (chrono::Utc::now() - chrono::Duration::minutes(10)).to_rfc3339();
    let mut events = Vec::new();
    let ev = |name: &str, who: &str, path: &str, env: &str| {
        serde_json::json!({"event": name, "distinct_id": who, "session_id": format!("s-{who}"), "timestamp": at,
            "properties": {"$pathname": path, "$environment": env, "$message": "Card refused", "$kind": "error"}})
    };
    for i in 0..BUYERS {
        let who = format!("b{i}");
        events.push(ev("$pageview", &who, "/checkout", "production"));
        if i < ERRORS {
            events.push(ev("$error", &who, "/checkout", "production"));
        }
    }
    // Other people of the app, and an error that is not the feature's.
    for who in ["o1", "o2"] {
        events.push(ev("$pageview", who, "/home", "production"));
        events.push(ev("$error", who, "/home", "production"));
    }
    // Staging is another environment: never counted in production.
    for i in 0..BUYERS {
        events.push(ev("$error", &format!("st{i}"), "/checkout", "staging"));
    }
    let (status, _) = post(
        &h,
        "/capture",
        serde_json::json!({ "key": h.key, "batch": events })
            .to_string()
            .into_bytes(),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();

    let api = |key: &str| {
        let uri = format!("/api/projects/default/features/{key}/health");
        let h = &h;
        async move {
            let r = get(h, &uri, None, true).await;
            let status = r.status();
            let v: serde_json::Value =
                serde_json::from_str(&body_text(r).await).unwrap_or_default();
            (status, v)
        }
    };
    let (status, health) = api("checkout").await;
    assert_eq!(status, StatusCode::OK, "{health}");
    assert_eq!(health["verdict"], "used_but_painful", "{health}");
    assert_eq!(health["label"], "Used but painful");
    let errors = &health["measures"]["errors"];
    assert_eq!(errors["with_errors"], ERRORS, "{health}");
    assert_eq!(errors["sessions"], BUYERS, "{health}");
    let used = &health["measures"]["use"];
    assert!(used["users"].as_i64() < used["active"].as_i64(), "{health}");
    assert_eq!(health["signals"].as_array().unwrap().len(), 5);
    // No recording: struggle is said to be unchecked, not clean.
    assert!(
        health["unchecked"]
            .as_array()
            .unwrap()
            .iter()
            .any(|u| u.as_str().unwrap().starts_with("Struggle")),
        "{health}"
    );
    assert_eq!(health["pages"][0]["path"], "/checkout", "{health}");

    // Nobody used Export; an unknown key is refused.
    assert_eq!(api("export").await.1["verdict"], "unused");
    assert_eq!(api("nope").await.0, StatusCode::UNPROCESSABLE_ENTITY);

    // MCP answers the same verdict.
    let (_, token) = h
        .state
        .meta
        .create_api_token("read", None, "agent", openlens_meta::OWNER)
        .unwrap();
    let mcp = over_mcp(
        &h,
        &token,
        "feature_health",
        serde_json::json!({"key": "checkout"}),
    )
    .await;
    assert_eq!(mcp["verdict"], health["verdict"], "{mcp}");
    assert_eq!(mcp["reasons"], health["reasons"], "{mcp}");

    // The page shows the verdict beside the name, then the mockup's
    // sections; the Pages page says where people struggle.
    let cookie = login_cookie(&h).await;
    let page = body_text(get(&h, "/p/default/features/checkout", Some(&cookie), false).await).await;
    for s in [
        "Used but painful",
        "Sessions with errors",
        "Where people struggle",
        "Its pages",
        "Who uses it",
    ] {
        assert!(page.contains(s), "{s} missing");
    }
    let pages = body_text(get(&h, "/p/default/pages", Some(&cookie), false).await).await;
    assert!(pages.contains("Where people struggle"), "{pages}");
    assert!(!pages.contains(" style="), "the CSP forbids inline styles");

    // When a feature's pages cannot be read (here a key no query takes),
    // frictions.list still answers with the clicks naming it, and says so.
    use openlens_engine::commands::{Caller, Command, frictions};
    let input = frictions::ListInput {
        project: "default".into(),
        feature: Some("bad\u{1}key".into()),
        ..frictions::ListInput::default()
    };
    let r = frictions::List::run(&h.state, &Caller::default(), input)
        .await
        .expect("the clicks only, not an error");
    assert!(
        r.note.contains("pages could not be read right now"),
        "{}",
        r.note
    );
}

/// #1078 (D-173): a feature held to a completion target it misses reads
/// used but painful through the API, the target named in its reason.
#[tokio::test(flavor = "multi_thread")]
async fn a_feature_under_its_completion_target_reads_used_but_painful() {
    let h = harness();
    h.state
        .meta
        .save_feature_map(
            "default",
            "features:\n  - key: checkout\n    name: Checkout\n    entry: { routes: ['/checkout'] }\n    success: paid\n    targets: { completion: 0.9 }\n",
        )
        .unwrap();
    let at = (chrono::Utc::now() - chrono::Duration::minutes(10)).to_rfc3339();
    let ev = |name: &str, who: &str| {
        serde_json::json!({"event": name, "distinct_id": who, "session_id": format!("s-{who}"), "timestamp": at,
            "properties": {"$pathname": "/checkout", "$environment": "production"}})
    };
    let mut events = Vec::new();
    // Every buyer opens the checkout; half of them pay.
    for i in 0..BUYERS {
        let who = format!("b{i}");
        events.push(ev("$pageview", &who));
        if i % 2 == 0 {
            events.push(ev("paid", &who));
        }
    }
    let (status, _) = post(
        &h,
        "/capture",
        serde_json::json!({ "key": h.key, "batch": events })
            .to_string()
            .into_bytes(),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();

    let r = get(
        &h,
        "/api/projects/default/features/checkout/health",
        None,
        true,
    )
    .await;
    let health: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    assert_eq!(health["verdict"], "used_but_painful", "{health}");
    let completion = &health["measures"]["completion"];
    assert_eq!(completion["sessions"], BUYERS, "{health}");
    assert_eq!(completion["completed"], BUYERS / 2, "{health}");
    assert_eq!(health["targets"][0]["measure"], "completion", "{health}");
    assert_eq!(health["targets"][0]["state"], "missed", "{health}");
    assert!(
        health["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r.as_str().unwrap().contains("under its target of 90%")),
        "{health}"
    );
}
