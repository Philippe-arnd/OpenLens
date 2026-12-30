//! *Project settings*, Environments (#1422): sorting an address in one
//! click, and what the page says after it.

use super::environments::{capture, page, seeded};
use super::*;

const TAB: &str = "/p/default/settings/environments";

#[tokio::test]
async fn sorting_an_address_says_how_many_events_moved() {
    let h = harness();
    capture(&h, vec![]).await;
    seeded(&h).await;
    for uuid in 1..=3 {
        capture(&h, vec![page("new-shop.example.com", uuid, None)]).await;
    }
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    let html = body_text(get(&h, TAB, Some(&owner), false).await).await;
    assert!(html.contains("Which one is it?"), "{html}");
    let form = "action=rule&host=new-shop.example.com&env=staging&relabel=1";
    let to = post_form_location(&h, TAB, &owner, form).await;
    assert_eq!(to, format!("{TAB}?done=relabelled&moved=3"));
    let html = body_text(get(&h, &to, Some(&owner), false).await).await;
    assert!(html.contains("3 events already sent moved too"), "{html}");
    assert!(!html.contains("Which one is it?"), "nothing left to sort");
}

#[tokio::test]
async fn ignoring_an_address_moves_nothing() {
    let h = harness();
    capture(&h, vec![]).await;
    seeded(&h).await;
    capture(&h, vec![page("copy.example.com", 1, None)]).await;
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    let form = "action=rule&host=copy.example.com&env=ignore";
    let to = post_form_location(&h, TAB, &owner, form).await;
    assert_eq!(to, format!("{TAB}?done=environments"));
    let html = body_text(get(&h, &to, Some(&owner), false).await).await;
    assert!(html.contains("Its events are dropped"), "{html}");
    assert!(
        html.contains("copy.example.com"),
        "what was received stays listed"
    );
}

/// The two lines under the rules open from their link.
#[tokio::test]
async fn the_past_events_and_the_allowed_addresses_open_in_place() {
    let h = harness();
    let owner = login_cookie(&h).await;
    for (key, field) in [("relabel", "name=\"days\""), ("allow", "name=\"allow\"")] {
        let closed = body_text(get(&h, TAB, Some(&owner), false).await).await;
        assert!(!closed.contains(field), "{key}");
        let uri = format!("{TAB}?edit={key}");
        let open = body_text(get(&h, &uri, Some(&owner), false).await).await;
        assert!(open.contains(field), "{key}");
    }
}
