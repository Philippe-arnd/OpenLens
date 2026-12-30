//! The History tab of Next actions (#1332) on the dashboard.

use super::*;

const PAGE: &str = "/p/default/actions/history";

/// A ticket in each state, recorded without a decision.
fn tickets(h: &Harness) {
    let of = |fp: &str, title: &str| {
        serde_json::json!({"fp": fp, "kind": "error", "subject": fp, "title": title,
            "created": "2026-01-02"})
    };
    let mut shipped = of("aaaaaaaaaaaa", "Fix the cart");
    shipped["shipped_in"] = "v2.4|2026-01-05".into();
    let open = of("bbbbbbbbbbbb", "Fix the menu");
    let mut dropped = of("cccccccccccc", "Fix the footer");
    dropped["dropped"] = "not_planned".into();
    let all = serde_json::json!([shipped, open, dropped]).to_string();
    let meta = &h.state.meta;
    meta.set_project_setting("default", "tickets", &all)
        .unwrap();
}

#[tokio::test]
async fn the_filters_count_what_they_show() {
    let h = harness();
    let admin = login_cookie(&h).await;
    let read = async |uri: &str| body_text(get(&h, uri, Some(&admin), false).await).await;
    let html = read(PAGE).await;
    assert!(html.contains("Nothing was decided yet."), "{html}");

    tickets(&h);
    for (state, titles) in [
        ("", vec!["cart", "menu", "footer"]),
        ("?state=under_way", vec!["menu"]),
        ("?state=shipped", vec!["cart"]),
        ("?state=dismissed", vec![]),
        ("?state=dropped", vec!["footer"]),
        // An address with a mistake shows all of them.
        ("?state=nope", vec!["cart", "menu", "footer"]),
        ("?page=nope", vec!["cart", "menu", "footer"]),
    ] {
        let html = read(&format!("{PAGE}{state}")).await;
        for what in ["cart", "menu", "footer"] {
            let shown = html.contains(&format!("Fix the {what}"));
            assert_eq!(shown, titles.contains(&what), "{state} {what}: {html}");
        }
    }
    let html = read(PAGE).await;
    assert!(html.contains("Filed without a decision"), "{html}");
    // Each row opens the page of its action.
    let one = "/p/default/actions/aaaaaaaaaaaa";
    assert!(html.contains(&format!("href=\"{one}\"")), "{html}");
    let html = read(one).await;
    assert!(html.contains("Fix the cart"), "{html}");
}

#[tokio::test]
async fn history_is_a_page_and_never_an_action() {
    let h = harness();
    let admin = login_cookie(&h).await;
    let html = body_text(get(&h, PAGE, Some(&admin), false).await).await;
    assert!(html.contains("aria-current=\"page\">History</a>"), "{html}");
    let list = body_text(get(&h, "/p/default/actions", Some(&admin), false).await).await;
    assert!(list.contains(&format!("href=\"{PAGE}\"")), "{list}");
    // An id is twelve hexadecimal digits.
    let id = openlens_engine::commands::actions::id_of("default", "error", "x");
    assert!(id.len() == 12 && id.chars().all(|c| c.is_ascii_hexdigit()));
}

/// The Tickets page went away (#1336): its address leads here, for a person
/// who only reads too.
#[tokio::test]
async fn the_old_address_of_the_tickets_leads_to_the_history() {
    let h = harness();
    let admin = login_cookie(&h).await;
    let viewer = invite(
        &h,
        serde_json::json!({"email": "viewer\u{40}example.com", "role": "viewer"}),
    )
    .await;
    for who in [&admin, &viewer] {
        let r = get(&h, "/p/default/tickets", Some(who), false).await;
        assert_eq!(r.status(), StatusCode::SEE_OTHER);
        assert_eq!(r.headers()["location"], PAGE);
        let page = get(&h, "/p/default/settings/install", Some(who), false).await;
        let html = body_text(page).await;
        assert!(html.contains("Not connected"), "{html}");
        assert_eq!(html.contains("edit=github"), who == &admin, "{html}");
        // The address of the open line opens nothing for a viewer.
        let edit = "/p/default/settings/install?edit=github";
        let html = body_text(get(&h, edit, Some(who), false).await).await;
        let form = html.contains("/p/default/tickets/target");
        assert_eq!(form, who == &admin, "{html}");
    }
    let target = "/p/default/tickets/target";
    let (s, _) = post_form_body(&h, target, &viewer, "repo=acme%2Fapp").await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, html) = post_form_body(&h, target, &admin, "repo=not-one").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(
        html.contains("value=\"not-one\""),
        "what was typed is kept: {html}"
    );
    let (s, _) = post_form_body(&h, target, &admin, "repo=acme%2Fapp&token=ghp_x").await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let page = get(&h, "/p/default/settings/install", Some(&admin), false).await;
    let html = body_text(page).await;
    assert!(
        html.contains("acme/app") && !html.contains("ghp_x"),
        "{html}"
    );
}
