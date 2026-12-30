//! Product memory (#1092, D-235) over MCP, the API and the dashboard.

use openlens_meta::findings::{FindingSubject, FindingVersion};
use openlens_meta::product_memory::PredictionRow;

use super::agent_views::over_mcp;
use super::team::api_as;
use super::*;

/// A shipped ticket, an agent's prediction on it, and what was concluded.
fn tried(h: &Harness) {
    let meta = &h.state.meta;
    // Closed on the day of the prediction: a later one would not be scored.
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let ticket = serde_json::json!([{"fp": "t1", "kind": "error", "subject": "abc",
        "title": "Fix the empty cart", "created": "2026-01-01", "closed": today,
        "shipped_in": format!("1.2|{today}")}]);
    meta.set_project_setting("default", "tickets", &ticket.to_string())
        .unwrap();
    let now = chrono::Utc::now().timestamp();
    let predicted = PredictionRow {
        fp: "t1".into(),
        author: "agent".into(),
        attempt: 0,
        at: now,
        direction: "improve".into(),
        size: None,
        confidence: 0.7,
    };
    assert!(meta.add_prediction("default", &predicted).unwrap());
    meta.record_finding(
        "default",
        FindingSubject {
            kind: "ticket",
            subject: "t1",
            environment: "production",
            alone: true,
        },
        &FindingVersion {
            at: now,
            author: "weekly review".into(),
            json: r#"{"conclusion":"no_change","reason":"Carts stay empty."}"#.into(),
        },
    )
    .unwrap();
}

#[tokio::test]
async fn a_ticket_shows_its_prediction_next_to_its_conclusion() {
    let h = harness();
    tried(&h);
    let admin = login_cookie(&h).await;
    let page = body_text(get(&h, "/p/default/actions/t1", Some(&admin), false).await).await;
    assert!(page.contains("An agent predicted, 70% sure"), "{page}");
    assert!(page.contains("(wrong)") && page.contains("Carts stay empty."));
    // How many were right, and no score on screen; no person predicted.
    let past = "/p/default/actions/history";
    let past = body_text(get(&h, past, Some(&admin), false).await).await;
    assert!(past.contains("<strong>0 were right</strong>"), "{past}");
    assert!(past.contains("No prediction of a person is checked yet."));
    assert!(!past.contains("0.49"), "{past}");

    let (_, token) = h
        .state
        .meta
        .create_api_token("read", None, "agent", openlens_meta::OWNER)
        .unwrap();
    let v = over_mcp(
        &h,
        &token,
        "learnings",
        serde_json::json!({"search": "cart"}),
    )
    .await;
    assert_eq!(
        v["tried"][0]["conclusion"]["conclusion"], "no_change",
        "{v}"
    );
    assert_eq!(v["tried"][0]["predictions"][0]["happened"], false, "{v}");
    let long = format!("/api/projects/default/learnings?search={}", "x".repeat(101));
    let (s, _) = api_as(&h, "GET", &long, &token, "").await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn a_read_token_adds_no_prediction() {
    let h = harness();
    let uri = "/api/projects/default/next-actions/nope/propose";
    let body = r#"{"note":"n","prediction":{"direction":"improve","confidence":0.7}}"#;
    for (scope, refused) in [("read", true), ("write", false)] {
        let (_, token) = h
            .state
            .meta
            .create_api_token(scope, None, "agent", openlens_meta::OWNER)
            .unwrap();
        let (s, v) = api_as(&h, "POST", uri, &token, body).await;
        assert_eq!(s == StatusCode::FORBIDDEN, refused, "{scope}: {s} {v}");
    }
}
