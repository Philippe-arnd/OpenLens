//! *Project settings*, General (#1417): each line saves its own field, and a
//! refused one comes back open.

use super::*;

const PAGE: &str = "/p/default/settings";

async fn page(h: &Harness, uri: &str, cookie: &str) -> String {
    body_text(get(h, uri, Some(cookie), false).await).await
}

#[tokio::test]
async fn a_line_saves_its_field_and_leaves_the_other() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let meta = &h.state.meta;
    let address = || meta.project_setting("default", "app_url").unwrap();
    // The page was opened, then somebody else set the address.
    page(&h, "/p/default/settings?edit=name", &owner).await;
    meta.set_project_setting("default", "app_url", "https://shop.example.com")
        .unwrap();
    let s = post_form(&h, PAGE, &owner, "name=Renamed%20shop").await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    assert_eq!(address().as_deref(), Some("https://shop.example.com"));
    let body = "app_url=https%3A%2F%2Fnew.example.com%2Fhome";
    assert_eq!(
        post_form(&h, PAGE, &owner, body).await,
        StatusCode::SEE_OTHER
    );
    let html = page(&h, PAGE, &owner).await;
    assert!(html.contains("<dd>Renamed shop</dd>") && html.contains("https://new.example.com"));
    // Emptied on purpose: detected again.
    assert_eq!(
        post_form(&h, PAGE, &owner, "app_url=").await,
        StatusCode::SEE_OTHER
    );
    assert!(address().unwrap_or_default().is_empty());
}

#[tokio::test]
async fn a_refused_line_comes_back_open_with_what_was_typed() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let long = "x".repeat(200);
    for (body, field, typed) in [
        ("app_url=shop".to_owned(), "project-url", "shop"),
        (format!("name={long}"), "project-name", long.as_str()),
    ] {
        let (s, html) = post_form_body(&h, PAGE, &owner, &body).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{field}");
        assert!(html.contains(&format!("id=\"{field}-error\"")), "{html}");
        assert!(html.contains(&format!("value=\"{typed}\"")), "{field}");
    }
    let name = h.state.meta.project("default").unwrap().unwrap().name;
    assert_ne!(name, long);
}

#[tokio::test]
async fn left_is_saved_in_the_map_and_refused_out_of_its_limits() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let map = "version: 1\nfeatures:\n  - key: notes\n    name: Notes\n    success: saved\n    entry: { routes: ['/notes'] }\n";
    crate::voice::put_map(&h, map).await;
    let left = "/p/default/settings/left";
    let (s, html) = post_form_body(&h, left, &owner, "days=soon&seen=1").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(html.contains("left-days-error") && html.contains("value=\"soon\""));
    let version = h.state.meta.feature_map("default").unwrap().unwrap().0;
    let body = format!("days=30&seen={version}");
    assert_eq!(
        post_form(&h, left, &owner, &body).await,
        StatusCode::SEE_OTHER
    );
    let html = page(&h, PAGE, &owner).await;
    assert!(html.contains("No activity for 30 days"), "{html}");
    // The page that was open before is not of this version any more.
    let body = format!("days=60&seen={version}");
    assert_eq!(
        post_form(&h, left, &owner, &body).await,
        StatusCode::BAD_REQUEST
    );
    let html = page(&h, PAGE, &owner).await;
    assert!(html.contains("No activity for 30 days"));
}
