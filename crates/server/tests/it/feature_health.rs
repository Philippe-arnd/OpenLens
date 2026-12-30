//! #1062, #1147: a feature's health in numbers (`features.health`, D-215), the same
//! through the API and MCP, on the feature page beside its name, and
//! *Where people struggle* on the Pages page.

use super::agent_views::over_mcp;
use super::*;

/// People who open /checkout; ERRORS of them hit an error there.
const BUYERS: usize = 12;
const ERRORS: usize = 4;

#[tokio::test(flavor = "multi_thread")]
async fn a_feature_with_errors_on_its_page_gives_the_numbers_not_a_verdict() {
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
    // Day by day (#1362), the same sessions and the same errors.
    let from = (chrono::Utc::now() - chrono::Duration::days(1)).format("%Y-%m-%d");
    let uri =
        |key: &str, from: &str| format!("/api/projects/default/features/{key}/trend?from={from}");
    let r = get(&h, &uri("checkout", &from.to_string()), None, true).await;
    assert_eq!(r.status(), StatusCode::OK);
    let trend: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    let on = &trend["error_sessions"];
    assert_eq!(on["of"], BUYERS, "{trend}");
    let share = on["value"].as_f64().unwrap();
    assert!(
        (share - ERRORS as f64 / BUYERS as f64).abs() < 1e-9,
        "{trend}"
    );
    assert!(trend["finished"].is_null(), "no success event: {trend}");
    for (key, from) in [("nothing", "2026-01-01"), ("checkout", "soon")] {
        let r = get(&h, &uri(key, from), None, true).await;
        assert_eq!(r.status(), StatusCode::UNPROCESSABLE_ENTITY, "{key} {from}");
    }
    for gone in ["verdict", "label", "tone", "reasons"] {
        assert!(health.get(gone).is_none(), "{gone}: {health}");
    }
    assert!(
        health["facts"].to_string().contains("33% of the sessions"),
        "{health}"
    );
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
    let export = api("export").await.1;
    assert_eq!(export["measures"]["use"]["users"], 0, "{export}");
    assert!(
        export["summary"]
            .as_str()
            .unwrap()
            .starts_with("Nobody used it"),
        "{export}"
    );
    assert_eq!(api("nope").await.0, StatusCode::UNPROCESSABLE_ENTITY);

    // MCP answers the same.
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
    assert_eq!(mcp["summary"], health["summary"], "{mcp}");
    assert_eq!(mcp["facts"], health["facts"], "{mcp}");

    // The page shows the numbers, no verdict word, then the mockup's
    // sections; the Pages page says where people struggle.
    let cookie = login_cookie(&h).await;
    let page = body_text(get(&h, "/p/default/features/checkout", Some(&cookie), false).await).await;
    for s in [
        "33%",
        "Sessions with errors",
        "Where people struggle",
        "Performance of its pages",
        "Finished",
        "Used by, per day",
        "Who uses it",
    ] {
        assert!(page.contains(s), "{s} missing");
    }
    assert!(!page.contains("painful"), "{page}");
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
    let r = frictions::List::run(&*h.state, &Caller::default(), input)
        .await
        .expect("the clicks only, not an error");
    assert!(
        r.note.contains("pages could not be read right now"),
        "{}",
        r.note
    );
}

/// #1078 (D-173): a feature held to a completion target it misses reads
/// that target as missed through the API, with its value and sample.
#[tokio::test(flavor = "multi_thread")]
async fn a_feature_under_its_completion_target_reads_missed() {
    let h = harness();
    h.state
        .meta
        .save_feature_map(
            "default",
            "features:\n  - key: checkout\n    name: Checkout\n    entry: { routes: ['/checkout'] }\n    success: paid\n    targets: { completion: 0.9 }\n",
        )
        .unwrap();
    // Their sessions are over (D-252).
    let at = (chrono::Utc::now() - chrono::Duration::minutes(40)).to_rfc3339();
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
    let completion = &health["measures"]["completion"];
    assert_eq!(completion["sessions"], BUYERS, "{health}");
    assert_eq!(completion["completed"], BUYERS / 2, "{health}");
    assert_eq!(health["targets"][0]["measure"], "completion", "{health}");
    assert_eq!(health["targets"][0]["state"], "missed", "{health}");
    assert!(
        health["missed"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r.as_str().unwrap().contains("under its target of 90%")),
        "{health}"
    );
}
