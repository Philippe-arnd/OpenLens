//! Approval requests (#804, D-130): an agent files a prepared command, an
//! instance admin approves it in one click on *Setup progress*.

use super::team::api_as;
use super::*;

const LIST: &str = "/api/projects/default/approvals";

async fn token(h: &Harness, scope: &str, label: &str) -> String {
    let body = serde_json::json!({"scope": scope, "label": label}).to_string();
    let (s, v) = api_as(h, "POST", "/api/tokens", "adm_test", &body).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["token"].as_str().unwrap().to_owned()
}

async fn write_token(h: &Harness) -> String {
    token(h, "write", "wiring agent").await
}

/// A request to publish the project's status page at `/status/{slug}`.
fn status_page(slug: &str) -> String {
    serde_json::json!({
        "command": "status_page.set",
        "input": { "slug": slug, "enabled": true },
        "why": "<b>Your</b> users see when the app is down",
    })
    .to_string()
}

/// A request to add the ntfy topic `topic` as an alert channel.
fn channel(topic: &str) -> String {
    serde_json::json!({
        "command": "alert_channels.add",
        "input": { "target": topic, "kind": "ntfy" },
    })
    .to_string()
}

async fn pending(h: &Harness) -> Vec<serde_json::Value> {
    let (s, v) = api_as(h, "GET", LIST, "adm_test", "").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["requests"].as_array().cloned().unwrap_or_default()
}

fn page_on(h: &Harness) -> bool {
    openlens_engine::commands::status_page::load(&h.state.meta, "default")
        .unwrap()
        .enabled
}

