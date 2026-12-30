//! Changes to flags and surveys leave a trace, whoever makes them: the API,
//! or the switches of the list pages.

use super::*;

async fn api(h: &Harness, method: &str, uri: &str, body: &str) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", "Bearer adm_test")
        .header("content-type", "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap();
    let r = router(h.state.clone()).oneshot(req).await.unwrap();
    assert_eq!(r.status(), StatusCode::OK, "{method} {uri}");
}

#[tokio::test]
async fn flag_and_survey_changes_are_audited_and_on_the_timeline() {
    let h = harness();
    let owner = login_cookie(&h).await;
    // The entries written since the last call: (actor, action, detail).
    let mut seen = 0;
    let mut new = || {
        let all = h.state.meta.project_audit("default", 0).unwrap();
        let fresh: Vec<_> = all[seen..]
            .iter()
            .map(|e| (e.1.clone(), e.3.clone(), e.4.clone()))
            .collect();
        seen = all.len();
        fresh
    };
    new();
    let token = "api (admin token)";
    let one = |who: &str, action: &str, key: &str| {
        vec![(who.to_owned(), action.to_owned(), key.to_owned())]
    };
    let flag = "/api/projects/default/flags/beta";
    let full = r#"{"key":"beta","enabled":true,"rollout":10}"#;
    api(&h, "PUT", flag, full).await;
    assert_eq!(new(), one(token, "flag.save", "beta: on, 10%"));
    api(&h, "PATCH", flag, r#"{"rollout":100}"#).await;
    assert_eq!(new(), one(token, "flag.save", "beta: 10% to 100%"));
    // Neither the state nor the percentage: the flag alone.
    api(&h, "PATCH", flag, r#"{"description":"For the team"}"#).await;
    assert_eq!(new(), one(token, "flag.save", "beta"));
    let form = "enabled=on&rollout=20";
    let status = post_form(&h, "/p/default/flags/beta", &owner, form).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(new(), one("owner", "flag.save", "beta: 100% to 20%"));
    // Each change opens the page of its flag, whatever it says of it.
    let marks = get(&h, "/api/projects/default/timeline", None, true).await;
    let marks: serde_json::Value = serde_json::from_str(&body_text(marks).await).unwrap();
    let flags: Vec<_> = marks["timeline"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["what"] == "flag")
        .collect();
    assert!(!flags.is_empty(), "{marks}");
    for m in flags {
        let link = m["link"].as_str().unwrap();
        assert!(link.ends_with("/flags-edit?key=beta"), "{m}");
    }
    api(&h, "DELETE", flag, "").await;
    assert_eq!(new(), one(token, "flag.delete", "beta"));

    let survey = "/api/projects/default/surveys/useful";
    let full = r#"{"key":"useful","question":"Was it useful?","kind":"yes_no","trigger":"entry_saved","enabled":true,"sample":100}"#;
    api(&h, "PUT", survey, full).await;
    assert_eq!(new(), one(token, "survey.save", "useful"));
    let status = post_form(&h, "/p/default/surveys/useful", &owner, "sample=20").await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(new(), one("owner", "survey.save", "useful"));
    api(&h, "DELETE", survey, "").await;
    assert_eq!(new(), one(token, "survey.delete", "useful"));

    let page = body_text(get(&h, "/p/default/timeline", Some(&owner), false).await).await;
    for said in [
        "Flag beta changed: 10% to 100%",
        "Flag beta changed: on, 10%",
        "A flag was deleted",
        "Survey useful changed",
        "A survey was deleted",
    ] {
        assert!(page.contains(said), "{said}");
    }
}

#[tokio::test]
async fn a_busy_project_keeps_its_latest_change_on_the_timeline() {
    let h = harness();
    let meta = &h.state.meta;
    let note = |action: &str, detail: &str| {
        meta.audit("api (admin token)", Some("default"), action, detail)
            .unwrap();
    };
    note("flag.save", "first");
    for _ in 0..1100 {
        note("feedback.record", "");
    }
    note("flag.save", "last");
    let list = body_text(get(&h, "/api/projects/default/timeline", None, true).await).await;
    // Neither the newest change nor an older one is pushed out.
    assert!(list.contains("Flag last changed"), "{list}");
    assert!(list.contains("Flag first changed"), "{list}");
    // Every action together: the newest, oldest first.
    let all = meta.project_audit("default", 0).unwrap();
    assert_eq!(all.last().unwrap().4, "last");
    assert!(all.iter().all(|e| e.4 != "first"));
}

/// A note or a comment on a project that does not exist was answered 201
/// and kept where nobody sees it.
#[tokio::test]
async fn a_note_or_a_comment_on_an_unknown_project_is_refused() {
    let h = harness();
    let (note, comment) = (r#"{"body":"Deployed v2"}"#, r#"{"at":1,"body":"Here"}"#);
    for (path, body) in [("timeline", note), ("replays/s1/comments", comment)] {
        for (method, body, known) in [
            ("GET", "", StatusCode::OK),
            ("POST", body, StatusCode::CREATED),
        ] {
            for (project, expected) in [("default", known), ("typo", StatusCode::NOT_FOUND)] {
                let uri = format!("/api/projects/{project}/{path}");
                let (s, v) = crate::team::api_as(&h, method, &uri, "adm_test", body).await;
                assert_eq!(s, expected, "{method} {uri}: {v}");
            }
        }
    }
    assert!(h.state.meta.notes("typo", "2000-01-01").unwrap().is_empty());
}
