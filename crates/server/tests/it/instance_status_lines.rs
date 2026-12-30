//! *Status page* in the administration (#1428): each line changes one thing.

use super::*;
use openlens_engine::commands::instance_status_page as isp;

const PAGE: &str = "/settings/status-page";

/// A project whose own page is on.
async fn with_page(h: &Harness, owner: &str, name: &str) -> String {
    let id = h.state.meta.create_project(name, None).unwrap().id;
    let uri = format!("/p/{id}/settings/status-page");
    post_form_location(h, &uri, owner, &format!("slug={id}-page")).await;
    post_form_location(h, &uri, owner, "enabled=on").await;
    id
}

fn stored(h: &Harness) -> isp::Settings {
    isp::load(&h.state.meta).unwrap()
}

#[tokio::test]
async fn each_line_changes_only_what_it_shows() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let shop = with_page(&h, &owner, "Shop").await;
    let office = with_page(&h, &owner, "Office").await;
    for id in [&shop, &office] {
        let to = post_form_location(&h, PAGE, &owner, &format!("project={id}&show=on")).await;
        assert_eq!(to, format!("{PAGE}?done=1#line-p-{id}"));
    }
    post_form_location(&h, PAGE, &owner, "enabled=on").await;
    post_form_location(&h, PAGE, &owner, "title=Our+apps").await;
    let form = format!("project={office}&name=Back+office&link=on&place=1");
    post_form_location(&h, PAGE, &owner, &form).await;

    let s = stored(&h);
    assert!(s.enabled);
    assert_eq!(s.title, "Our apps");
    assert_eq!(s.projects[0].name, "Back office");
    assert!(s.projects[0].link);
    assert_eq!(s.projects[1].project, shop);

    let uri = format!("{PAGE}?edit=p-{office}");
    let page = body_text(get(&h, &uri, Some(&owner), false).await).await;
    assert!(page.contains("value=\"Back office\""), "{page}");
    assert!(page.contains("Public here: production."), "{page}");
    // The box that is not ticked takes the link off.
    let form = format!("project={office}&name=Back+office&place=1");
    post_form_location(&h, PAGE, &owner, &form).await;
    assert!(!stored(&h).projects[0].link);
    post_form_location(&h, PAGE, &owner, &format!("project={office}&show=off")).await;
    assert_eq!(stored(&h).projects.len(), 1);
}

#[tokio::test]
async fn a_refused_line_stays_open_and_nothing_changes() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let long = "x".repeat(61);
    let (s, page) = post_form_body(&h, PAGE, &owner, &format!("title={long}")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(
        page.contains(&long) && page.contains("error-summary"),
        "{page}"
    );
    let bare = h.state.meta.create_project("Bare", None).unwrap().id;
    let form = format!("project={bare}&show=on");
    let (s, page) = post_form_body(&h, PAGE, &owner, &form).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(page.contains("no status page that is on"), "{page}");
    assert!(page.contains(&format!("/p/{bare}/settings/sharing#status-page")));
    assert_eq!(stored(&h), isp::Settings::default());
}
