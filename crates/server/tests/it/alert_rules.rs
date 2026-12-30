//! Alert rules over the API (#1139): a read token reads and never
//! changes, a write token acts alone and signs its change, a project's
//! token stays in its project, and a wrong rule is refused in words.

use super::*;

pub(crate) async fn call(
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

const PAGE: &str = "/p/default/rules";

#[tokio::test]
async fn the_page_changes_rules_with_the_same_commands_as_the_agent() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let html = body_text(get(&h, PAGE, Some(&owner), false).await).await;
    assert!(html.contains("No rule watches this project"), "{html}");
    assert!(html.contains("a certificate expires"));
    let form = "key=silence&measure=events&condition=nothing&window_minutes=120&against=week\
                &from_hour=8&to_hour=19&tz=Europe%2FParis&day_mon=1&day_tue=1&day_wed=1&day_thu=1\
                &day_fri=1&min_sample=0&wait_minutes=0&reason=office+hours&state=active";
    let s = post_form(&h, PAGE, &owner, form).await;
    assert!(s.is_redirection(), "{s}");
    let none = serde_json::Value::Null;
    let (_, v) = call(&h, "GET", RULES, "adm_test", none.clone()).await;
    assert_eq!(
        v["rules"][0]["words"],
        "No event for 2 h, Mon to Fri, 8 to 19 (Europe/Paris)"
    );
    let html = body_text(get(&h, PAGE, Some(&owner), false).await).await;
    for part in ["Mon to Fri, 8 to 19", "office hours", "Never fired"] {
        assert!(html.contains(part), "{part}");
    }
    // The same name again is refused, and what was typed stays.
    let (s, html) = post_form_body(&h, PAGE, &owner, form).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(html.contains("already has this short name") && html.contains("office hours"));
    // Trying a value stores nothing.
    let uri =
        format!("{PAGE}/edit?try=1&known=1&key=silence&measure=events&value=3&window_minutes=60");
    let html = body_text(get(&h, &uri, Some(&owner), false).await).await;
    assert!(html.contains("On the last weeks"), "{html}");
    for (action, body, state) in [
        ("pause", "reason=migration&minutes=60", Some("paused")),
        ("resume", "", Some("active")),
        ("remove", "reason=noise", None),
        ("restore", "", Some("active")),
    ] {
        let uri = format!("{PAGE}/silence/{action}");
        let s = post_form(&h, &uri, &owner, body).await;
        assert!(s.is_redirection(), "{action}: {s}");
        let (_, v) = call(&h, "GET", RULES, "adm_test", none.clone()).await;
        assert_eq!(v["rules"][0]["state"].as_str(), state, "{action}");
    }
    // A change that cannot be read is not the latest one.
    let undo = format!("{PAGE}/silence/restore");
    let (s, html) = post_form_body(&h, &undo, &owner, "change=last").await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(html.contains("There is no such change"), "{html}");
    // Nor is a name free when the rules cannot be read.
    h.state.meta.lose_table_for_tests("alert_rules").unwrap();
    let (s, html) = post_form_body(&h, PAGE, &owner, form).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(html.contains("so nothing was saved"), "{html}");
    h.state.meta.find_table_for_tests("alert_rules").unwrap();
    // A viewer reads the rules and changes none.
    let who = serde_json::json!({"email": format!("reader{}example.org", '@'), "role": "viewer", "projects": ["default"]});
    let viewer = invite(&h, who).await;
    let html = body_text(get(&h, PAGE, Some(&viewer), false).await).await;
    assert!(html.contains("Mon to Fri, 8 to 19") && !html.contains("/rules/silence/remove"));
    let s = post_form(&h, &format!("{PAGE}/silence/remove"), &viewer, "reason=x").await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

/// The dialog (#1378) sends back everything a rule holds: saved as it
/// opened, nothing is lost. One choice of when to watch replaces the days
/// and the hours, a rule without a name gets a free one, and a refused limit
/// comes back as typed.
#[tokio::test]
async fn the_dialog_of_a_rule_loses_nothing_and_says_what_it_refuses() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let none = serde_json::Value::Null;
    let body = serde_json::json!({"measure": "error_sessions", "condition": "above", "value": 4.5,
        "window_minutes": 180, "min_sample": 40, "wait_minutes": 15, "from_hour": 22, "to_hour": 6,
        "days": ["sat", "sun"], "tz": "Europe/Paris", "urgent": true, "reason": "nights"});
    let (s, before) = call(&h, "PUT", &format!("{RULES}/errors"), "adm_test", body).await;
    assert_eq!(s, StatusCode::OK, "{before}");
    let html =
        body_text(get(&h, &format!("{PAGE}/edit?key=errors"), Some(&owner), false).await).await;
    let dialog = &html[html.find("id=\"rule-form\"").unwrap()..];
    let dialog = &dialog[..dialog.find("</dialog>").unwrap()];
    for part in [
        "name=\"watched\" value=\"own\"",
        "name=\"day_sat\" value=\"1\" checked",
        "name=\"day_sun\" value=\"1\" checked",
        "name=\"min_sample\" min=\"0\" max=\"1000000\" value=\"40\"",
        "name=\"wait_minutes\" min=\"0\" max=\"1440\" value=\"15\"",
        "value=\"22\" selected",
        "value=\"6\" selected",
        "name=\"urgent\" value=\"1\" checked",
        "/rules/errors/pause",
    ] {
        assert!(dialog.contains(part), "{part}: {dialog}");
    }
    let sent = "known=1&key=errors&measure=error_sessions&condition=above&value=4.5&window_minutes=180\
                &against=week&min_sample=40&wait_minutes=15&from_hour=22&to_hour=6&day_sat=1&day_sun=1\
                &tz=Europe%2FParis&urgent=1&reason=&state=active&watched=own";
    assert!(
        post_form(&h, PAGE, &owner, &format!("{sent}&watch=own"))
            .await
            .is_redirection()
    );
    let (_, v) = call(&h, "GET", RULES, "adm_test", none.clone()).await;
    assert_eq!(v["rules"][0]["rule"], before["rule"]);
    assert!(
        post_form(&h, PAGE, &owner, &format!("{sent}&watch=all"))
            .await
            .is_redirection()
    );
    let (_, v) = call(&h, "GET", RULES, "adm_test", none.clone()).await;
    let rule = &v["rules"][0]["rule"];
    assert!(
        rule["from_hour"].is_null() && rule["tz"].is_null(),
        "{rule}"
    );
    assert_eq!(rule["days"], serde_json::json!([]));
    assert_eq!(rule["min_sample"], 40);

    // No short name: a free one, and the rule there is left alone.
    let new = "key=&measure=error_sessions&condition=above&value=9&window_minutes=60&state=active";
    for _ in 0..2 {
        assert!(post_form(&h, PAGE, &owner, new).await.is_redirection());
    }
    let (_, v) = call(&h, "GET", RULES, "adm_test", none.clone()).await;
    assert_eq!(v["rules"].as_array().unwrap().len(), 3, "{v}");

    let wrong = new.replace("value=9", "value=300");
    let (s, html) = post_form_body(&h, PAGE, &owner, &wrong).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        html.contains("id=\"rule-form\" open") && html.contains("role=\"alert\""),
        "{html}"
    );
    assert!(html.contains("name=\"value\"") && html.contains("value=\"300\""));
    let (_, v) = call(&h, "GET", RULES, "adm_test", none).await;
    assert_eq!(v["rules"].as_array().unwrap().len(), 3, "{v}");
}

