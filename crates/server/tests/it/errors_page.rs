//! Quality › Errors (#1343): the curve in the tone of its goal, the errors
//! that came back since the newest release apart from the others, and each
//! part that can fail without the others.

use super::*;

/// An event of `user` in the session of the same name, `days` ago.
fn event(name: &str, user: &str, days: i64, release: &str, message: &str) -> serde_json::Value {
    let at = chrono::Utc::now() - chrono::Duration::days(days);
    serde_json::json!({
        "event": name, "distinct_id": user, "session_id": format!("s-{user}"),
        "timestamp": at.to_rfc3339(),
        "properties": { "$pathname": "/cart", "$release": release, "$message": message },
    })
}

/// "old one" was last seen before v2, "new one" after its first event.
async fn with_errors(h: &Harness) -> String {
    let events = [
        event("$pageview", "ann", 6, "v1", ""),
        event("$error", "ann", 5, "v1", "old one"),
        event("$pageview", "bob", 3, "v2", ""),
        event("$error", "cat", 2, "v2", "new one"),
    ];
    let body = serde_json::json!({ "key": h.key, "batch": events }).to_string();
    let (status, v) = post(h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    openlens_server::flush_now(&h.state).unwrap();
    login_cookie(h).await
}

async fn page(h: &Harness, query: &str, cookie: &str) -> String {
    let r = get(h, &format!("/p/default/errors{query}"), Some(cookie), false).await;
    assert_eq!(r.status(), StatusCode::OK);
    body_text(r).await
}

#[tokio::test]
async fn an_error_not_seen_since_the_newest_release_is_in_the_second_list() {
    let h = harness();
    let cookie = with_errors(&h).await;
    let html = page(&h, "", &cookie).await;
    let Some((still, gone)) = html.split_once("Not seen since v2") else {
        panic!("one list only: {html}")
    };
    assert!(still.contains("Still happening") && still.contains("new one"));
    assert!(still.contains("tone-worse\">New since v2") && !still.contains("old one"));
    assert!(gone.contains("old one") && gone.contains("Last seen"));
    // The text for the agent can be selected; its button waits for a script.
    assert!(html.contains("Text for your agent") && html.contains(r#"copy" type="button" hidden"#));
    // The filters and the period stay on the links of the page.
    let html = page(&h, "?role=member&window=7d", &cookie).await;
    let link = html.split("origin=server").nth(1).unwrap();
    let link = link.split('"').next().unwrap();
    assert!(link.contains("role=member") && link.contains("window=7d"));
}

/// Without a goal the curve is blue; a rate worse than its goal is red.
#[tokio::test]
async fn the_curve_has_the_tone_of_its_goal() {
    let h = harness();
    let cookie = with_errors(&h).await;
    assert!(page(&h, "", &cookie).await.contains("mchart tone-use"));
    let goal = serde_json::json!([{
        "id": "g1", "kpi": "error_rate", "target": 0.01, "up": false,
        "deadline": "2999-01-01", "baseline": 0.5, "created": "2026-01-01",
    }]);
    let meta = &h.state.meta;
    meta.set_project_setting("default", "goals", &goal.to_string())
        .unwrap();
    let html = page(&h, "", &cookie).await;
    assert!(html.contains("mchart tone-worse") && html.contains("Goal: 1% or less"));
}

#[tokio::test]
async fn the_curve_and_the_errors_fail_apart() {
    let mut h = harness();
    let cookie = with_errors(&h).await;
    let query = h.state.query.clone();

    h.state.query = query.failing_for_tests(&["END) AS errored"]);
    let html = page(&h, "", &cookie).await;
    assert!(!html.contains("mchart") && html.contains("Could not be read now"));
    assert!(html.contains("new one"));

    h.state.query = query.failing_for_tests(&["AS last_release"]);
    let html = page(&h, "", &cookie).await;
    assert!(html.contains("mchart") && html.contains("Could not be read now"));
    assert!(!html.contains("new one") && !html.contains("No errors in this period"));
    // The API has no list to give: an empty one would read as no error.
    let r = get(&h, "/api/projects/default/errors", None, true).await;
    assert_eq!(r.status(), StatusCode::BAD_REQUEST);
}

/// The failed requests are folded, with their count in sight, and nothing of
/// them is lost (#1344).
#[tokio::test]
async fn the_requests_that_failed_are_folded_with_their_counts() {
    let h = harness();
    let cookie = with_errors(&h).await;
    let failed = |user: &str, hidden: bool| {
        let mut e = event("$request_failed", user, 1, "v2", "");
        e["properties"] = serde_json::json!({
            "$path": "/api/pay", "$method": "GET", "$status": 0, "$hidden": hidden,
        });
        e
    };
    let batch = [failed("ann", false), failed("bob", true)];
    let body = serde_json::json!({ "key": h.key, "batch": batch }).to_string();
    let (status, v) = post(&h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    openlens_server::flush_now(&h.state).unwrap();

    let html = page(&h, "", &cookie).await;
    let folded = html.split("Requests that failed").nth(1).unwrap();
    let (summary, inside) = folded.split_once("</summary>").unwrap();
    assert!(summary.contains("1 in the browser"), "{summary}");
    assert!(
        inside.contains("1 more interrupted by the visitor"),
        "{inside}"
    );
    // Those of the browser are not on the page of the server's errors.
    let html = page(&h, "?origin=server", &cookie).await;
    assert!(!html.contains("interrupted by the visitor"));
}
