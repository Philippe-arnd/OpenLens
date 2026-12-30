//! What a project stores and cannot read any more (#1227, D-327): it says
//! so, and an admin of every project starts it again from an empty one.

use openlens_meta::alert_rules::NewChange;
use openlens_meta::findings::{FindingSubject, FindingVersion};
use serde_json::{Value, json};

use super::alert_rules::call;
use super::*;

const LIST: &str = "/api/projects/default/unreadable";
const CUT: &str = "[{\"id\":\"ana wrote thi";

fn reset(document: &str) -> String {
    format!("{LIST}/{document}/reset")
}

fn stored(h: &Harness, name: &str) -> Option<String> {
    h.state.meta.project_setting("default", name).unwrap()
}

fn store(h: &Harness, name: &str, content: &str) {
    let meta = &h.state.meta;
    meta.set_project_setting("default", name, content).unwrap();
}

async fn list(h: &Harness) -> Value {
    let (s, v) = call(h, "GET", LIST, "adm_test", Value::Null).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

/// Start `document` again, with the mark the list gives now.
async fn start_again(h: &Harness, document: &str) -> Value {
    let v = list(h).await;
    let all = v["unreadable"].as_array().unwrap();
    let one = all.iter().find(|u| u["document"] == document).unwrap();
    let body = json!({ "mark": one["mark"] });
    let (s, v) = call(h, "POST", &reset(document), "adm_test", body).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

#[tokio::test]
async fn a_document_that_cannot_be_read_is_started_again_and_its_content_is_kept() {
    let h = harness();
    store(&h, "goals", CUT);
    store(&h, "tickets", "[]");
    let v = list(&h).await;
    assert_eq!(v["unreadable"].as_array().unwrap().len(), 1, "{v}");
    let one = &v["unreadable"][0];
    assert_eq!(
        (&one["document"], &one["content"]),
        (&json!("goals"), &json!(CUT))
    );
    let mark = one["mark"].clone();

    // One that can be read, one that does not exist, and no mark.
    for (document, mark) in [
        ("tickets", mark.clone()),
        ("api_key", mark.clone()),
        ("goals", json!("")),
    ] {
        let body = json!({ "mark": mark });
        let (s, v) = call(&h, "POST", &reset(document), "adm_test", body).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{document}: {v}");
    }
    // Changed since it was listed.
    let later = format!("{CUT}s");
    store(&h, "goals", &later);
    let body = json!({ "mark": mark });
    let (s, v) = call(&h, "POST", &reset("goals"), "adm_test", body).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert_eq!(stored(&h, "goals").as_deref(), Some(later.as_str()));
    assert_eq!(stored(&h, "tickets").as_deref(), Some("[]"));
    assert_eq!(list(&h).await["set_aside"], json!([]));

    let old = start_again(&h, "goals").await;
    assert_eq!(old["content"], json!(later));
    assert_eq!(stored(&h, "goals"), None);
    let v = list(&h).await;
    assert_eq!(v, json!({ "unreadable": [], "set_aside": [old] }));

    let log = h.state.meta.audit_log(20).unwrap();
    let said: Vec<&str> = log
        .iter()
        .filter(|e| e.3 == "document.reset")
        .map(|e| e.4.as_str())
        .collect();
    assert_eq!(said, ["goals"], "its name, never its content");
}

#[tokio::test]
async fn only_an_admin_token_for_every_project_reads_or_resets() {
    let h = harness();
    store(&h, "goals", CUT);
    let mark = list(&h).await["unreadable"][0]["mark"].clone();
    for (scope, projects) in [
        ("read", Value::Null),
        ("write", Value::Null),
        ("admin", json!(["default"])),
    ] {
        let mut body = json!({ "scope": scope, "label": "x" });
        if !projects.is_null() {
            body["projects"] = projects;
        }
        let (s, v) = call(&h, "POST", "/api/tokens", "adm_test", body).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let token = v["token"].as_str().unwrap();
        let (s, v) = call(&h, "GET", LIST, token, Value::Null).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{scope}: {v}");
        assert!(!v.to_string().contains("ana wrote"), "{scope}: {v}");
        let body = json!({ "mark": mark });
        let (s, v) = call(&h, "POST", &reset("goals"), token, body).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{scope}: {v}");
    }
    let email = format!("lea{}example.com", '@');
    let who = json!({ "email": email, "role": "admin", "projects": ["default"] });
    let admin = invite(&h, who).await;
    let r = get(&h, LIST, Some(&admin), false).await;
    assert!(!r.status().is_success(), "an admin of this project only");
    assert_eq!(stored(&h, "goals").as_deref(), Some(CUT));
}

#[tokio::test]
async fn an_erasure_deletes_what_was_set_aside_in_the_project() {
    let h = harness();
    store(&h, "tickets", CUT);
    start_again(&h, "tickets").await;
    h.state.meta.create_project("Shop", None).unwrap();
    for (project, left) in [("shop", 1), ("default", 0)] {
        let path = format!("/api/projects/{project}/people/ana/forget");
        let (s, v) = call(&h, "DELETE", &path, "adm_test", Value::Null).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let v = list(&h).await;
        assert_eq!(v["set_aside"].as_array().unwrap().len(), left, "{project}");
    }
}

#[tokio::test]
async fn a_page_that_fails_says_how_to_start_the_document_again() {
    let docs = include_str!("../../../../docs/deploy/README.md");
    assert!(docs.contains("\n## When a list or a setting cannot be read\n"));
    let how = "docs/deploy/README.md#when-a-list-or-a-setting-cannot-be-read";
    let h = harness();
    let owner = login_cookie(&h).await;
    for (document, page) in [
        ("goals", "goals"),
        ("objectives", "goals"),
        ("actions", "actions"),
        ("tickets", "actions/history"),
        ("alerts", "settings/alerts"),
    ] {
        let page = format!("/p/default/{page}");
        store(&h, document, CUT);
        let r = get(&h, &page, Some(&owner), false).await;
        // The goals do not need the objectives: their page shows, and says so.
        let shown = document == "objectives";
        assert_eq!(r.status().is_success(), shown, "{document}");
        let html = body_text(r).await;
        assert!(
            html.contains("cannot be read") && html.contains(how),
            "{html}"
        );
        start_again(&h, document).await;
        let r = get(&h, &page, Some(&owner), false).await;
        assert_eq!(r.status(), StatusCode::OK, "{document}");
    }
    store(&h, "uptime_targets", CUT);
    // The availability does not need the targets: it is shown, and says
    // that no error budget is watched.
    let r = get(&h, "/p/default/uptime", Some(&owner), false).await;
    assert_eq!(r.status(), StatusCode::OK);
    let html = body_text(r).await;
    let unread = openlens_engine::slo::TARGETS_UNREAD;
    assert!(html.contains(unread) && html.contains(how), "{html}");
    let report = "/api/projects/default/uptime/report";
    let (_, v) = call(&h, "GET", report, "adm_test", Value::Null).await;
    assert_eq!(v["target_unread"], json!(unread), "{v}");
    let form = "target=99.9";
    let to = "/p/default/uptime/target";
    let (s, html) = post_form_body(&h, to, &owner, form).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(html.contains(how), "{html}");
    // Another failure does not point there.
    start_again(&h, "uptime_targets").await;
    let (_, v) = call(&h, "GET", report, "adm_test", Value::Null).await;
    assert!(v.get("target_unread").is_none(), "{v}");
    let (_, html) = post_form_body(&h, to, &owner, "target=high").await;
    assert!(!html.contains(how), "{html}");
}

/// An action would show as one that nobody filed, the draft would name no
/// issue already filed, the log would say that nothing was tried, and the
/// handbook and the brief that no ticket names a feature.
#[tokio::test]
async fn tickets_that_cannot_be_read_are_not_a_project_without_tickets() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let about = FindingSubject {
        kind: "app",
        subject: "",
        environment: "production",
        alone: false,
    };
    let said = FindingVersion {
        at: chrono::Utc::now().timestamp(),
        author: "weekly review".into(),
        json: r#"{"conclusion":"problem","reason":"Half of them leave.","priority":"high"}"#.into(),
    };
    let meta = &h.state.meta;
    meta.record_finding("default", about, &said).unwrap();
    let map = "features:\n  - key: search\n    name: Search\n    entry: { routes: ['/search'] }\n";
    meta.save_feature_map("default", map).unwrap();
    for ok in [true, false] {
        if !ok {
            store(&h, "tickets", CUT);
        }
        for read in [
            "next-actions",
            "next-actions/history",
            "tickets/draft?kind=finding&subject=1",
            "learnings",
            "handbook",
            "brief?feature=search",
        ] {
            let uri = format!("/api/projects/default/{read}");
            let (s, v) = call(&h, "GET", &uri, "adm_test", Value::Null).await;
            assert_eq!(s.is_success(), ok, "{read}: {v}");
            let why = v["message"].as_str().unwrap_or_default();
            assert_eq!(why.contains("cannot be read"), !ok, "{read}: {v}");
        }
        for page in ["actions", "handbook"] {
            let page = get(&h, &format!("/p/default/{page}"), Some(&owner), false).await;
            assert_eq!(page.status().is_success(), ok);
            let html = body_text(page).await;
            assert_eq!(html.contains("the recorded tickets cannot be read"), !ok);
            assert_eq!(html.contains("#when-a-list-or-a-setting"), !ok);
        }
    }
}

/// Of two resets at the same moment, one acts and the other is refused:
/// the content is set aside once, and what is written next is not touched.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_resets_at_once_set_the_content_aside_once() {
    let h = harness();
    for _ in 0..20 {
        store(&h, "tickets", CUT);
        let before = list(&h).await;
        let mark = &before["unreadable"][0]["mark"];
        let one = || {
            let request = Request::builder()
                .method("POST")
                .uri(reset("tickets"))
                .header("authorization", "Bearer adm_test")
                .header("content-type", "application/json")
                .body(Body::from(json!({ "mark": mark }).to_string()))
                .unwrap();
            tokio::spawn(router(h.state.clone()).oneshot(request))
        };
        let (a, b) = (one(), one());
        let mut said = [a.await, b.await].map(|r| r.unwrap().unwrap().status().as_u16());
        said.sort_unstable();
        assert_eq!(said, [200, 422]);
        assert_eq!(stored(&h, "tickets"), None);
        let after = list(&h).await;
        let aside = after["set_aside"].as_array().unwrap();
        assert_eq!(aside.len(), 1, "{after}");
        let old = format!("set_aside:tickets:{}", aside[0]["at"]);
        store(&h, &old, "");
    }
}

