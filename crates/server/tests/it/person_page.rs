//! The page of one person (#1405): their last days, and the two actions that
//! only an admin sees.

use super::*;

const PAGE: &str = "/p/default/people/ana";

async fn with_ana() -> Harness {
    let h = harness();
    let at = |days: i64| (chrono::Utc::now() - chrono::Duration::days(days)).to_rfc3339();
    let sent = |event: &str, days: i64| {
        serde_json::json!({"event": event, "distinct_id": "ana", "timestamp": at(days),
            "session_id": format!("s{days}"), "properties": {"$pathname": "/"}})
    };
    let body = serde_json::json!({"key": h.key, "batch": [
        sent("note_saved", 0),
        sent("note_saved", 3),
        sent("note_saved", 40),
    ]});
    let (status, _) = post(&h, "/capture", body.to_string().into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    h
}

#[tokio::test]
async fn an_admin_reads_28_days_and_forgets_in_one_click() {
    let h = with_ana().await;
    let owner = login_cookie(&h).await;
    let html = body_text(get(&h, PAGE, Some(&owner), false).await).await;
    assert!(html.contains("Active on 2 of 28 days"), "{html}");
    assert_eq!(html.matches("class=\"came\"").count(), 2, "{html}");
    assert_eq!(html.matches(": did not come").count(), 26);
    for part in [
        "In short",
        "What this person uses",
        "Latest session",
        "More about this person",
        "Take out the data",
    ] {
        assert!(html.contains(part), "{part}");
    }
    let forget = format!("{PAGE}?confirm=forget");
    assert!(html.contains(&format!("href=\"{forget}\"")));
    let html = body_text(get(&h, &forget, Some(&owner), false).await).await;
    assert!(
        html.contains(&format!("action=\"{PAGE}/forget\"")),
        "{html}"
    );
}

#[tokio::test]
async fn a_viewer_sees_neither_action_and_the_server_refuses_both() {
    let h = with_ana().await;
    let email = format!("vic{}example.test", '@');
    let viewer = invite(
        &h,
        serde_json::json!({"email": email, "role": "viewer", "projects": ["default"]}),
    )
    .await;
    for uri in [PAGE.to_owned(), format!("{PAGE}?confirm=forget")] {
        let html = body_text(get(&h, &uri, Some(&viewer), false).await).await;
        assert!(html.contains("Active on 2 of 28 days"), "{uri}: {html}");
        assert!(!html.contains("export.json") && !html.contains("/forget\""));
        assert!(!html.contains("Forget this person"), "{uri}");
    }
    let export = format!("{PAGE}/export.json");
    let r = get(&h, &export, Some(&viewer), false).await;
    assert_eq!(r.status(), StatusCode::FORBIDDEN);
    let forget = format!("{PAGE}/forget");
    assert_eq!(
        post_form(&h, &forget, &viewer, "confirm=ana").await,
        StatusCode::FORBIDDEN
    );
}

/// Their days could not be read: the page and its two actions are there.
#[tokio::test]
async fn without_their_days_the_page_still_answers() {
    let mut h = with_ana().await;
    h.state.query = h
        .state
        .query
        .failing_for_tests(&["count(DISTINCT CASE WHEN errors > 0"]);
    let owner = login_cookie(&h).await;
    let html = body_text(get(&h, PAGE, Some(&owner), false).await).await;
    assert!(html.contains("Their days could not be read now"), "{html}");
    assert!(html.contains("Take out the data") && html.contains("note_saved"));
}

/// A name that the app gives (D-451) is on the pages of people, in what they
/// may ask for, and nowhere an agent, a model or a query reads.
#[tokio::test]
async fn a_name_that_the_app_gives_is_on_the_pages_alone() {
    let h = with_ana().await;
    let owner = login_cookie(&h).await;
    let body = serde_json::json!({"key": h.key, "batch": [
        {"event": "$identify", "distinct_id": "ana",
         "properties": {"$role": "admin", "$display_name": "Lena Fischer"}},
    ]});
    let (status, _) = post(&h, "/capture", body.to_string().into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    for uri in [PAGE, "/p/default/events", "/p/default/live"] {
        let html = body_text(get(&h, uri, Some(&owner), false).await).await;
        assert!(html.contains("Lena Fischer"), "{uri}: {html}");
        assert!(
            html.contains(">ana<"),
            "{uri}: a name never hides the id: {html}"
        );
    }
    let export = format!("{PAGE}/export.json");
    let text = body_text(get(&h, &export, Some(&owner), false).await).await;
    let export: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(export["person"]["display_name"], "Lena Fischer");
    assert!(!export["events"].to_string().contains("Lena"), "{export}");
    // What agents and models read.
    for uri in [
        "/api/projects/default/people/ana",
        "/api/projects/default/live",
    ] {
        let answer = body_text(get(&h, uri, None, true).await).await;
        assert!(!answer.contains("Lena"), "{uri}: {answer}");
    }
    // Forgotten, the name goes with the person.
    let forget = format!("{PAGE}/forget");
    let status = post_form(&h, &forget, &owner, "confirm=ana").await;
    assert_eq!(status, StatusCode::OK);
    let names = h.state.meta.person_names("default", &["ana"]).unwrap();
    assert!(names.is_empty(), "{names:?}");
}
