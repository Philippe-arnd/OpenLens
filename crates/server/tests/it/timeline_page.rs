//! The Timeline page (#1381): what each filter shows, how far back it goes,
//! and the list without the curve.

use super::*;

async fn page(h: &Harness, cookie: &str, query: &str) -> String {
    let path = format!("/p/default/timeline{query}");
    let r = get(h, &path, Some(cookie), false).await;
    assert_eq!(r.status(), StatusCode::OK, "{path}");
    body_text(r).await
}

/// One alert open since yesterday and one that is over, with a release.
async fn seeded() -> Harness {
    let h = harness();
    let (s, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let ago = |days: i64| (chrono::Utc::now() - chrono::Duration::days(days)).timestamp();
    let meta = &h.state.meta;
    let over = meta.start_incident("default", "traffic", ago(6), "No event");
    meta.end_incident(over.unwrap(), ago(4)).unwrap();
    let open = meta.start_incident("default", "down", ago(1), "HTTP 502");
    assert!(open.unwrap() > 0);
    h
}

#[tokio::test]
async fn the_open_alert_alone_is_in_colour_and_the_filter_shows_both() {
    let h = seeded().await;
    let owner = login_cookie(&h).await;
    let html = page(&h, &owner, "?show=alerts").await;
    assert_eq!(html.matches("class=\"tl-line open\"").count(), 1, "{html}");
    assert!(html.contains("App down: HTTP 502"), "{html}");
    assert!(html.contains("Traffic stopped: No event"), "{html}");
    assert!(html.contains("Still open") && html.contains("Until "));
    assert!(!html.contains("first seen"), "{html}");
    assert!(html.contains("Active people, per day"));
}

#[tokio::test]
async fn a_note_of_two_months_ago_is_one_click_away() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let day = chrono::Utc::now() - chrono::Duration::days(60);
    let day = day.format("%Y-%m-%d").to_string();
    let meta = &h.state.meta;
    let note = meta.add_note("default", &day, "owner", "owner", "New prices");
    assert!(note.unwrap() > 0);
    let first = page(&h, &owner, "").await;
    assert!(!first.contains("New prices"), "{first}");
    assert!(first.contains("/p/default/timeline?days=90#changes"));
    assert!(page(&h, &owner, "?days=90").await.contains("New prices"));
}

/// The people of each day cannot be read: the list still comes.
#[tokio::test]
async fn without_its_curve_the_timeline_still_lists_what_changed() {
    let mut h = seeded().await;
    let owner = login_cookie(&h).await;
    let daily = "SELECT day AS date, count(DISTINCT distinct_id) AS n FROM";
    h.state.query = h.state.query.failing_for_tests(&[daily]);
    // The page does not wait for a slow board: it says so, and reads again.
    let mut html = page(&h, &owner, "").await;
    for _ in 0..100 {
        if !html.contains("being counted") {
            break;
        }
        assert!(html.contains("App down: HTTP 502"), "{html}");
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        html = page(&h, &owner, "").await;
    }
    assert!(
        html.contains("Active people: could not be read now"),
        "{html}"
    );
    assert!(html.contains("App down: HTTP 502"), "{html}");
}
