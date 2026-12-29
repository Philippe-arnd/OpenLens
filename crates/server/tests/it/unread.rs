//! #1186: what the metadata store cannot read is not shown as nothing.
//! `/flags` answers an error, so a browser keeps the flags it had; a share
//! link does not look expired, and the settings do not look unset.

use super::*;

async fn flags(h: &Harness, key: &str) -> axum::response::Response {
    get(h, &format!("/flags?key={key}&distinct_id=u1"), None, false).await
}

#[tokio::test]
async fn flags_that_cannot_be_read_are_an_error_not_an_empty_list() {
    let h = harness();
    assert_eq!(flags(&h, &h.key).await.status(), StatusCode::OK);
    let unknown = flags(&h, "pk_nope").await;
    assert_eq!(unknown.status(), StatusCode::UNAUTHORIZED);
    for table in ["projects", "flags", "surveys", "feature_maps"] {
        let h = harness();
        h.state.meta.lose_table_for_tests(table).unwrap();
        let r = flags(&h, &h.key).await;
        assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE, "{table}");
        assert_eq!(r.headers()["access-control-allow-origin"], "*", "{table}");
        assert_eq!(r.headers()["cache-control"], "no-store", "{table}");
        let body: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
        assert!(body.get("flags").is_none(), "{table}: {body}");
    }
}

/// The address of a new link to the board.
pub(super) async fn board_link(h: &Harness) -> String {
    let owner = login_cookie(h).await;
    let form = "scope=board&days=30";
    let (s, page) = post_form_body(h, "/p/default/settings/share", &owner, form).await;
    assert_eq!(s, StatusCode::OK);
    let token = page.split("/s/").nth(1).unwrap();
    let token = token.split([' ', '<', '&', '"']).next().unwrap();
    format!("/s/{token}")
}

#[tokio::test]
async fn a_shared_board_says_what_it_could_not_read_and_is_not_kept() {
    let h = harness();
    let (s, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let link = board_link(&h).await;
    h.state.meta.lose_table_for_tests("flags").unwrap();
    // Twice: the first one was not kept.
    for _ in 0..2 {
        let r = get(&h, &link, None, false).await;
        assert_eq!(r.status(), StatusCode::OK, "the rest of the board shows");
        assert_eq!(r.headers()["cache-control"], "no-store");
        let html = body_text(r).await;
        assert!(html.contains("The flags could not be read now"), "{html}");
        assert!(!html.contains("no such table"), "never why");
    }
    h.state.meta.lose_table_for_tests("share_links").unwrap();
    let r = get(&h, &link, None, false).await;
    assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE);
    let html = body_text(r).await;
    assert!(!html.contains("expired") && !html.contains("no such table"));
}

#[tokio::test]
async fn settings_that_cannot_be_read_do_not_look_unset() {
    for (table, tab) in [("share_links", "sharing"), ("feature_maps", "install")] {
        let h = harness();
        let owner = login_cookie(&h).await;
        let page = format!("/p/default/settings/{tab}");
        let before = get(&h, &page, Some(&owner), false).await;
        assert_eq!(before.status(), StatusCode::OK, "{tab}");
        h.state.meta.lose_table_for_tests(table).unwrap();
        let r = get(&h, &page, Some(&owner), false).await;
        assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE, "{tab}");
        assert!(body_text(r).await.contains("could not be read now"));
    }
}
