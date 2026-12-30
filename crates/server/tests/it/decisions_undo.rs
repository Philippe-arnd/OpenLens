//! Why a recommendation is dismissed, and Undo, on the dashboard (#1330).

use openlens_meta::findings::{FindingSubject, FindingVersion};

use super::*;

const PAGE: &str = "/p/default/actions";

/// A finding that asks for a decision; the id of its action.
fn finding(h: &Harness) -> String {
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
    h.state
        .meta
        .record_finding("default", app, &version)
        .unwrap();
    openlens_engine::commands::actions::id_of("default", "finding", "1")
}

/// Where a post leads.
async fn sent(h: &Harness, uri: &str, cookie: &str, body: &str) -> (StatusCode, String) {
    let req = Request::post(uri)
        .header("cookie", cookie)
        .header("content-type", "application/x-www-form-urlencoded")
        .header("origin", "http://localhost:8686")
        .body(Body::from(body.to_owned()))
        .unwrap();
    let r = router(h.state.clone()).oneshot(req).await.unwrap();
    let to = r.headers().get("location");
    let to = to.map_or("", |v| v.to_str().unwrap()).to_owned();
    (r.status(), to)
}

/// The value of `key` in the address `to`.
fn value(to: &str, key: &str) -> String {
    let rest = to.split(&format!("{key}=")).nth(1).unwrap_or_default();
    rest.split('&').next().unwrap_or_default().to_owned()
}

#[tokio::test]
async fn each_reason_is_kept_and_a_decision_is_taken_back() {
    let h = harness();
    let id = finding(&h);
    let admin = login_cookie(&h).await;
    let (dismiss, undo) = (format!("{PAGE}/{id}/dismiss"), format!("{PAGE}/{id}/undo"));
    let read = async |uri: &str| body_text(get(&h, uri, Some(&admin), false).await).await;
    let kept = || {
        let all = h.state.meta.decisions("default").unwrap();
        (all[0].decision.clone(), all[0].reason.clone(), all.len())
    };
    // An empty answer is refused, and the card is there.
    let (s, html) = post_form_body(&h, &dismiss, &admin, "reason=+").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(html.contains("Say why it is dismissed."), "{html}");
    assert!(html.contains(&format!("id=\"card-{id}\"")), "{html}");

    let reasons = [
        "Not now",
        "Too much work",
        "Already done",
        "I do not believe it",
        "One customer needs it",
    ];
    let page = read(PAGE).await;
    for (i, reason) in reasons.iter().enumerate() {
        if i < 4 {
            assert!(
                page.contains(&format!("name=\"reason\" value=\"{reason}\"")),
                "{page}"
            );
        }
        let body = format!("reason={}", reason.replace(' ', "+"));
        let (s, to) = sent(&h, &dismiss, &admin, &body).await;
        assert_eq!(s, StatusCode::SEE_OTHER);
        assert_eq!(kept().0, "dismissed");
        assert_eq!(kept().1, *reason);
        let html = read(&to).await;
        assert!(html.contains("Dismissed for 30 days."), "{html}");
        let decision = value(&to, "decision");
        let field = format!("name=\"decision\" value=\"{decision}\"");
        assert!(html.contains(&field), "{html}");
        let (s, back) = sent(&h, &undo, &admin, &format!("decision={decision}")).await;
        assert_eq!(s, StatusCode::SEE_OTHER);
        let html = read(&back).await;
        assert!(html.contains("Taken back."), "{html}");
        assert!(html.contains(&format!("id=\"card-{id}\"")), "{html}");
        // The page again is only a page: nothing is undone twice.
        let before = kept();
        read(&back).await;
        assert_eq!(kept(), before);
        // The bar is over once it is undone.
        assert!(!read(&to).await.contains("Dismissed for 30 days."));
    }
}

#[tokio::test]
async fn the_bar_says_what_is_stored_and_nothing_of_the_address() {
    let h = harness();
    let id = finding(&h);
    let admin = login_cookie(&h).await;
    let read = async |uri: String| body_text(get(&h, &uri, Some(&admin), false).await).await;
    for made_up in [
        format!("{PAGE}?done={id}&decision=Buy+this"),
        format!("{PAGE}?done={id}"),
        format!("{PAGE}?done=Buy+this&decision=x"),
        format!("{PAGE}?back={id}"),
        format!("{PAGE}?back=Buy+this"),
    ] {
        let html = read(made_up.clone()).await;
        assert!(!html.contains("class=\"nc-done\""), "{made_up}: {html}");
        assert!(!html.contains("Buy this"), "{made_up}");
    }
    // Another decision was taken since: the reason of the refusal.
    let approve = format!("{PAGE}/{id}/approve");
    let (_, to) = sent(&h, &approve, &admin, "").await;
    assert!(read(to.clone()).await.contains("Approved."));
    let first = value(&to, "decision");
    let dismiss = format!("{PAGE}/{id}/dismiss");
    sent(&h, &dismiss, &admin, "reason=Not+now").await;
    let undo = format!("{PAGE}/{id}/undo");
    let body = format!("decision={first}");
    let (s, html) = post_form_body(&h, &undo, &admin, &body).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(html.contains("Another decision was taken"), "{html}");

    let viewer = invite(
        &h,
        serde_json::json!({"email": "viewer\u{40}example.com", "role": "viewer"}),
    )
    .await;
    let (s, _) = post_form_body(&h, &undo, &viewer, &body).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let html = body_text(get(&h, &to, Some(&viewer), false).await).await;
    assert!(!html.contains("/undo\"") && !html.contains("/dismiss\""));
}
