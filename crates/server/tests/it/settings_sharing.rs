//! *Project settings*, Sharing (#1421): each line of the status page saves
//! its own part.

use super::*;

const SAVE: &str = "/p/default/settings/status-page";

#[tokio::test]
async fn each_line_of_the_status_page_saves_its_own_part() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let public = || {
        let h = &h;
        async move { get(h, "/status/shop", None, false).await.status() }
    };
    // Without an address nothing is published.
    let (status, html) = post_form_body(&h, SAVE, &owner, "enabled=on").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(html.contains("Choose the page"), "{html}");
    assert_eq!(
        post_form(&h, SAVE, &owner, "slug=shop").await,
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        public().await,
        StatusCode::NOT_FOUND,
        "an address publishes nothing"
    );
    let names = "shows=1&name%3Aproduction=Web+shop&rt%3Aproduction=on";
    for body in ["enabled=on", names, "link=on"] {
        assert_eq!(
            post_form(&h, SAVE, &owner, body).await,
            StatusCode::SEE_OTHER,
            "{body}"
        );
        assert_eq!(public().await, StatusCode::OK, "{body} leaves it on");
    }
    let page = body_text(get(&h, "/status/shop", None, false).await).await;
    assert!(page.contains("Web shop"));
    // Its address changes, and the rest stays.
    post_form(&h, SAVE, &owner, "slug=boutique").await;
    let page = body_text(get(&h, "/status/boutique", None, false).await).await;
    assert!(page.contains("Web shop"));
    post_form(&h, SAVE, &owner, "enabled=off").await;
    let gone = get(&h, "/status/boutique", None, false).await.status();
    assert_eq!(gone, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_refused_address_reopens_its_line() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let (status, html) = post_form_body(&h, SAVE, &owner, "slug=No+way").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let line = &html[html.find("id=\"line-address\"").unwrap()..];
    let line = &line[..line.find("</form>").unwrap()];
    assert!(
        line.contains("href=\"#status-slug\"") && line.contains("value=\"No way\""),
        "{line}"
    );
    // The dialog of a new link is not the form that failed.
    assert!(!html.contains("id=\"share-new\" popover open"));
}