#[tokio::test]
async fn a_write_token_files_a_status_page_and_an_instance_admin_approves_it() {
    let h = harness();
    let token = write_token(&h).await;
    let (s, v) = api_as(&h, "POST", LIST, &token, &status_page("shop-status")).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let id = v["request"]["id"].as_str().unwrap().to_owned();
    let said = v["request"]["description"].as_str().unwrap().to_owned();
    assert!(said.contains("/status/shop-status"), "{said}");
    assert!(
        v["approve_at"]
            .as_str()
            .unwrap()
            .ends_with("/p/default/setup")
    );
    assert!(!page_on(&h), "nothing runs before a person approves");

    // A viewer and an admin of this project only neither see nor decide
    // it; the token cannot decide it.
    let viewer = invite(
        &h,
        serde_json::json!({"email": "viewer@example.com", "role": "viewer", "projects": ["default"]}),
    )
    .await;
    let limited = invite(
        &h,
        serde_json::json!({"email": "a@example.com", "role": "admin", "projects": ["default"]}),
    )
    .await;
    let approve = format!("/p/default/setup/approvals/{id}/approve");
    for who in [&viewer, &limited] {
        let seen = body_text(get(&h, "/p/default/setup", Some(who), false).await).await;
        assert!(!seen.contains(&said) && !seen.contains("Waiting for your approval"));
        assert_eq!(
            post_form(&h, &approve, who, "").await,
            StatusCode::FORBIDDEN
        );
    }
    let (s, _) = api_as(&h, "POST", &approve, &token, "").await;
    assert!(!s.is_success());
    assert_eq!(pending(&h).await.len(), 1);

    // The instance admin sees the sentence and the agent's reason, escaped.
    let admin = login_cookie(&h).await;
    let page_html = body_text(get(&h, "/p/default/setup", Some(&admin), false).await).await;
    assert!(page_html.contains(&said));
    assert!(page_html.contains("&lt;b&gt;Your&lt;/b&gt;") && !page_html.contains("<b>Your</b>"));
    assert_eq!(
        post_form(&h, &approve, &admin, "").await,
        StatusCode::SEE_OTHER
    );

    // The page is on; the audit names both the person and the token.
    assert!(page_on(&h));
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
    let write = write_token(&h).await;
    for body in [
        serde_json::json!({"command": "tokens.create", "input": {"scope": "admin"}}),
        // Off the list since the owner's decision on #804.
        serde_json::json!({"command": "environments.rule", "input": {"host": "kanban.example.com", "env": "production"}}),
        serde_json::json!({"command": "environments.allow", "input": {"hosts": ["kanban.example.com"]}}),
        serde_json::json!({"command": "alerts.set", "input": {"settings": {}}}),
        serde_json::json!({"command": "maintenance.schedule", "input": {"minutes": 30, "text": "Upgrade"}}),
        serde_json::json!({"command": "alert_channels.add", "input": {"target": "https://hooks.example.com/x", "key": "s3cret"}}),
        serde_json::json!({"command": "alert_channels.add", "input": {"target": "https://hooks.example.com/x", "headers": [{"name": "Authorization", "value": "Bearer x"}]}}),
        serde_json::json!({"command": "alert_channels.add", "input": {"target": "not a topic", "kind": "ntfy"}}),
        serde_json::json!({"command": "status_page.set", "input": {"enabled": true}}),
        serde_json::json!({"command": "announcements.send", "input": {"send": true}, "why": "x".repeat(301)}),
    ] {
        let (s, v) = api_as(&h, "POST", LIST, &write, &body.to_string()).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{body}: {v}");
    }
    assert!(pending(&h).await.is_empty());

    // Listing is an instance admin's: a `write` or `read` token, or an
    // `admin` token limited to some projects, is refused.
    let read = token(&h, "read", "reader").await;
    assert_eq!(
        api_as(&h, "GET", LIST, &write, "").await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        api_as(&h, "GET", LIST, &read, "").await.0,
        StatusCode::FORBIDDEN
    );
    let body =
        serde_json::json!({"scope": "admin", "label": "one project", "projects": ["default"]})
            .to_string();
    let (s, v) = api_as(&h, "POST", "/api/tokens", "adm_test", &body).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let limited = v["token"].as_str().unwrap().to_owned();
    assert_eq!(
        api_as(&h, "GET", LIST, &limited, "").await.0,
        StatusCode::FORBIDDEN
    );
    // A read token may not file one either.
    let (s, _) = api_as(&h, "POST", LIST, &read, &channel("alerts-team")).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn requests_are_bounded_replaced_and_expire() {
    let h = harness();
    let token = write_token(&h).await;
    for i in 0..20 {
        let (s, v) = api_as(&h, "POST", LIST, &token, &channel(&format!("alerts-{i}"))).await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
    // The 21st is refused; a newer one for the same target replaces the
    // older.
    let (s, _) = api_as(&h, "POST", LIST, &token, &channel("alerts-20")).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, v) = api_as(&h, "POST", LIST, &token, &channel("alerts-3")).await;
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

/// Every project shares the GitHub token (D-254): the repository it is
/// used on is an instance admin's to set, directly or by approving.
#[tokio::test]
async fn only_an_instance_admin_sets_the_github_repository() {
    const TARGET: &str = "/api/projects/default/tickets/target";
    let h = harness();
    let linked = |h: &Harness| {
        h.state
            .meta
            .project_setting("default", "tickets_repo")
            .unwrap()
            .unwrap_or_default()
    };
    let write = write_token(&h).await;
    let body =
        serde_json::json!({"scope": "admin", "label": "one project", "projects": ["default"]})
            .to_string();
    let (s, v) = api_as(&h, "POST", "/api/tokens", "adm_test", &body).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let limited = v["token"].as_str().unwrap().to_owned();
    let repo = serde_json::json!({"repo": "acme/app"});
    for token in [&write, &limited] {
        let (s, v) = api_as(&h, "PUT", TARGET, token, &repo.to_string()).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{v}");
        let said = v["message"].as_str().unwrap();
        assert!(
            said.contains("instance admin") && said.contains("request_approval"),
            "{said}"
        );
    }
    let project_admin = invite(
        &h,
        serde_json::json!({"email": "limited\u{40}example.com", "role": "admin", "projects": ["default"]}),
    )
    .await;
    let form = "/p/default/tickets/target";
    assert_eq!(
        post_form(&h, form, &project_admin, "repo=acme%2Fapp").await,
        StatusCode::FORBIDDEN
    );
    let page = get(
        &h,
        "/p/default/settings/install",
        Some(&project_admin),
        false,
    )
    .await;
    let page = body_text(page).await;
    assert!(
        page.contains("Not connected") && !page.contains(form),
        "{page}"
    );
    assert_eq!(linked(&h), "");

    // An agent files it; the token stays a person's, and so does the click.
    let ask = |input: serde_json::Value| {
        serde_json::json!({"command": "tickets.target", "input": input}).to_string()
    };
    for bad in [
        serde_json::json!({"repo": "acme/.."}),
        serde_json::json!({"repo": "acme/app", "token": "ghp_x"}),
    ] {
        let (s, v) = api_as(&h, "POST", LIST, &write, &ask(bad)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    }
    let (s, v) = api_as(&h, "POST", LIST, &write, &ask(repo)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let said = v["request"]["description"].as_str().unwrap();
    assert!(said.contains("acme/app"), "{said}");
    assert_eq!(linked(&h), "");
    let id = v["request"]["id"].as_str().unwrap();
    let admin = login_cookie(&h).await;
    let approve = format!("/p/default/setup/approvals/{id}/approve");
    assert_eq!(
        post_form(&h, &approve, &admin, "").await,
        StatusCode::SEE_OTHER
    );
    assert_eq!(linked(&h), "acme/app");

    // The admin token sets it directly.
    let other = serde_json::json!({"repo": "acme/other"}).to_string();
    let (s, v) = api_as(&h, "PUT", TARGET, "adm_test", &other).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(linked(&h), "acme/other");
}
