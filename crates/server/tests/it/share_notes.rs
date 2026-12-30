//! The Sharing tab after a link was made: the link once, and its note for the
//! team only (#1408).

use super::*;

const TAB: &str = "/p/default/settings/sharing";
const MAKE: &str = "/p/default/settings/share";

/// The random value of the page's share-link form.
fn once(page: &str) -> String {
    let at = page.split(r#"name="once" value=""#).nth(1).unwrap();
    at.split('"').next().unwrap().to_owned()
}

async fn send(h: &Harness, cookie: &str, form: &str) -> axum::http::Response<axum::body::Body> {
    let req = Request::post(MAKE)
        .header("cookie", cookie)
        .header("origin", "http://localhost:8686")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from(form.to_owned()))
        .unwrap();
    router(h.state.clone()).oneshot(req).await.unwrap()
}

#[tokio::test]
async fn the_link_shows_once_and_a_reload_makes_no_second_one() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let page = body_text(get(&h, TAB, Some(&owner), false).await).await;
    assert!(!page.contains(r#"id="share-made""#), "nothing made yet");
    let form = format!("scope=board&note=For+the+partners&once={}", once(&page));

    let r = send(&h, &owner, &form).await;
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(r.headers()["cache-control"], "no-store");
    let page = body_text(r).await;
    assert!(page.contains(r#"id="share-made""#), "{page}");
    assert!(page.contains(openlens_ui::copy_tag()), "Copy works");
    assert!(page.contains("For the partners"), "the team reads the note");
    let token = page.split("/s/").nth(1).unwrap();
    let token = token.split('<').next().unwrap().to_owned();
    assert!(token.starts_with("sh_"), "{token}");

    // The browser's reload sends the same form again.
    let r = send(&h, &owner, &form).await;
    assert_eq!(r.status(), StatusCode::SEE_OTHER);
    assert_eq!(r.headers()["location"], TAB);
    assert_eq!(h.state.meta.share_links("default").unwrap().len(), 1);
    let again = body_text(get(&h, TAB, Some(&owner), false).await).await;
    assert!(!again.contains(&token), "not shown again");
    assert!(again.contains("For the partners"));

    // The next form of that page makes another link.
    let form = format!("scope=board&once={}", once(&page));
    assert_eq!(send(&h, &owner, &form).await.status(), StatusCode::OK);
    assert_eq!(h.state.meta.share_links("default").unwrap().len(), 2);

    let shared = get(&h, &format!("/s/{token}"), None, false).await;
    assert_eq!(shared.status(), StatusCode::OK);
    assert!(!body_text(shared).await.contains("For the partners"));
}

#[tokio::test]
async fn a_refused_note_comes_back_on_its_field() {
    let h = harness();
    let owner = login_cookie(&h).await;
    for bad in ["n".repeat(81), "two%0Alines".to_owned()] {
        let r = send(&h, &owner, &format!("scope=digest&note={bad}")).await;
        assert_eq!(r.status(), StatusCode::BAD_REQUEST, "{bad}");
        let page = body_text(r).await;
        assert!(
            page.contains("A note is one line of at most 80 characters."),
            "{page}"
        );
        assert!(page.contains(r#"id="share-new" popover open"#), "{page}");
        assert!(page.contains(r#"value="digest" checked"#), "{page}");
    }
    assert!(h.state.meta.share_links("default").unwrap().is_empty());
}
