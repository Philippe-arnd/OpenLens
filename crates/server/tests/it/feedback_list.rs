//! The Feedback page (#1401): its lists, one feature's texts, and what a
//! viewer never gets.

use super::lists::send;
use super::*;

const MAP: &str = "features:\n  - key: export\n    name: Export\n    entry: { routes: ['/export'] }\n  - key: search\n    name: Search\n    entry: { routes: ['/search'] }\n";
const SLOW: &str = "the export takes a whole minute";
const LOST: &str = "my export was empty again";
const FOUND: &str = "the search finds nothing in French";

async fn with_texts() -> Harness {
    let h = harness();
    crate::voice::put_map(&h, MAP).await;
    let said = |page: &str, text: &str| serde_json::json!({"$pathname": page, "$text": text, "$rating": 2});
    send(
        &h,
        &[
            ("$feedback", "u1", "s1", 9, said("/export", SLOW)),
            ("$feedback", "u2", "s2", 8, said("/export", LOST)),
            ("$feedback", "u3", "s3", 7, said("/search", FOUND)),
        ],
    )
    .await;
    h
}

#[tokio::test]
async fn the_features_written_about_then_the_texts_of_one() {
    let h = with_texts().await;
    let owner = login_cookie(&h).await;
    let page = async |query: &str| {
        let uri = format!("/p/default/feedback{query}");
        let r = get(&h, &uri, Some(&owner), false).await;
        assert_eq!(r.status(), StatusCode::OK, "{uri}");
        body_text(r).await
    };
    let all = page("").await;
    assert!(
        all.contains("Export</strong> gets the most texts: 2."),
        "{all}"
    );
    assert!(all.contains("3 texts in the last 30 days") && all.contains("Read all 2"));
    assert!(all.contains("Turn on") && !all.contains(" style="));
    for text in [SLOW, LOST, FOUND] {
        assert!(all.contains(text), "{text}");
    }
    let one = page("?feature=export").await;
    assert!(one.contains("<h1>Export</h1>"), "{one}");
    assert!(one.contains(SLOW) && one.contains(LOST) && !one.contains(FOUND));
    // From page to page, the newest first.
    let first = page("?feature=export&limit=1").await;
    assert!(first.contains(LOST) && !first.contains(SLOW), "{first}");
    let next = first.split("cursor=").nth(1).unwrap();
    let next = &next[..next.find(['"', '&']).unwrap()];
    let second = page(&format!("?feature=export&limit=1&cursor={next}")).await;
    assert!(second.contains(SLOW) && second.contains("Back to the latest"));
    assert!(
        page("?feature=export&theme=gone")
            .await
            .contains("this theme is gone")
    );
}

#[tokio::test]
async fn a_viewer_gets_the_counts_and_no_text_whatever_is_asked() {
    let h = with_texts().await;
    let viewer = invite(
        &h,
        serde_json::json!({"email": format!("vic{}example.test", '@'), "role": "viewer", "projects": ["default"]}),
    )
    .await;
    for query in [
        "",
        "?feature=export",
        "?feature=export&theme=t1",
        "?limit=200",
    ] {
        let uri = format!("/p/default/feedback{query}");
        let r = get(&h, &uri, Some(&viewer), false).await;
        assert_eq!(r.status(), StatusCode::OK, "{uri}");
        let page = body_text(r).await;
        for text in [SLOW, LOST, FOUND] {
            assert!(!page.contains(text), "{uri}");
        }
        assert!(page.contains("Only admins read what users wrote."), "{uri}");
        assert!(page.contains("2 / 5: 2"), "{uri}: {page}");
        assert!(!page.contains("Turn on") && !page.contains("What comes back"));
    }
}
