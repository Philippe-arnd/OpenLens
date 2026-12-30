//! The Events page (#1403): the count of its first card, beside a list that
//! does not need it.

use super::*;

async fn with_events() -> (Harness, String) {
    let h = harness();
    let at = |days: i64| (chrono::Utc::now() - chrono::Duration::days(days)).to_rfc3339();
    let sent = |name: &str, who: &str, days: i64| {
        serde_json::json!({"event": name, "distinct_id": who, "timestamp": at(days),
            "properties": {"$pathname": "/pay"}})
    };
    let body = serde_json::json!({"key": h.key, "batch": [
        sent("paid", "ann", 0),
        sent("paid", "ann", 2),
        sent("paid", "bob", 2),
        sent("opened", "bob", 2),
        sent("paid", "old", 60),
    ]});
    let (status, _) = post(&h, "/capture", body.to_string().into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    (h, owner)
}

async fn page(h: &Harness, owner: &str, query: &str) -> String {
    let uri = format!("/p/default/events{query}");
    let r = get(h, &uri, Some(owner), false).await;
    assert_eq!(r.status(), StatusCode::OK, "{uri}");
    body_text(r).await
}

#[tokio::test]
async fn the_card_counts_what_the_filters_keep() {
    let (h, owner) = with_events().await;
    // The last 28 days, today included.
    let html = page(&h, &owner, "?event=paid").await;
    assert!(html.contains("3 times</strong>"), "{html}");
    assert!(html.contains("<code>paid</code>") && html.contains("Show as a table"));
    assert!(html.contains("Today, ") && !html.contains("/people/old\""));
    assert!(html.contains("href=\"/p/default/settings/data\""));
    let html = page(&h, &owner, "?event=paid&person=bob").await;
    assert!(html.contains("1 time</strong>"), "{html}");
    // An older link names its days.
    let html = page(&h, &owner, "?event=paid&days=90").await;
    assert!(html.contains("4 times</strong>"), "{html}");
    assert!(html.contains("/people/old\""));
    let html = page(&h, &owner, "?event=nothing").await;
    assert!(html.contains("None in these days.") && html.contains("Clear the filters"));
    let r = get(&h, "/p/default/events?from=x&to=y", Some(&owner), false).await;
    assert_eq!(r.status(), StatusCode::BAD_REQUEST);
}

/// *Last 7 days* of the filter bar: seven whole days, not the 28 of the page.
#[tokio::test]
async fn the_seven_days_of_the_bar_are_the_ones_read() {
    let (h, owner) = with_events().await;
    let at = (chrono::Utc::now() - chrono::Duration::days(12)).to_rfc3339();
    let body = serde_json::json!({"key": h.key, "batch": [
        {"event": "paid", "distinct_id": "eve", "timestamp": at, "properties": {}},
    ]});
    let (status, _) = post(&h, "/capture", body.to_string().into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let html = page(&h, &owner, "?event=paid").await;
    assert!(html.contains("4 times</strong>"), "{html}");
    assert!(html.contains("/people/eve\""), "{html}");
    // Not today, nor 12 days ago; an older `days` does not replace them.
    for query in ["?event=paid&window=7d", "?event=paid&window=7d&days=90"] {
        let html = page(&h, &owner, query).await;
        assert!(html.contains("2 times</strong>"), "{query}: {html}");
        assert!(!html.contains("/people/eve\""), "{query}: {html}");
        assert!(html.contains("/people/bob\""), "{query}: {html}");
    }
}

#[tokio::test]
async fn without_the_count_the_events_are_there() {
    let (mut h, owner) = with_events().await;
    h.state.query = h.state.query.failing_for_tests(&["AS since FROM"]);
    let html = page(&h, &owner, "?event=paid").await;
    assert!(html.contains("Their count could not be read now"), "{html}");
    assert!(html.contains("/people/ann\"") && html.contains("/people/bob\""));
}
