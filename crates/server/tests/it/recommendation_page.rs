//! The page of one recommendation (#1331), and the issue recorded by hand.

use openlens_meta::findings::{FindingSubject, FindingVersion, Recorded};

use super::*;

/// A finding that asks for a decision in `project`; the id of its action.
fn finding(h: &Harness, project: &str) -> String {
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
    let Recorded::New(id) = meta.record_finding(project, app, &version).unwrap() else {
        panic!("a new finding");
    };
    openlens_engine::commands::actions::id_of(project, "finding", &id.to_string())
}

#[tokio::test]
async fn an_issue_opened_by_hand_is_recorded() {
    let h = harness();
    let page = format!("/p/default/actions/{}", finding(&h, "default"));
    let admin = login_cookie(&h).await;
    let read = async || body_text(get(&h, &page, Some(&admin), false).await).await;
    let html = read().await;
    assert!(html.contains("Half of them leave."), "{html}");
    let form = format!("action=\"{page}/record\"");
    assert!(!html.contains(&form), "not approved yet: {html}");
    let record = format!("{page}/record");
    let (s, html) = post_form_body(&h, &record, &admin, "url=https://git.example/i/7").await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{html}");

    let (s, _) = post_form_body(&h, &format!("{page}/approve"), &admin, "").await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let html = read().await;
    assert!(html.contains(&form), "{html}");
    assert!(html.contains("changes nothing in your tracker"), "{html}");
    assert!(html.contains("Under way"), "{html}");
    assert!(html.contains("Undo"), "{html}");

    // A bad address: why, on its field, with what was typed.
    let bad = "url=http://git.example/i/7&closed=2026-01-02";
    let (s, html) = post_form_body(&h, &record, &admin, bad).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(html.contains("https:// address"), "{html}");
    assert!(html.contains("value=\"http://git.example/i/7\""), "{html}");
    assert!(html.contains("value=\"2026-01-02\""), "{html}");

    let good = "url=https://git.example/i/7&closed=";
    let (s, _) = post_form_body(&h, &record, &admin, good).await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    // History leads to this page.
    let past = "/p/default/actions/history";
    let past = body_text(get(&h, past, Some(&admin), false).await).await;
    assert!(past.contains(&format!("href=\"{page}\"")), "{past}");
    let html = read().await;
    let link = "href=\"https://git.example/i/7\" rel=\"noopener noreferrer\"";
    assert!(
        html.contains("Ticket open") && html.contains(link),
        "{html}"
    );
    assert!(!html.contains(&form), "one issue only: {html}");
    let log = format!("{:?}", h.state.meta.audit_log(20).unwrap());
    assert!(log.contains("ticket.record"), "{log}");
}

/// A prediction that is refused keeps what was typed, on the page it was
/// typed on.
#[tokio::test]
async fn a_refused_prediction_keeps_what_was_typed() {
    let h = harness();
    let page = format!("/p/default/actions/{}", finding(&h, "default"));
    let admin = login_cookie(&h).await;
    let predict = format!("{page}/predict");
    // Not approved yet: there is no form, and the page says why.
    let good = "direction=improve&confidence=70&size=0.05";
    let (s, html) = post_form_body(&h, &predict, &admin, good).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(html.contains("Approve this action before"), "{html}");
    let (s, _) = post_form_body(&h, &format!("{page}/approve"), &admin, "").await;
    assert_eq!(s, StatusCode::SEE_OTHER);

    let bad = "direction=improve&confidence=170&size=0.05";
    let (s, html) = post_form_body(&h, &predict, &admin, bad).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    for part in [
        "<details open>",
        "<option value=\"improve\" selected>",
        "value=\"170\"",
        "value=\"0.05\"",
        "<a href=\"#expect-confidence\">How sure you are is from 0 to 100%.</a>",
    ] {
        assert!(html.contains(part), "{part}: {html}");
    }
    let (s, _) = post_form_body(&h, &predict, &admin, good).await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let (s, _) = post_form_body(&h, "/p/default/actions/nothing/predict", &admin, good).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn an_address_of_nothing_here_is_not_found() {
    let h = harness();
    let admin = login_cookie(&h).await;
    let other = h.state.meta.create_project("Other", None).unwrap();
    let theirs = finding(&h, &other.id);
    let mine = format!("/p/{}/actions/{theirs}", other.id);
    assert_eq!(
        get(&h, &mine, Some(&admin), false).await.status(),
        StatusCode::OK
    );
    for id in [theirs.as_str(), "0123456789ab", "nothing"] {
        let page = format!("/p/default/actions/{id}");
        let r = get(&h, &page, Some(&admin), false).await;
        assert_eq!(r.status(), StatusCode::NOT_FOUND, "{id}");
        assert!(
            body_text(r).await.contains("/p/default/actions/history\""),
            "{id}"
        );
        let (s, _) = post_form_body(&h, &format!("{page}/record"), &admin, "url=x").await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{id}");
    }
}
