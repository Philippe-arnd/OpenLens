//! What becomes of an AI feature's answers (#1101, D-221): a planted drop
//! after a prompt change shows with its range, content sent by mistake is
//! never stored, and an app without the event sees nothing new.

use super::agent_views::over_mcp;
use super::*;

const MAP: &str = "features:
  - key: summary
    name: Summary
    renamed_from: [digest]
    entry: { routes: ['/notes'] }
    success: note_saved
";

async fn read(h: &Harness, uri: &str) -> serde_json::Value {
    let r = get(h, uri, None, true).await;
    assert_eq!(r.status(), StatusCode::OK, "{uri}");
    serde_json::from_str(&body_text(r).await).unwrap()
}

async fn capture(h: &Harness, events: Vec<serde_json::Value>) -> serde_json::Value {
    let body = serde_json::json!({ "key": h.key, "batch": events }).to_string();
    let (status, v) = post(h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    v
}

/// The events of answer `i` of prompt `version`, `hours` ago: shown, then
/// accepted (and the note saved) or rejected.
fn answer(version: &str, i: usize, hours: i64, accepted: bool) -> Vec<serde_json::Value> {
    let at = |secs: i64| {
        (chrono::Utc::now() - chrono::Duration::hours(hours) + chrono::Duration::seconds(secs))
            .to_rfc3339()
    };
    let who = format!("u{i}");
    let session = format!("s-{version}-{i}");
    let ev = |name: &str, secs: i64, props: serde_json::Value| {
        serde_json::json!({"event": name, "distinct_id": who, "session_id": session,
            "timestamp": at(secs), "properties": props})
    };
    let id = format!("{version}-{i}");
    let outcome = if accepted { "accepted" } else { "rejected" };
    // The version comes with the first event only; the former key counts.
    let mut out = vec![
        ev(
            "$ai_outcome",
            0,
            serde_json::json!({"feature": "digest", "outcome": "shown", "prompt_version": version,
                "model": "large", "interaction": id, "prompt": "SECRET WORDS"}),
        ),
        ev(
            "$ai_outcome",
            5,
            serde_json::json!({"$about": "summary", "$outcome": outcome, "$interaction": id,
                "$text": "SECRET WORDS", "answer": {"text": "SECRET WORDS"}}),
        ),
    ];
    if accepted {
        out.push(ev(
            "note_saved",
            20,
            serde_json::json!({"$pathname": "/notes"}),
        ));
    }
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drop_after_a_prompt_change_shows_with_its_range_and_no_content_is_stored() {
    let h = harness();
    h.state.meta.save_feature_map("default", MAP).unwrap();
    let mut events = Vec::new();
    for i in 0..20 {
        events.extend(answer("v1", i, 48, i < 18));
        events.extend(answer("v2", i, 4, i < 6));
    }
    events.push(
        serde_json::json!({"event": "$ai_outcome", "distinct_id": "u1",
        "properties": {"feature": "summary", "outcome": "liked"}}),
    );
    let sent = events.len();
    let reply = capture(&h, events).await;
    assert_eq!(reply["accepted"], sent - 1, "an unknown outcome: {reply}");

    let all = read(&h, "/api/projects/default/ai-outcomes").await;
    assert_eq!(all["features"].as_array().unwrap().len(), 1, "{all}");
    let x = &all["features"][0];
    assert_eq!(x["feature"], "summary", "{all}");
    // Shown then decided is one answer.
    assert_eq!(x["rates"]["answers"], 40, "{all}");
    assert_eq!(x["rates"]["only_shown"], 0, "{all}");
    assert_eq!(x["rates"]["accepted"]["count"], 24, "{all}");
    assert_eq!(x["rates"]["success"]["count"], 24, "{all}");
    assert_eq!(x["rates"]["success"]["of"], 40, "{all}");
    let c = &x["comparisons"][0];
    assert_eq!(c["by"], "prompt_version", "{all}");
    assert_eq!((&c["version"], &c["before"]), (&"v2".into(), &"v1".into()));
    let accepted = &c["changes"][0];
    assert_eq!(accepted["measure"], "accepted", "{all}");
    let n = |k: &str| accepted[k].as_f64().unwrap();
    assert!((n("difference") + 0.6).abs() < 1e-9, "{accepted}");
    assert!(n("low") < n("difference") && n("difference") < n("high"));
    assert!(n("high") < 0.0, "{accepted}");

    // A former key reads the same feature; a wrong period is refused.
    let old = read(&h, "/api/projects/default/ai-outcomes?feature=digest").await;
    assert_eq!(old["features"], all["features"]);
    let r = get(&h, "/api/projects/default/ai-outcomes?days=91", None, true).await;
    assert_eq!(r.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // Nothing of the content was stored.
    let rows = h
        .state
        .query
        .sql("default", "SELECT properties FROM raw_events")
        .await
        .unwrap()
        .rows;
    assert!(!rows.is_empty());
    assert!(!serde_json::to_string(&rows).unwrap().contains("SECRET"));

    // The MCP tool, the feature health and the page say the same.
    let (_, token) = h
        .state
        .meta
        .create_api_token("read", None, "agent", openlens_meta::OWNER)
        .unwrap();
    let mcp = over_mcp(&h, &token, "ai_outcomes", serde_json::json!({})).await;
    assert_eq!(mcp, all);
    let health = read(&h, "/api/projects/default/features/summary/health").await;
    let signals = health["signals"].as_array().unwrap();
    let ai = signals.iter().find(|s| s["label"] == "AI answers").unwrap();
    assert_eq!(ai["value"], "60%", "{ai}");
    assert_eq!(ai["tone"], "muted", "{ai}");
    let owner = login_cookie(&h).await;
    let page = body_text(
        get(
            &h,
            "/p/default/features/summary?tab=use",
            Some(&owner),
            false,
        )
        .await,
    )
    .await;
    assert!(page.contains("What becomes of its AI answers"), "{page}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_app_without_ai_outcomes_sees_nothing_new() {
    let h = harness();
    h.state.meta.save_feature_map("default", MAP).unwrap();
    capture(
        &h,
        vec![
            serde_json::json!({"event": "$pageview", "distinct_id": "u1", "session_id": "s1",
            "properties": {"$pathname": "/notes"}}),
        ],
    )
    .await;
    let all = read(&h, "/api/projects/default/ai-outcomes").await;
    assert_eq!(all["features"], serde_json::json!([]), "{all}");
    let health = read(&h, "/api/projects/default/features/summary/health").await;
    assert!(!health.to_string().contains("AI answers"), "{health}");
    assert!(health["measures"].get("ai").is_none(), "{health}");
    let owner = login_cookie(&h).await;
    let page = body_text(
        get(
            &h,
            "/p/default/features/summary?tab=use",
            Some(&owner),
            false,
        )
        .await,
    )
    .await;
    assert!(!page.contains("What becomes of its AI answers"), "{page}");
}
