//! The tests of the *Sharing* tab (#1421).

#![allow(clippy::unwrap_used)]
use super::tests::{card_of, inputs, view};
use super::*;
use crate::{StatusComponentRow, StatusPageCard};

const P: ProjectInfo<'static> = ProjectInfo {
    id: "p1",
    name: "Shop",
    key: "pk_test",
};

fn link(id: &str, ends_in: Option<i64>) -> openlens_meta::ShareLink {
    openlens_meta::ShareLink {
        id: id.into(),
        project: "p1".into(),
        scope: "digest".into(),
        environment: "staging".into(),
        release: Some("2.4.0".into()),
        embed: Some("https://intranet.example.com".into()),
        expires_at: ends_in.map(|s| chrono::Utc::now().timestamp() + s),
        created_at: 0,
        created_by: "Philippe".into(),
        note: "For the investors".into(),
    }
}

fn page(v: &SettingsView<'_>) -> String {
    project_settings(&P, v).into_string()
}

#[test]
fn an_ended_link_is_not_counted_as_open() {
    let mut v = view(SettingsTab::Sharing);
    v.shares = vec![link("a", None), link("b", Some(3600)), link("c", Some(-60))];
    let html = card_of(&page(&v), "share");
    assert!(html.contains("2 links</strong> are open"), "{html}");
    let ended = html.find("id=\"ended\"").unwrap();
    let at = |id: &str| html.find(&format!("item={id}\"")).unwrap();
    assert!(at("a") < ended && at("b") < ended && at("c") > ended);
    assert!(html[ended..].contains("Remove…") && !html[..ended].contains("Remove…"));
    // What a line says of its link.
    for part in [
        "Weekly digest",
        "2.4.0",
        "For the investors",
        "No end date",
        "intranet",
        "Philippe",
        "staging",
    ] {
        assert!(html[..ended].contains(part), "{part}");
    }
    v.admin = false;
    let html = card_of(&page(&v), "share");
    assert!(html.contains("Admins make") && !html.contains("investors"));
}

fn status(slug: &str, enabled: bool) -> StatusPageCard {
    StatusPageCard {
        enabled,
        slug: slug.into(),
        url: (!slug.is_empty()).then(|| format!("https://lens.example.com/status/{slug}")),
        components: vec![StatusComponentRow {
            environment: "production".into(),
            name: "Web app".into(),
            shown: true,
            response_time: true,
        }],
        link: false,
        address: Some("https://shop.example.com".into()),
        admin: true,
    }
}

/// Nothing is made public by choosing the address.
#[test]
fn the_switch_asks_for_an_address_first() {
    let mut v = view(SettingsTab::Sharing);
    v.status_page = Some(status("", false));
    let html = card_of(&page(&v), "status-page");
    assert!(!html.contains("<form") && html.contains("edit=address#line-address"));
    v.edit = Some("address");
    let html = card_of(&page(&v), "status-page");
    assert_eq!(inputs(&html).len(), 1, "the address alone: {html}");
    assert!(html.contains("name=\"slug\"") && !html.contains("enabled"));
}

#[test]
fn the_page_opens_from_here_only_while_it_is_on() {
    let mut v = view(SettingsTab::Sharing);
    for on in [false, true] {
        v.status_page = Some(status("shop", on));
        let html = card_of(&page(&v), "status-page");
        assert_eq!(html.contains("Open the page"), on);
        let next = if on { "off" } else { "on" };
        assert!(html.contains(&format!("name=\"enabled\" value=\"{next}\"")));
        assert!(html.contains("https://shop.example.com public"), "{html}");
        assert!(html.contains("Web app"));
    }
    let card = StatusPageCard {
        admin: false,
        ..status("shop", true)
    };
    (v.status_page, v.admin) = (Some(card), false);
    let html = card_of(&page(&v), "status-page");
    assert!(!html.contains("<form") && !html.contains(">Edit<") && html.contains("On"));
}
