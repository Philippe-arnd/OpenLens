//! People › Audience (#1349): the people of a period, new, back or gone, and
//! the parts that fail without the others.

use super::home_blocks::page_with;
use super::*;

/// The people of a project just made are known a moment after its first
/// events: a page before that counts them as visitors.
const KNOWN: &str = "active people, 2 before";

/// A visit of `user`, `days` ago, two seconds before a whole day.
fn visit(name: &str, user: &str, days: i64) -> serde_json::Value {
    let at = chrono::Utc::now() - chrono::Duration::days(days) - chrono::Duration::seconds(2);
    serde_json::json!({
        "event": name, "distinct_id": user, "session_id": format!("s-{user}-{days}"),
        "timestamp": at.to_rfc3339(), "properties": { "$pathname": "/" },
    })
}

async fn send(h: &Harness, events: Vec<serde_json::Value>) {
    let body = serde_json::json!({ "key": h.key, "batch": events }).to_string();
    let (status, v) = post(h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    openlens_server::flush_now(&h.state).unwrap();
}

async fn page(h: &Harness, query: &str, cookie: &str) -> String {
    let r = get(
        h,
        &format!("/p/default/audience{query}"),
        Some(cookie),
        false,
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);
    body_text(r).await
}

/// Does the list hold a line of `who`?
fn lists(html: &str, who: &str) -> bool {
    html.contains(&format!("class=\"lline\" href=\"/p/default/people/{who}\""))
}

/// ann came in both periods of 28 days, bob in this one only, cat in the one
/// before only.
fn three() -> Vec<serde_json::Value> {
    [("ann", 40), ("ann", 3), ("bob", 3), ("cat", 40)]
        .into_iter()
        .flat_map(|(who, days)| [visit("$identify", who, days), visit("$pageview", who, days)])
        .collect()
}

#[tokio::test]
async fn the_audience_lists_the_people_of_a_state() {
    let h = harness();
    send(&h, three()).await;
    let cookie = login_cookie(&h).await;
    let html = page_with(&h, "/p/default/audience", &cookie, KNOWN).await;
    assert!(lists(&html, "ann") && lists(&html, "bob") && !lists(&html, "cat"));
    assert!(html.contains("Who came and who left") && html.contains("How often they come"));
    assert!(!html.contains(" style="));
    // The address that the home uses.
    let html = page(&h, "?state=left", &cookie).await;
    assert!(lists(&html, "cat") && !lists(&html, "ann"), "{html}");
    let html = page(&h, "?search=BO", &cookie).await;
    assert!(lists(&html, "bob") && !lists(&html, "ann"), "{html}");
    // What cannot be searched is said, and the drawings stay.
    let long = "x".repeat(300);
    let html = page(&h, &format!("?search={long}"), &cookie).await;
    assert!(html.contains("search is longer than") && html.contains("Who came and who left"));
}

#[tokio::test]
async fn an_app_without_a_login_counts_its_visitors() {
    let h = harness();
    send(&h, vec![visit("$pageview", "v1", 3)]).await;
    let cookie = login_cookie(&h).await;
    let html = page(&h, "", &cookie).await;
    assert!(html.contains("active visitor, 0 before"), "{html}");
    assert!(html.contains("does not say who is logged in"), "{html}");
}

#[tokio::test]
async fn a_list_that_cannot_be_read_leaves_the_drawings() {
    let mut h = harness();
    send(&h, three()).await;
    let cookie = login_cookie(&h).await;
    h.state.query = h
        .state
        .query
        .failing_for_tests(&["coalesce(bit_or(used), 0) AS used"]);
    let html = page_with(&h, "/p/default/audience", &cookie, KNOWN).await;
    assert_eq!(html.matches("Could not be read now").count(), 1, "{html}");
}
