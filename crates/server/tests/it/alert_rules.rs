//! Alert rules over the API (#1139): a read token reads and never
//! changes, a write token acts alone and signs its change, a project's
//! token stays in its project, and a wrong rule is refused in words.

use super::*;

async fn call(
    h: &Harness,
    method: &str,
    uri: &str,
    token: &str,
    body: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let r = router(h.state.clone())
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let s = r.status();
    let b = axum::body::to_bytes(r.into_body(), 1 << 22).await.unwrap();
    (s, serde_json::from_slice(&b).unwrap_or_default())
}

async fn token(h: &Harness, scope: &str) -> String {
    let body = serde_json::json!({"scope": scope, "projects": ["default"], "label": "wiring"});
    let (s, v) = call(h, "POST", "/api/tokens", "adm_test", body).await;
    assert_eq!(s, StatusCode::OK);
    v["token"].as_str().unwrap().to_owned()
}

const RULES: &str = "/api/projects/default/alert-rules";

#[tokio::test]
async fn a_read_token_never_changes_a_rule_and_a_write_token_signs() {
    let h = harness();
    let (read, write) = (token(&h, "read").await, token(&h, "write").await);
    let rule = serde_json::json!({"measure": "events", "condition": "nothing",
        "window_minutes": 120, "reason": "quiet app"});
    let one = format!("{RULES}/silence");
    let (s, v) = call(&h, "PUT", &one, &write, rule.clone()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["by"].as_str().unwrap().contains("wiring"), "{v}");
    assert_eq!(v["words"], "No event for 2 h");
    for (method, uri) in [
        ("PUT", one.clone()),
        ("DELETE", format!("{one}?reason=x")),
        ("POST", format!("{one}/pause")),
        ("POST", format!("{one}/restore")),
    ] {
        let (s, _) = call(&h, method, &uri, &read, rule.clone()).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{method} {uri}");
    }
    let (s, v) = call(&h, "GET", RULES, &read, serde_json::Value::Null).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["rules"].as_array().unwrap().len(), 1);
    // The audit log has it too.
    let log = h.state.meta.audit_log(10).unwrap();
    assert!(format!("{log:?}").contains("rules.set"), "{log:?}");
}

#[tokio::test]
async fn a_change_is_undone_over_the_api_and_the_history_says_why() {
    let h = harness();
    let one = format!("{RULES}/errors");
    for (value, reason) in [(5, "first idea"), (8, "too noisy")] {
        let body =
            serde_json::json!({"measure": "error_sessions", "value": value, "reason": reason});
        let (s, v) = call(&h, "PUT", &one, "adm_test", body).await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
    let uri = "/api/projects/default/alert-rule-history?key=errors";
    let (_, v) = call(&h, "GET", uri, "adm_test", serde_json::Value::Null).await;
    assert_eq!(v["changes"][0]["reason"], "too noisy");
    assert_eq!(v["changes"][0]["moved"][0]["before"], 5.0);
    let undo = serde_json::json!({});
    let (s, v) = call(&h, "POST", &format!("{one}/restore"), "adm_test", undo).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["rule"]["value"], 5.0);
}

#[tokio::test]
async fn a_wrong_rule_is_refused_in_words() {
    let h = harness();
    for (key, body, word) in [
        (
            "a",
            serde_json::json!({"measure": "sql", "reason": "x"}),
            "sql",
        ),
        (
            "a",
            serde_json::json!({"measure": "events", "query": "SELECT 1", "reason": "x"}),
            "query",
        ),
        (
            "a",
            serde_json::json!({"condition": "nothing", "from_hour": 8, "to_hour": 19, "reason": "x"}),
            "tz",
        ),
        ("a", serde_json::json!({"condition": "nothing"}), "reason"),
        (
            "A%20B",
            serde_json::json!({"condition": "nothing", "reason": "x"}),
            "key",
        ),
    ] {
        let (s, v) = call(&h, "PUT", &format!("{RULES}/{key}"), "adm_test", body).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert!(v["message"].as_str().unwrap().contains(word), "{v}");
    }
    let (s, _) = call(
        &h,
        "GET",
        "/api/projects/nope/alert-rules",
        "adm_test",
        serde_json::Value::Null,
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn drafts_and_replays_are_read_and_a_read_token_dismisses_nothing() {
    let h = harness();
    let (read, write) = (token(&h, "read").await, token(&h, "write").await);
    let none = serde_json::Value::Null;
    let uri = "/api/projects/default/alert-rule-drafts?tz=Europe/Paris";
    let (s, v) = call(&h, "GET", uri, &read, none.clone()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let drafts = v["drafts"].as_array().unwrap();
    assert!(!drafts.is_empty());
    assert!(drafts.iter().all(|d| d["rule"]["value"].is_null()), "{v}");
    let replay = "/api/projects/default/alert-rule-replay?fields=";
    let fields = "%7B%22measure%22:%22events%22,%22value%22:5%7D";
    let (s, v) = call(&h, "GET", &format!("{replay}{fields}"), &read, none.clone()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["replay"]["read"], false, "no history: {v}");
    for wrong in ["%5B%5D", "%7B%22query%22:%22x%22%7D", &"a".repeat(5000)] {
        let (s, _) = call(&h, "GET", &format!("{replay}{wrong}"), &read, none.clone()).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let one = format!("{RULES}/errors/dismiss");
    let body = serde_json::json!({"reason": "no"});
    let (s, _) = call(&h, "POST", &one, &read, body.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = call(&h, "POST", &one, &write, body).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["state"], "dismissed");
}
