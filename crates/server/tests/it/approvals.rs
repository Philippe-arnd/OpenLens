//! Approval requests (#804, D-130): an agent files a prepared command, a
//! person approves it in one click on *Setup progress*.

use super::environments::{capture, page, seeded, stored};
use super::team::api_as;
use super::*;

const LIST: &str = "/api/projects/default/approvals";

async fn write_token(h: &Harness) -> String {
    let (s, v) = api_as(
        h,
        "POST",
        "/api/tokens",
        "adm_test",
        r#"{"scope":"write","label":"wiring agent"}"#,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["token"].as_str().unwrap().to_owned()
}

fn rule(host: &str, env: &str) -> String {
    serde_json::json!({
        "command": "environments.rule",
        "input": { "host": host, "env": env },
        "why": "<b>Its</b> events count as production",
    })
    .to_string()
}

async fn pending(h: &Harness) -> Vec<serde_json::Value> {
    let (s, v) = api_as(h, "GET", LIST, "adm_test", "").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["requests"].as_array().cloned().unwrap_or_default()
}

#[tokio::test]
async fn a_write_token_files_a_host_rule_and_an_admin_approves_it() {
    let h = harness();
    capture(&h, vec![]).await;
    seeded(&h).await;
    capture(&h, vec![page("kanban.example.com", 1, None)]).await;
    openlens_server::flush_now(&h.state).unwrap();
    assert_eq!(stored(&h).await["kanban.example.com"], ["unknown"]);

    let token = write_token(&h).await;
    let (s, v) = api_as(
        &h,
        "POST",
        LIST,
        &token,
        &rule("kanban.example.com", "production"),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let id = v["request"]["id"].as_str().unwrap().to_owned();
    let said = v["request"]["description"].as_str().unwrap().to_owned();
    assert!(
        said.contains("kanban.example.com") && said.contains("production"),
        "{said}"
    );
    assert!(
        v["approve_at"]
            .as_str()
            .unwrap()
            .ends_with("/p/default/setup")
    );

    // A viewer neither sees nor decides it; the token cannot decide it.
    let viewer = invite(
        &h,
        serde_json::json!({"email": "[EMAIL_REDACTED]", "role": "viewer", "projects": ["default"]}),
    )
    .await;
    let seen = body_text(get(&h, "/p/default/setup", Some(&viewer), false).await).await;
    assert!(!seen.contains("kanban.example.com as production"));
    let approve = format!("/p/default/setup/approvals/{id}/approve");
    assert_eq!(
        post_form(&h, &approve, &viewer, "").await,
        StatusCode::FORBIDDEN
    );
    let (s, _) = api_as(&h, "POST", &approve, &token, "").await;
    assert!(!s.is_success());
    assert_eq!(pending(&h).await.len(), 1);

    // The admin sees the sentence and the agent's reason, escaped.
    let admin = login_cookie(&h).await;
    let page_html = body_text(get(&h, "/p/default/setup", Some(&admin), false).await).await;
    assert!(page_html.contains(&said));
    assert!(page_html.contains("&lt;b&gt;Its&lt;/b&gt;") && !page_html.contains("<b>Its</b>"));
    assert_eq!(
        post_form(&h, &approve, &admin, "").await,
        StatusCode::SEE_OTHER
    );

    // The rule exists and the past events moved; the audit names both.
    assert_eq!(stored(&h).await["kanban.example.com"], ["production"]);
    assert!(pending(&h).await.is_empty());
    let log = h.state.meta.audit_log(20).unwrap();
    let entry = log
        .iter()
        .find(|e| e.3 == "approval.approve")
        .expect("the approval is audited");
    assert!(
        !entry.1.contains("token"),
        "the person is the actor: {entry:?}"
    );
    assert!(
        entry.4.contains("wiring agent"),
        "the token is in the detail: {entry:?}"
    );
    // Run at most once.
    assert_eq!(
        post_form(&h, &approve, &admin, "").await,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn requests_off_the_list_invalid_or_with_a_secret_are_refused() {
    let h = harness();
    let token = write_token(&h).await;
    for body in [
        serde_json::json!({"command": "tokens.create", "input": {"scope": "admin"}}),
        serde_json::json!({"command": "environments.rule", "input": {"host": "not a host", "env": "production"}}),
        serde_json::json!({"command": "environments.rule", "input": {"host": "spam.example.com", "env": "ignore"}}),
        serde_json::json!({"command": "alert_channels.add", "input": {"target": "https://hooks.example.com/x", "key": "s3cret"}}),
        serde_json::json!({"command": "status_page.set", "input": {"enabled": true}}),
        serde_json::json!({"command": "announcements.send", "input": {"send": true}, "why": "x".repeat(301)}),
    ] {
        let (s, v) = api_as(&h, "POST", LIST, &token, &body.to_string()).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{body}: {v}");
    }
    assert!(pending(&h).await.is_empty());
    // A read token may list them, not file them.
    let (s, v) = api_as(
        &h,
        "POST",
        "/api/tokens",
        "adm_test",
        r#"{"scope":"read","label":"reader"}"#,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let read = v["token"].as_str().unwrap().to_owned();
    assert_eq!(api_as(&h, "GET", LIST, &read, "").await.0, StatusCode::OK);
    let (s, _) = api_as(
        &h,
        "POST",
        LIST,
        &read,
        &rule("a.example.com", "production"),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn requests_are_bounded_replaced_and_expire() {
    let h = harness();
    let token = write_token(&h).await;
    for i in 0..20 {
        let (s, v) = api_as(
            &h,
            "POST",
            LIST,
            &token,
            &rule(&format!("h{i}.example.com"), "staging"),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
    // The 21st is refused; a newer one for the same host replaces the older.
    let (s, _) = api_as(
        &h,
        "POST",
        LIST,
        &token,
        &rule("h20.example.com", "staging"),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, v) = api_as(
        &h,
        "POST",
        LIST,
        &token,
        &rule("h3.example.com", "production"),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["replaced"], true);
    assert_eq!(pending(&h).await.len(), 20);

    // A request older than 7 days is gone.
    let meta = &h.state.meta;
    let raw = meta
        .project_setting("default", "approvals")
        .unwrap()
        .unwrap();
    let mut list: Vec<serde_json::Value> = serde_json::from_str(&raw).unwrap();
    list[0]["expires_at"] = (chrono::Utc::now().timestamp() - 1).into();
    meta.set_project_setting(
        "default",
        "approvals",
        &serde_json::to_string(&list).unwrap(),
    )
    .unwrap();
    assert_eq!(pending(&h).await.len(), 19);

    // Declining changes nothing and is audited.
    let id = pending(&h).await[0]["id"].as_str().unwrap().to_owned();
    let admin = login_cookie(&h).await;
    let decline = format!("/p/default/setup/approvals/{id}/decline");
    assert_eq!(
        post_form(&h, &decline, &admin, "").await,
        StatusCode::SEE_OTHER
    );
    assert_eq!(pending(&h).await.len(), 18);
    assert!(
        h.state
            .meta
            .audit_log(50)
            .unwrap()
            .iter()
            .any(|e| e.3 == "approval.decline")
    );
    // `onboarding` lists the requests still waiting.
    let (s, v) = api_as(&h, "GET", "/api/setup", "adm_test", "").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["waiting_on_human"].as_array().map(Vec::len), Some(18));
}
