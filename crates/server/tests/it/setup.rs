//! Get started (#777): four steps from the first login to a wired app,
//! each ticked by what the server sees, and the agent's token page.

use super::*;

/// The number of steps done, as the card says it.
async fn done_of(h: &Harness, cookie: &str) -> String {
    let page = body_text(get(h, "/setup", Some(cookie), false).await).await;
    let at = page.find(" of 4 done").expect("the card counts its steps");
    page[at.saturating_sub(1)..at].to_owned()
}

#[tokio::test]
async fn get_started_ticks_each_step_from_what_the_server_sees() {
    let h = harness();
    let owner = login_cookie(&h).await;
    assert_eq!(done_of(&h, &owner).await, "0");

    // The agent's token: a write token for every project, shown once.
    let r = router(h.state.clone())
        .oneshot(
            Request::post("/setup/agent")
                .header("cookie", &owner)
                .header("origin", "http://localhost:8686")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("label=my+agent"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(r.headers()["cache-control"], "no-store");
    assert!(
        r.headers().get("refresh").is_none(),
        "a refresh would lose the token"
    );
    let page = body_text(r).await;
    let token: String = page
        .split("Bearer olt_")
        .nth(1)
        .map(|t| t.chars().take_while(char::is_ascii_alphanumeric).collect())
        .map(|t: String| format!("olt_{t}"))
        .unwrap();
    assert!(token.starts_with("olt_"), "{token}");
    assert!(page.contains("Wire an app to OpenLens at"));
    let tokens = h.state.meta.api_tokens().unwrap();
    assert_eq!(tokens.len(), 1);
    assert_eq!(
        (
            tokens[0].scope.as_str(),
            tokens[0].projects.is_none(),
            tokens[0].label.as_str()
        ),
        ("write", true, "my agent")
    );
    // While the token waits for its first call, the page refreshes itself
    // (#799); never while it shows the token.
    let waiting = get(&h, "/setup/agent", Some(&owner), false).await;
    assert_eq!(waiting.headers()["refresh"], "5");
    let again = body_text(waiting).await;
    assert!(
        !again.contains(&token),
        "a reload never shows the token again"
    );
    assert!(again.contains("Waiting for the agent"));

    // One call with it ticks step 2.
    let r = router(h.state.clone())
        .oneshot(
            Request::get("/api/projects")
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(done_of(&h, &owner).await, "1");
    // #799 point 3: the page reads the same `setup.status` as `onboarding`
    // and turns into the connected screen, without the token form, and
    // stops refreshing.
    let onboarding = api_setup(&h, &token).await;
    assert_eq!(onboarding["steps"][1]["done"], true, "{onboarding}");
    let connected = get(&h, "/setup/agent", Some(&owner), false).await;
    assert!(connected.headers().get("refresh").is_none());
    let again = body_text(connected).await;
    assert!(again.contains("my agent · last call"), "{again}");
    assert!(again.contains("Your coding agent is connected"), "{again}");
    assert!(!again.contains("action=\"/setup/agent\""), "{again}");
    // A project exists (`default`): the link follows its Setup progress
    // (#805); without one it is `/setup` (the ui test covers it).
    assert!(again.contains("href=\"/p/default/setup\""), "{again}");

    // A capture with the project's key ticks step 3 (the batch also
    // identifies a user with a role).
    let (status, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    assert_eq!(done_of(&h, &owner).await, "2");

    // A feature map and a release wire it.
    h.state
        .meta
        .save_feature_map(
            "default",
            "features:\n  - key: home\n    name: Home\n    entry: { routes: ['/'] }\n",
        )
        .unwrap();
    h.state
        .meta
        .record_deploy(
            "default",
            &openlens_meta::deploys::Deploy {
                environment: "production".into(),
                release: Some("v1".into()),
                commit: None,
                status: "succeeded".into(),
                at: 1_700_000_000,
                source: "plain".into(),
            },
            1_700_000_000,
        )
        .unwrap();
    // #864: a recorded deploy is optional; the SDK's release tag wires it.
    assert_eq!(done_of(&h, &owner).await, "2");
    h.state
        .meta
        .set_project_setting(
            "default",
            openlens_engine::commands::setup::RELEASE_SEEN,
            "1700000000 v1",
        )
        .unwrap();
    assert_eq!(done_of(&h, &owner).await, "3");

    // The board carries the compact line while the setup is not done.
    let board = body_text(get(&h, "/p/default", Some(&owner), false).await).await;
    assert!(
        board.contains("get-started-line"),
        "the board shows Get started"
    );

    // Viewers never see it.
    let viewer = invite(
        &h,
        serde_json::json!({"email": "v@example.com", "role": "viewer"}),
    )
    .await;
    assert_eq!(
        get(&h, "/setup/agent", Some(&viewer), false).await.status(),
        StatusCode::FORBIDDEN
    );
    // #860 C: a viewer's own Get started lists the projects shared with
    // them, never the instance's steps or the agent.
    let start = body_text(get(&h, "/setup", Some(&viewer), false).await).await;
    assert!(start.contains("Projects shared with you") && start.contains("/p/default"));
    assert!(!start.contains("href=\"/setup/agent\"") && !start.contains("Create a team member"));
    let board = body_text(get(&h, "/p/default", Some(&viewer), false).await).await;
    assert!(!board.contains("get-started-line"));
}

/// Before the first project, `/` is the card for the owner.
#[tokio::test]
async fn the_home_page_is_get_started_before_the_first_project() {
    let h = harness();
    h.state.meta.delete_project("default").ok();
    let owner = login_cookie(&h).await;
    let home = get(&h, "/", Some(&owner), false).await;
    assert_eq!(home.status(), StatusCode::OK);
    let page = body_text(home).await;
    assert!(page.contains("Get started") && page.contains("href=\"/setup/agent\""));
    // #841: before any project, the app step opens *Connect an app*.
    assert!(page.contains("href=\"/setup/app\""));
}

/// *Connect an app* (#841, step 3): the person names the app and its
/// addresses; the project is created with its app address and host
/// rules, the prompt names it, and "I sent it" shows on *Setup progress*.
#[tokio::test]
async fn connect_an_app_creates_the_project_with_its_addresses_then_hands_over() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let form = body_text(get(&h, "/setup/app", Some(&owner), false).await).await;
    assert!(form.contains("action=\"/setup/app\"") && form.contains("name=\"url1\""));
    // "Add an address" shows one more row and keeps what was typed.
    let (status, more) = post_form_body(
        &h,
        "/setup/app",
        &owner,
        "name=Shop&rows=2&url0=https%3A%2F%2Fshop.example.com&env0=production&more=1",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(more.contains("name=\"url2\"") && more.contains("value=\"https://shop.example.com\""));
    assert!(
        h.state
            .meta
            .projects()
            .unwrap()
            .iter()
            .all(|p| p.name != "Shop")
    );
    // No production address: refused, nothing created.
    let (status, _) = post_form_body(
        &h,
        "/setup/app",
        &owner,
        "name=Shop&rows=2&url0=https%3A%2F%2Fstaging.shop.example.com&env0=staging",
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let status = post_form(
        &h,
        "/setup/app",
        &owner,
        "name=Shop&rows=2&timezone=Europe%2FParis&url0=https%3A%2F%2Fshop.example.com%2Fhome&env0=production&url1=https%3A%2F%2Fstaging.shop.example.com&env1=staging",
    )
    .await;
    assert!(status.is_redirection(), "{status}");
    let p = h
        .state
        .meta
        .projects()
        .unwrap()
        .into_iter()
        .find(|p| p.name == "Shop")
        .unwrap();
    assert_eq!(
        h.state
            .meta
            .project_setting(&p.id, "app_url")
            .unwrap()
            .as_deref(),
        Some("https://shop.example.com")
    );
    let prompt = body_text(
        get(
            &h,
            &format!("/p/{}/setup/prompt", p.id),
            Some(&owner),
            false,
        )
        .await,
    )
    .await;
    assert!(prompt.contains(&format!("project `{}`", p.id)) && prompt.contains("no `init`"));
    assert!(
        prompt.contains("staging.shop.example.com (staging)"),
        "{prompt}"
    );
    let status = post_form(&h, &format!("/p/{}/setup/handed", p.id), &owner, "").await;
    assert!(status.is_redirection(), "{status}");
    let page = body_text(
        get(
            &h,
            &format!("/p/{}/setup?still=1", p.id),
            Some(&owner),
            false,
        )
        .await,
    )
    .await;
    assert!(page.contains("Prompt sent to the coding agent"), "{page}");
}

async fn call_with(h: &Harness, token: &str, client: Option<&str>) -> StatusCode {
    let mut req = Request::get("/api/projects").header("authorization", format!("Bearer {token}"));
    if let Some(c) = client {
        req = req.header("x-openlens-client", c);
    }
    router(h.state.clone())
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap()
        .status()
}

/// Which agent is connected (#778): the client a token was last used by,
/// written at most once a minute, and the admin token's own trace.
#[tokio::test]
async fn tokens_remember_the_client_that_used_them() {
    let h = harness();
    let (t, plain) = h
        .state
        .meta
        .create_api_token("write", None, "agent", openlens_meta::OWNER)
        .unwrap();
    let row = || {
        h.state
            .meta
            .api_tokens()
            .unwrap()
            .into_iter()
            .find(|x| x.id == t.id)
            .unwrap()
    };
    let client = "Claude Code/2.1 (openlens-cli/0.9.0)";
    assert_eq!(call_with(&h, &plain, Some(client)).await, StatusCode::OK);
    let first = row();
    assert_eq!(first.last_client.as_deref(), Some(client));
    // The same client within the minute: no new write.
    assert_eq!(call_with(&h, &plain, Some(client)).await, StatusCode::OK);
    assert_eq!(row().last_used, first.last_used);
    // Too long or not ASCII: ignored, the last client stays.
    let long = "x".repeat(300);
    assert_eq!(call_with(&h, &plain, Some(&long)).await, StatusCode::OK);
    assert_eq!(row().last_client.as_deref(), Some(client));
    let r = router(h.state.clone())
        .oneshot(
            Request::get("/api/projects")
                .header("authorization", format!("Bearer {plain}"))
                .header(
                    "x-openlens-client",
                    axum::http::HeaderValue::from_bytes("Clàude".as_bytes()).unwrap(),
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(row().last_client.as_deref(), Some(client));
    // Another client is written at once.
    assert_eq!(
        call_with(&h, &plain, Some("Cursor/1.0")).await,
        StatusCode::OK
    );
    assert_eq!(row().last_client.as_deref(), Some("Cursor/1.0"));

    // The admin token used by an agent: kept, and the card warns.
    assert_eq!(
        call_with(&h, "adm_test", Some(client)).await,
        StatusCode::OK
    );
    let meta = &h.state.meta;
    assert_eq!(
        meta.setting("admin_token_last_client").unwrap().as_deref(),
        Some(client)
    );
    assert!(meta.setting("admin_token_last_used").unwrap().is_some());
    let owner = login_cookie(&h).await;
    let card = body_text(get(&h, "/setup", Some(&owner), false).await).await;
    assert!(
        card.contains("An agent uses the admin token (Claude Code 2.1"),
        "{card}"
    );
    assert!(
        card.contains("Cursor 1.0"),
        "step 2 names the client: {card}"
    );
    let tokens = body_text(get(&h, "/settings/tokens", Some(&owner), false).await).await;
    assert!(tokens.contains("An agent uses the admin token") && tokens.contains("Cursor 1.0"));
}

async fn api_setup(h: &Harness, token: &str) -> serde_json::Value {
    let r = router(h.state.clone())
        .oneshot(
            Request::get("/api/setup")
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    serde_json::from_str(&body_text(r).await).unwrap()
}

/// Any token reads `setup.status`: whose account and tokens the instance
/// has is an admin of every project's to read.
#[tokio::test]
async fn a_token_does_not_read_whose_account_and_tokens_there_are() {
    let h = harness();
    let meta = &h.state.meta;
    let email = format!("ada{}example.com", '\u{40}');
    let ada = meta.upsert_user(&email, "admin", None).unwrap();
    meta.set_password_hash(&ada.id, "argon2-hash", 1).unwrap();
    let (_, write) = meta
        .create_api_token("write", None, "ada-laptop", openlens_meta::OWNER)
        .unwrap();
    let only = ["default".to_owned()];
    let (_, read) = meta
        .create_api_token("read", Some(&only), "bob-reads", openlens_meta::OWNER)
        .unwrap();
    for (token, client) in [("adm_test", Some("Wombat/2.1")), (write.as_str(), None)] {
        assert_eq!(call_with(&h, token, client).await, StatusCode::OK);
    }
    for token in [&write, &read] {
        let v = api_setup(&h, token).await;
        assert_eq!(v["steps"][0]["done"], true, "{v}");
        let said = v.to_string();
        for private in [email.as_str(), "ada-laptop", "bob-reads", "Wombat"] {
            assert!(!said.contains(private), "{private}: {said}");
        }
    }
    let v = api_setup(&h, "adm_test").await;
    assert_eq!(v["steps"][0]["detail"], email.as_str(), "{v}");
    assert!(v["admin_token_agent"].is_string(), "{v}");
}

/// The agent token an admin makes reaches the projects the admin does.
#[tokio::test]
async fn an_agent_s_token_reaches_the_projects_of_the_admin_who_makes_it() {
    let h = harness();
    let limited = invite(
        &h,
        serde_json::json!({"email": format!("lim{}example.com", '\u{40}'), "role": "admin", "projects": ["default"]}),
    )
    .await;
    let owner = login_cookie(&h).await;
    for (cookie, label) in [(&limited, "one"), (&owner, "all")] {
        let form = format!("label={label}");
        assert_eq!(
            post_form(&h, "/setup/agent", cookie, &form).await,
            StatusCode::OK
        );
    }
    let reach = |label: &str| {
        let all = h.state.meta.api_tokens().unwrap();
        all.into_iter().find(|t| t.label == label).unwrap().projects
    };
    assert_eq!(reach("one"), Some(vec!["default".to_owned()]));
    assert_eq!(reach("all"), None);
}

/// `onboarding` (#779): the same steps for the agent, the next one, and
/// what to propose, for the projects the token may see.
#[tokio::test]
async fn onboarding_says_what_is_next_and_what_to_propose() {
    let h = harness();
    let meta = &h.state.meta;
    meta.create_project("Shop", None).unwrap();
    let (_, read) = meta
        .create_api_token("read", None, "reader", openlens_meta::OWNER)
        .unwrap();
    let (_, one) = meta
        .create_api_token(
            "read",
            Some(&["shop".to_owned()]),
            "shop only",
            openlens_meta::OWNER,
        )
        .unwrap();
    let v = api_setup(&h, &read).await;
    assert_eq!(v["next"]["key"], "account", "{v}");
    assert_eq!(v["steps"][1]["done"], true, "this call used a token");
    assert_eq!(v["projects"].as_array().unwrap().len(), 2);
    let v = api_setup(&h, &one).await;
    let ids: Vec<&str> = v["projects"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["id"].as_str())
        .collect();
    assert_eq!(ids, ["shop"]);

    // Wire `default`: an account, events with a role, a map, a release.
    let pm = meta.upsert_user("pm@example.com", "admin", None).unwrap();
    meta.set_password_hash(&pm.id, "argon2-hash", 1).unwrap();
    let (status, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let v = api_setup(&h, &read).await;
    let next = &v["next"];
    assert_eq!(
        (
            next["key"].as_str(),
            next["project"].as_str(),
            next["tool"].as_str()
        ),
        (Some("map"), Some("default"), Some("push_feature_map")),
        "{v}"
    );
    meta.save_feature_map(
        "default",
        "features:\n  - key: home\n    name: Home\n    entry: { routes: ['/'] }\n",
    )
    .unwrap();
    meta.record_deploy(
        "default",
        &openlens_meta::deploys::Deploy {
            environment: "production".into(),
            release: Some("v1".into()),
            commit: None,
            status: "succeeded".into(),
            at: 1_700_000_000,
            source: "plain".into(),
        },
        1_700_000_000,
    )
    .unwrap();
    // #864: a recorded deploy does not tag the release; the SDK does.
    let v = api_setup(&h, &read).await;
    assert_eq!(v["next"]["key"], "release", "{v}");
    meta.set_project_setting(
        "default",
        openlens_engine::commands::setup::RELEASE_SEEN,
        "1700000000 v1",
    )
    .unwrap();
    let keys = |v: &serde_json::Value| -> Vec<String> {
        v["suggestions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|s| s["key"].as_str().map(str::to_owned))
            .collect()
    };
    let v = api_setup(&h, &read).await;
    assert!(v["next"].is_null(), "{v}");
    let before = keys(&v);
    // #1142: a wired project gets the rules step as a suggestion, with the
    // questions to ask, until its owner decided.
    assert_eq!(before.first().map(String::as_str), Some("rules"), "{v}");
    let ask = v["suggestions"][0]["why"].as_str().unwrap();
    assert!(
        ask.contains("After how long is silence a problem?"),
        "{ask}"
    );
    assert!(
        v["steps"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["done"] == true)
    );
    assert!(before.contains(&"flags".to_owned()) && !before.contains(&"release_step".to_owned()));
    let alerts = v["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "alerts")
        .unwrap();
    assert_eq!(alerts["needs_operator"], true);
    meta.save_flag(
        "default",
        "new-checkout",
        r#"{"key":"new-checkout","enabled":true}"#,
    )
    .unwrap();
    assert!(!keys(&api_setup(&h, &read).await).contains(&"flags".to_owned()));
    let decline = Request::builder()
        .method("PUT")
        .uri("/api/projects/default/alert-rules-declined")
        .header("authorization", "Bearer adm_test")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"reason": "a side project"}"#))
        .unwrap();
    let r = router(h.state.clone()).oneshot(decline).await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let v = api_setup(&h, &read).await;
    assert!(!keys(&v).contains(&"rules".to_owned()), "not asked again");
    let project = v["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "default")
        .unwrap();
    let steps = project["steps"].as_array().unwrap();
    let step = steps.iter().find(|s| s["key"] == "rules").unwrap();
    assert_eq!(step["done"], true, "{step}");
    let size = api_setup(&h, &read).await.to_string().len();
    assert!(size < 8_000, "{size} bytes");
}

/// *Setup progress* (#799): the project's one checklist with who does
/// each step, the app address form while it is empty, a refresh while
/// the agent's steps are left but never while the form waits for the
/// person (#842: it wiped what they typed); the settings card and
/// `onboarding` lead there.
#[tokio::test]
async fn setup_progress_shows_the_checklist_and_takes_the_app_address() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let page = body_text(get(&h, "/p/default/setup", Some(&owner), false).await).await;
    assert!(page.contains("Feature map pushed") && page.contains("Your coding agent"));
    assert!(
        !page.contains("http-equiv=\"refresh\""),
        "the app address form waits for the person (#842)"
    );
    assert!(page.contains("action=\"/p/default/setup/app-url\""));
    let status = post_form(
        &h,
        "/p/default/setup/app-url",
        &owner,
        "app_url=https%3A%2F%2Fshop.example.com%2Fhome",
    )
    .await;
    assert!(status.is_redirection(), "{status}");
    assert_eq!(
        h.state
            .meta
            .project_setting("default", "app_url")
            .unwrap()
            .as_deref(),
        Some("https://shop.example.com")
    );
    let page = body_text(get(&h, "/p/default/setup", Some(&owner), false).await).await;
    assert!(
        page.contains("http-equiv=\"refresh\""),
        "the form is gone and the agent's steps are left"
    );
    let page = body_text(get(&h, "/p/default/setup?still=1", Some(&owner), false).await).await;
    assert!(!page.contains("/setup/app-url") && page.contains("https://shop.example.com"));
    assert!(!page.contains("http-equiv"), "still=1 stops the refresh");

    let settings = body_text(get(&h, "/p/default/settings", Some(&owner), false).await).await;
    assert!(settings.contains("href=\"/p/default/setup\""));
    assert!(settings.contains("/p/default/setup#step-source_maps"));

    let (_, token) = h
        .state
        .meta
        .create_api_token("read", None, "reader", openlens_meta::OWNER)
        .unwrap();
    let v = api_setup(&h, &token).await;
    let watch = v["watch_url"].as_str().unwrap_or_default();
    assert!(
        watch.starts_with("http") && watch.ends_with("/p/default/setup"),
        "{v}"
    );
    let steps = v["projects"][0]["steps"].as_array().unwrap();
    assert!(
        steps
            .iter()
            .any(|s| s["key"] == "map" && s["by"] == "agent" && s["required"] == true),
        "{v}"
    );
}

async fn bearer(
    h: &Harness,
    method: &str,
    uri: &str,
    token: &str,
    body: Option<serde_json::Value>,
) -> (StatusCode, serde_json::Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"));
    if body.is_some() {
        req = req.header("content-type", "application/json");
    }
    let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
    let r = router(h.state.clone())
        .oneshot(req.body(body).unwrap())
        .await
        .unwrap();
    let status = r.status();
    let v = serde_json::from_str(&body_text(r).await).unwrap_or_default();
    (status, v)
}

/// What the agent did (#805): its writes with a token, worded by the
/// server, and its status lines, in order; a note with HTML is shown as
/// text, a 500-character one is refused, and the 21st drops the oldest.
#[tokio::test]
async fn setup_progress_shows_what_the_agent_did_and_its_status_line() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let (_, token) = h
        .state
        .meta
        .create_api_token("write", None, "agent", openlens_meta::OWNER)
        .unwrap();
    let new = serde_json::json!({ "name": "Shop" });
    let (status, made) = bearer(&h, "POST", "/api/projects", &token, Some(new)).await;
    assert!(status.is_success(), "{status} {made}");
    let id = made["id"].as_str().unwrap().to_owned();
    let note = format!("/api/projects/{id}/setup/note");
    let long = serde_json::json!({ "text": "x".repeat(500) });
    let (status, _) = bearer(&h, "POST", &note, &token, Some(long)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let html = serde_json::json!({ "text": "adding <b>identify()</b> to src/auth.ts" });
    let (status, saved) = bearer(&h, "POST", &note, &token, Some(html)).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert!(saved["watch_url"].as_str().unwrap().ends_with("/setup"));

    let uri = format!("/api/projects/{id}/setup/activity");
    let (status, a) = bearer(&h, "GET", &uri, &token, None).await;
    assert_eq!(status, StatusCode::OK);
    let texts: Vec<&str> = a["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["text"].as_str())
        .collect();
    let created = texts.iter().position(|t| *t == "Created the project");
    let said = texts.iter().position(|t| t.contains("identify()"));
    assert!(
        created.is_some() && said.is_some() && created <= said,
        "{a}"
    );
    assert_eq!(a["now"]["state"], "working", "{a}");
    assert_eq!(a["refresh"], true);

    // The address set, nothing on the page waits for typing (#842).
    let saved = post_form(
        &h,
        &format!("/p/{id}/setup/app-url"),
        &owner,
        "app_url=https%3A%2F%2Fshop.example.com",
    )
    .await;
    assert!(saved.is_redirection(), "{saved}");
    let page = body_text(get(&h, &format!("/p/{id}/setup"), Some(&owner), false).await).await;
    assert!(page.contains("What your agent did") && page.contains("Your agent is working"));
    assert!(page.contains("&lt;b&gt;identify()") && !page.contains("<b>identify()"));
    assert!(page.contains("http-equiv=\"refresh\""));

    for i in 0..20 {
        let body = serde_json::json!({ "text": format!("step {i}") });
        let (status, _) = bearer(&h, "POST", &note, &token, Some(body)).await;
        assert_eq!(status, StatusCode::OK);
    }
    let kept = h.state.meta.setup_notes(&id).unwrap();
    assert!(kept.iter().all(|(_, t)| !t.contains("identify()")));
}

/// A release the SDK sends in its events wires the app (#834), with no
/// deploy recorded (optional since #864); without it the app stays
/// unwired.
#[tokio::test]
async fn a_release_seen_in_events_wires_the_app_without_a_deploy() {
    let h = harness();
    let meta = &h.state.meta;
    let (_, read) = meta
        .create_api_token("read", None, "reader", openlens_meta::OWNER)
        .unwrap();
    let release_done = |v: &serde_json::Value| -> bool {
        v["projects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == "default")
            .unwrap()["steps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["key"] == "release")
            .unwrap()["done"]
            .as_bool()
            .unwrap()
    };

    // Events with a role and a feature map, no release yet.
    let (status, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    meta.save_feature_map(
        "default",
        "features:\n  - key: home\n    name: Home\n    entry: { routes: ['/'] }\n",
    )
    .unwrap();
    let v = api_setup(&h, &read).await;
    assert!(!release_done(&v), "{v}");
    assert_eq!(v["steps"][3]["done"], false, "{v}");

    // An event carrying its release, and no deploy recorded.
    let body = serde_json::json!({
        "key": h.key,
        "batch": [{"event": "$pageview", "distinct_id": "u1",
                   "properties": {"$pathname": "/", "$release": "v2"}}]
    })
    .to_string()
    .into_bytes();
    let (status, _) = post(&h, "/capture", body, false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    assert!(meta.deploys("default", 0).unwrap().is_empty());
    let v = api_setup(&h, &read).await;
    assert!(release_done(&v), "{v}");
    assert_eq!(v["steps"][3]["done"], true, "{v}");
    let seen = meta
        .project_setting("default", openlens_engine::commands::setup::RELEASE_SEEN)
        .unwrap()
        .unwrap();
    assert!(seen.ends_with(" v2"), "{seen}");
}
