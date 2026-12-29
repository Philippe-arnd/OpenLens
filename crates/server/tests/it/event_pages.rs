//! The pager of the Events page.

use super::*;

/// The link of the pager to the next page.
fn next_of(html: &str, label: &str) -> Option<String> {
    let end = html.find(&format!(">{label}<"))?;
    let start = html[..end].rfind("href=\"")? + "href=\"".len();
    let link = &html[start..];
    Some(link[..link.find('"')?].replace("&amp;", "&"))
}

#[tokio::test]
async fn the_events_page_reaches_every_event_of_one_second() {
    let h = harness();
    // An import: more events than a page, all of the same second.
    let at = (chrono::Utc::now() - chrono::Duration::hours(1)).to_rfc3339();
    let batch: Vec<_> = (0..150)
        .map(|i| {
            serde_json::json!({"event": "imported", "distinct_id": "u1", "timestamp": at,
                "properties": {"$pathname": format!("/row-{i}-")}})
        })
        .collect();
    let body = serde_json::json!({"key": h.key, "batch": batch});
    let (status, _) = post(&h, "/capture", body.to_string().into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    for (sort, label) in [
        ("time", "Older"),
        ("event", "Next 100"),
        ("person", "Next 100"),
    ] {
        let first = format!("/p/default/events?event=imported&sort={sort}");
        let one = body_text(get(&h, &first, Some(&owner), false).await).await;
        let next = next_of(&one, label).unwrap();
        assert!(next.contains("event=imported"), "{next}");
        let two = body_text(get(&h, &next, Some(&owner), false).await).await;
        for i in 0..150 {
            let row = format!("/row-{i}-");
            assert!(one.contains(&row) != two.contains(&row), "{sort}: {row}");
        }
        assert!(next_of(&two, label).is_none(), "{sort}: the list ends");
    }
}
