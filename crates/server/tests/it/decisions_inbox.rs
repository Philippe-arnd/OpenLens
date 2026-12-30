//! The decisions inbox (#1091, D-236) on the dashboard, over MCP and in
//! the digest.

use openlens_meta::findings::{FindingSubject, FindingVersion};

use super::agent_views::over_mcp;
use super::team::api_as;
use super::*;

const PAGE: &str = "/p/default/actions";

#[tokio::test(flavor = "multi_thread")]
async fn ask_for_more_reaches_the_agent_and_its_answer_comes_back() {
    let h = harness();
    let said = r#"{"conclusion":"problem","reason":"Half of them leave.","priority":"high"}"#;
    h.state
        .meta
        .record_finding(
            "default",
            FindingSubject {
                kind: "app",
                subject: "",
                environment: "production",
                alone: false,
            },
            &FindingVersion {
                at: chrono::Utc::now().timestamp(),
                author: "weekly review".into(),
                json: said.into(),
            },
        )
        .unwrap();
    let id = openlens_engine::commands::actions::id_of("default", "finding", "1");
    let admin = login_cookie(&h).await;
    // The menu of every page says how many decisions wait (#1305), also when
    // nobody opened the page that lists them.
    let other = "/p/default/settings/install";
    let badge = "Next actions, 1 decision waits";
    let html = body_text(get(&h, other, Some(&admin), false).await).await;
    assert!(html.contains(badge), "{html}");
    let page = body_text(get(&h, PAGE, Some(&admin), false).await).await;
    assert!(page.contains("Half of them leave."), "{page}");
    assert!(page.contains(badge), "{page}");
    let ask = format!("/p/default/actions/{id}/ask");
    assert!(page.contains(&ask) && page.contains("No recommendation yet"));

    // The digest opens with it.
    let (s, v) = api_as(&h, "GET", "/api/projects/default/digest", "adm_test", "").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v.to_string().contains("Decisions waiting (1)"), "{v}");

    let viewer = invite(
        &h,
        serde_json::json!({"email": "viewer\u{40}example.com", "role": "viewer"}),
    )
    .await;
    let body = "note=Which+browsers%3F";
    assert_eq!(
        post_form(&h, &ask, &viewer, body).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        post_form(&h, &ask, &admin, "note=").await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        post_form(&h, &ask, &admin, body).await,
        StatusCode::SEE_OTHER
    );

    let (_, token) = h
        .state
        .meta
        .create_api_token("read", None, "agent", openlens_meta::OWNER)
        .unwrap();
    // A token that only reads does not close the person's question
    // (D-255); one that writes answers it.
    let uri = format!("/api/projects/default/next-actions/{id}/propose");
    let (s, v) = api_as(&h, "POST", &uri, &token, r#"{"note": "Later."}"#).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(v["message"].as_str().unwrap().contains("write"), "{v}");
    let (_, token) = h
        .state
        .meta
        .create_api_token("write", None, "agent", openlens_meta::OWNER)
        .unwrap();
    let state = serde_json::json!({"state": "needs_evidence"});
    let v = over_mcp(&h, &token, "next_actions", state).await;
    assert_eq!(v["actions"][0]["asked"]["note"], "Which browsers?", "{v}");
    let v = over_mcp(
        &h,
        &token,
        "propose_action",
        serde_json::json!({"id": id, "note": "Only Safari.", "recommendation": "Fix <b>Safari</b>",
            "options": [{"what": "Fix it", "cost": "a day"}]}),
    )
    .await;
    assert_eq!(v["state"], "proposed", "{v}");
    let page = body_text(get(&h, PAGE, Some(&admin), false).await).await;
    assert!(page.contains("Which browsers?") && page.contains("Cost: a day"));
    assert!(!page.contains("<b>Safari"));

    let approve = format!("/p/default/actions/{id}/approve");
    // The page sends what the person read (D-325). A page opened before the
    // agent answered said something else.
    let state = serde_json::json!({"state": "proposed"});
    let v = over_mcp(&h, &token, "next_actions", state).await;
    let mark = v["actions"][0]["mark"].as_str().unwrap().to_owned();
    assert!(page.contains(&format!(r#"name="seen" value="{mark}""#)));
    let (s, said) = post_form_body(&h, &approve, &admin, "seen=0a1b2c3d4e5f").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(
        said.contains("Read it again") && said.contains(PAGE),
        "{said}"
    );
    // On the card it is about, each form with the mark of that card (#1329).
    assert!(said.contains(&format!(r#"class="ncard card on" id="card-{id}""#)));
    let marks = said
        .matches(&format!(r#"name="seen" value="{mark}""#))
        .count();
    assert_eq!(marks, 4, "{said}");
    let expect = &format!("seen={mark}&direction=improve&confidence=60&size=");
    assert_eq!(
        post_form(&h, &approve, &admin, expect).await,
        StatusCode::SEE_OTHER
    );
    let page = body_text(get(&h, PAGE, Some(&admin), false).await).await;
    assert!(page.contains("Nothing left to decide"), "{page}");
    let (_, v) = api_as(&h, "GET", "/api/projects/default/learnings", &token, "").await;
    assert_eq!(v["decided"][0]["decision"], "approved", "{v}");
    assert_eq!(v["decided"][1]["reason"], "Which browsers?", "{v}");
    let log = format!("{:?}", h.state.meta.audit_log(20).unwrap());
    assert!(log.contains("action.ask_more"));
}

/// Approved while the product memory cannot be written: the page says that
/// it is saved. It said "Can't approve it" (#1277).
#[tokio::test]
async fn an_approval_that_is_stored_is_not_called_a_failure() {
    let h = harness();
    let said = r#"{"conclusion":"problem","reason":"Half of them leave.","priority":"high"}"#;
    let app = FindingSubject {
        kind: "app",
        subject: "",
        environment: "production",
        alone: false,
    };
    let version = FindingVersion {
        at: chrono::Utc::now().timestamp(),
        author: "weekly review".into(),
        json: said.into(),
    };
    let meta = &h.state.meta;
    meta.record_finding("default", app, &version).unwrap();
    let id = openlens_engine::commands::actions::id_of("default", "finding", "1");
    let admin = login_cookie(&h).await;
    meta.lose_table_for_tests("decisions").unwrap();
    let approve = format!("/p/default/actions/{id}/approve");
    let (s, html) = post_form_body(&h, &approve, &admin, "seen=").await;
    assert_eq!(s, StatusCode::OK, "{html}");
    assert!(html.contains("Your decision is saved"), "{html}");
    assert!(html.contains(PAGE) && !html.contains("Can't approve"));
    let log = format!("{:?}", meta.audit_log(20).unwrap());
    assert!(log.contains("action.approve"), "{log}");
}
