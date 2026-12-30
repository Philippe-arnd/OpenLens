//! The Pages page (#1392): what it searches, orders and adds.

use super::lists::send;
use super::*;

#[tokio::test]
async fn the_pages_are_searched_ordered_and_counted_in_all() {
    let h = harness();
    let map = "features:\n  - key: notes\n    name: Notes\n    entry: { routes: ['/notes/*'] }\n";
    crate::voice::put_map(&h, map).await;
    let view = |p: String| serde_json::json!({ "$pathname": p });
    let mut events = Vec::new();
    // One person saw thirty pages; three people saw one.
    for i in 0..30 {
        for n in 0..4 {
            events.push(("$pageview", "u1", "s1", n + 1, view(format!("/p{i:02}"))));
        }
    }
    for who in ["a", "b", "c"] {
        events.push(("$pageview", who, who, 3, view("/notes/new".into())));
    }
    send(&h, &events).await;
    let owner = login_cookie(&h).await;
    let page = async |query: &str| {
        let uri = format!("/p/default/pages{query}");
        let r = get(&h, &uri, Some(&owner), false).await;
        assert_eq!(r.status(), StatusCode::OK, "{uri}");
        body_text(r).await
    };
    let lines = |html: &str| html.matches("<details class=\"lline\"").count();
    let place =
        |html: &str, path: &str| html.find(&format!("<strong><code>{path}</code></strong>"));

    let html = page("").await;
    assert!(!html.contains(" style="));
    let (shown, new) = (lines(&html), place(&html, "/notes/new").unwrap());
    assert!(shown < 31 && html.contains(&format!("{shown} of 31 pages")));
    assert!(new < place(&html, "/p00").unwrap(), "most people first");
    let more = html.split("class=\"show-more\"").nth(1).unwrap();
    let more = more.split("href=\"").nth(1).unwrap();
    let more = more.split('"').next().unwrap().replace("&amp;", "&");
    let all = page(more.strip_prefix("/p/default/pages").unwrap()).await;
    assert_eq!(lines(&all), 31);
    assert!(!all.contains("class=\"show-more\""));

    let views = page("?sort=views").await;
    assert!(place(&views, "/p00").unwrap() < place(&views, "/notes/new").unwrap_or(usize::MAX));
    let found = page("?search=NOTES").await;
    assert_eq!(lines(&found), 1);
    assert!(place(&found, "/notes/new").is_some());
    assert!(
        page("?search=nothing")
            .await
            .contains("No page viewed in this period has")
    );
    let wrong = get(&h, "/p/default/pages?sort=bad", Some(&owner), false).await;
    assert_eq!(wrong.status(), StatusCode::BAD_REQUEST);
}