/// The page with the drafts, once they were read in the background.
async fn drafts_page(h: &Harness, uri: &str, cookie: &str) -> String {
    for _ in 0..200 {
        let html = body_text(get(h, uri, Some(cookie), false).await).await;
        if !html.contains("OpenLens is reading") {
            return html;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("the drafts were never read");
}

#[tokio::test]
async fn a_draft_is_completed_or_dismissed_from_the_page() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let drafts = format!("{PAGE}?drafts=1");
    let html = drafts_page(&h, &drafts, &owner).await;
    assert!(html.contains("id=\"draft-errors\"") && html.contains("Choose its value"));
    assert!(
        !html.contains("/rules/errors/accept"),
        "a draft with no value is not accepted as it is"
    );
    let s = post_form(&h, &format!("{PAGE}/errors/dismiss"), &owner, "").await;
    assert!(s.is_redirection());
    // At once: nothing is read again.
    let html = body_text(get(&h, &drafts, Some(&owner), false).await).await;
    assert!(!html.contains("id=\"draft-errors\"") && html.contains("id=\"draft-silence\""));
    assert!(!html.contains("OpenLens is reading"), "{html}");
    let all = format!("{drafts}&dismissed=1");
    let html = body_text(get(&h, &all, Some(&owner), false).await).await;
    assert!(html.contains("id=\"draft-errors\""));
}

/// An upgrade (#1143): the former alerts wait as drafts, named on the page
/// and the alert settings until reviewed; the former settings are refused
/// over the API and from a form left open, with nothing stored.
#[tokio::test]
async fn an_upgrade_leaves_drafts_to_review_and_refuses_the_former_settings() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let done = openlens_meta::alert_rules::JUDGED_STOPPED;
    h.state.meta.set_setting(done, "").unwrap();
    assert!(openlens_server::stop_judged_alerts(&h.state).await);
    assert!(openlens_server::stop_judged_alerts(&h.state).await);
    let (_, v) = call(&h, "GET", RULES, "adm_test", serde_json::Value::Null).await;
    assert_eq!(v["rules"].as_array().unwrap().len(), 7, "{v}");
    for page in [PAGE, "/p/default/settings/alerts"] {
        let html = body_text(get(&h, page, Some(&owner), false).await).await;
        assert!(html.contains("7 alerts stopped with the upgrade"), "{page}");
    }
    let (s, v) = call(
        &h,
        "GET",
        "/api/projects/default/status",
        "adm_test",
        serde_json::Value::Null,
    )
    .await;
    assert_eq!((s, &v["stopped_alerts"]), (StatusCode::OK, &7.into()));
    let settings = "/api/projects/default/alerts";
    let change = serde_json::json!({"traffic": true, "down_wait": 9});
    let (s, v) = call(&h, "PUT", settings, "adm_test", change).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v.to_string().contains("alert rules replace it"), "{v}");
    let old = "down=on&down_wait=9&traffic=on&health_path=%2F";
    post_form(&h, "/p/default/settings/alerts", &owner, old).await;
    let (_, v) = call(&h, "GET", settings, "adm_test", serde_json::Value::Null).await;
    assert_ne!(v["down_wait"], 9, "{v}");
    assert!(v.get("traffic").is_none(), "{v}");
}