#[tokio::test]
async fn a_rule_that_cannot_be_read_is_named_and_can_be_removed() {
    const RULES: &str = "/api/projects/default/alert-rules";
    let h = harness();
    let owner = login_cookie(&h).await;
    let rule = json!({ "measure": "events", "condition": "nothing",
        "window_minutes": 120, "reason": "quiet app" });
    let one = format!("{RULES}/silence");
    let (s, v) = call(&h, "PUT", &one, "adm_test", rule.clone()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (_, v) = call(&h, "GET", RULES, "adm_test", Value::Null).await;
    assert!(v.get("unreadable").is_none(), "{v}");

    let json = h.state.meta.alert_rules("default").unwrap()[0].json.clone();
    let broken = NewChange {
        at: 1,
        author: "test",
        action: "change",
        reason: "test",
        before: Some(&json),
        after: Some("{\"measure\":\"gone\"}"),
    };
    let meta = &h.state.meta;
    assert!(
        meta.change_alert_rule("default", "silence", &broken)
            .unwrap()
    );
    let (_, v) = call(&h, "GET", RULES, "adm_test", Value::Null).await;
    assert_eq!(v["rules"], json!([]), "{v}");
    assert_eq!(v["unreadable"], json!(["silence"]), "{v}");
    let page = body_text(get(&h, "/p/default/rules", Some(&owner), false).await).await;
    assert!(page.contains("Not watching: these rules cannot be read"));
    assert!(page.contains("/p/default/rules/silence/remove"));
    assert!(!page.contains("id=\"gone-h\""), "it was not removed");
    let (_, v) = call(&h, "PUT", &one, "adm_test", rule.clone()).await;
    assert!(
        v.to_string().contains("remove it, then set it again"),
        "{v}"
    );

    let gone = format!("{one}?reason=broken");
    let (s, v) = call(&h, "DELETE", &gone, "adm_test", Value::Null).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (_, v) = call(&h, "GET", RULES, "adm_test", Value::Null).await;
    assert!(v.get("unreadable").is_none(), "{v}");
    let (s, v) = call(&h, "PUT", &one, "adm_test", rule).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

/// Recordings that cannot be read are not recordings that do not exist.
#[tokio::test]
async fn a_recording_that_cannot_be_read_is_not_a_missing_one() {
    let h = harness();
    post(&h, "/capture", batch(&h.key), false).await;
    openlens_server::flush_now(&h.state).unwrap();
    let cookie = login_cookie(&h).await;
    let paths = ["/p/default/replays/sess-9", "/p/default/watch?churned_at=x"];
    for path in paths {
        let r = get(&h, path, Some(&cookie), false).await;
        assert!(!r.status().is_server_error(), "{path}");
    }
    // A file where the folder of the recordings should be.
    let dir = h.state.data_dir.join("replay");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("project=default"), "x").unwrap();
    for path in paths {
        let r = get(&h, path, Some(&cookie), false).await;
        assert!(r.status().is_server_error(), "{path}");
    }
}
