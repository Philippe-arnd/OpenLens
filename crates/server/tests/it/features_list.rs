//! The Features page (#1361): each feature with its use and the changes to
//! its code, and what it says when a part is not known.

use super::feature_tabs::seeded;
use super::*;

async fn page(h: &Harness, uri: &str) -> (StatusCode, String) {
    let owner = login_cookie(h).await;
    let r = get(h, uri, Some(&owner), false).await;
    (r.status(), body_text(r).await)
}

#[tokio::test]
async fn the_list_has_every_feature_of_the_map_and_leads_to_the_map() {
    let h = seeded().await;
    let (status, html) = page(&h, "/p/default/features?window=rolling").await;
    assert_eq!(status, StatusCode::OK, "{html}");
    assert!(html.contains("<h1>Features</h1>"), "{html}");
    for has in [
        "2 features",
        // A line opens its feature with the filters in use.
        "href=\"/p/default/features/reading?env=production&amp;window=rolling\"",
        "href=\"/p/default/features/edit?",
        "href=\"/p/default/map\"",
        // No repository is linked: the reason, and where to link it.
        "no GitHub repository is linked",
        "href=\"/p/default/settings/install#others\"",
        "The changes to its code are not known.",
        // The other order keeps the period.
        "order=changed&amp;window=rolling",
    ] {
        assert!(html.contains(has), "{has}: {html}");
    }
    let (status, _) = page(&h, "/p/default/features?window=rolling&order=changed").await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn without_a_map_the_page_has_a_text_for_the_agent_and_an_unread_map_says_so() {
    let h = harness();
    let (status, html) = page(&h, "/p/default/features").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("push_feature_map"), "{html}");
    h.state.meta.lose_table_for_tests("feature_maps").unwrap();
    let (status, html) = page(&h, "/p/default/features").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(html.contains("The feature map could not be read"), "{html}");
    assert!(!html.contains("push_feature_map"), "{html}");
}
