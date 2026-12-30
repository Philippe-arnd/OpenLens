//! The Flags page (#1397): its lines, its switches, and an effect that could
//! not be read.

use super::environments::api;
use super::*;

async fn with_a_flag() -> (Harness, String) {
    let h = harness();
    let body = serde_json::json!({"key": "editor", "description": "The new editor",
        "enabled": true, "rollout": 20, "roles": ["admin"]});
    let (status, v) = api(&h, "PUT", "/api/projects/default/flags/editor", Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let owner = login_cookie(&h).await;
    (h, owner)
}

/// The `seen` mark in a page.
fn seen(page: &str) -> String {
    let rest = page.split("name=\"seen\" value=\"").nth(1).unwrap();
    rest.split('"').next().unwrap().to_owned()
}

#[tokio::test]
async fn one_press_turns_a_flag_off_and_an_old_page_is_refused() {
    let (h, owner) = with_a_flag().await;
    let uri = "/p/default/flags";
    let page = body_text(get(&h, uri, Some(&owner), false).await).await;
    assert!(
        page.contains("1 on, 0 off") && page.contains("The new editor"),
        "{page}"
    );
    assert!(page.contains("20%") && page.contains("Nobody with it"));
    assert!(page.contains("aria-label=\"Flag editor\"") && !page.contains(" style="));

    let one = "/p/default/flags/editor";
    let off = format!("seen={}", seen(&page));
    assert_eq!(
        post_form(&h, one, &owner, &off).await,
        StatusCode::SEE_OTHER
    );
    let page = body_text(get(&h, uri, Some(&owner), false).await).await;
    assert!(page.contains("0 on, 1 off"), "{page}");
    assert!(page.contains("20%"), "the rollout is kept");
    // The page from before the change.
    let (status, html) = post_form_body(&h, one, &owner, &off).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{html}");
}

#[tokio::test]
async fn a_viewer_reads_the_flags_without_a_switch() {
    let (h, _) = with_a_flag().await;
    let viewer = invite(
        &h,
        serde_json::json!({"email": format!("vic{}example.test", '@'), "role": "viewer", "projects": ["default"]}),
    )
    .await;
    let page = body_text(get(&h, "/p/default/flags", Some(&viewer), false).await).await;
    assert!(page.contains("editor") && !page.contains("role=\"switch\""));
    let one = "/p/default/flags-edit?key=editor";
    let page = body_text(get(&h, one, Some(&viewer), false).await).await;
    assert!(page.contains("admin") && page.contains("20%"), "{page}");
}

#[tokio::test]
async fn without_the_effects_the_flags_and_their_switches_are_there() {
    let (mut h, owner) = with_a_flag().await;
    h.state.query = h.state.query.failing_for_tests(&["flag_set"]);
    let r = get(&h, "/p/default/flags", Some(&owner), false).await;
    assert_eq!(r.status(), StatusCode::OK);
    let page = body_text(r).await;
    assert!(page.contains("The effects could not be read now"), "{page}");
    assert!(page.contains("aria-label=\"Flag editor\"") && page.contains("Not read"));
    let off = format!("seen={}", seen(&page));
    let one = "/p/default/flags/editor";
    assert_eq!(
        post_form(&h, one, &owner, &off).await,
        StatusCode::SEE_OTHER
    );
}
