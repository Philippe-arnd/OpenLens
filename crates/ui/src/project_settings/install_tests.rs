//! The tests of the *Install* tab (#1335).

#![allow(clippy::unwrap_used)]
use openlens_engine::commands::setup::{Arrivals, Arrived};

use super::tests::{arrived, card_of, view};
use super::*;

const P: ProjectInfo<'static> = ProjectInfo {
    id: "p1",
    name: "Shop",
    key: "pk_whole_key",
};
const ALL: &str = "Everything arrives.";
const NONE: Arrived = Arrived {
    count: 0,
    last_at: None,
};

fn page(v: &SettingsView<'_>) -> String {
    project_settings(&P, v).into_string()
}

fn of(a: Option<Arrivals>) -> String {
    let mut v = view(SettingsTab::Install);
    v.arrivals = a;
    card_of(&page(&v), "arrives")
}

#[test]
fn everything_arrives_only_when_nothing_expected_is_missing() {
    // No server SDK and no error: nothing is broken.
    let html = of(Some(arrived()));
    assert!(
        html.contains(ALL) && html.contains("Not connected"),
        "{html}"
    );
    let miss = |change: fn(&mut Arrivals)| {
        let mut a = arrived();
        change(&mut a);
        of(Some(a))
    };
    for (html, name) in [
        (miss(|a| a.pages = NONE), "Pages opened"),
        (miss(|a| a.releases = NONE), "Releases"),
        (miss(|a| a.logins = NONE), "Logins (identify)"),
        (miss(|a| a.features = None), "Features seen"),
    ] {
        assert!(!html.contains(ALL), "{name}");
        let said = html.split("Still missing: ").nth(1).unwrap();
        assert!(said[..said.find('<').unwrap()].contains(name), "{html}");
    }
    let html = miss(|a| (a.features, a.map_version) = (None, None));
    assert!(html.contains("openlens-cli features push"), "{html}");
    // Not read is neither everything nor nothing.
    let html = of(None);
    assert!(html.contains("could not be read"));
    assert!(!html.contains(ALL) && !html.contains("missing") && !html.contains("Nothing arrived"));
}

/// Nobody is named on purpose in the anonymous mode (D-332).
#[test]
fn people_measured_anonymously_are_no_missing_login() {
    let mut a = arrived();
    (a.logins, a.with_role) = (NONE, NONE);
    a.anonymous = a.pages;
    let html = of(Some(a));
    assert!(html.contains(ALL) && html.contains("measured anonymously"));
    assert!(!html.contains("Logins (identify)"), "{html}");
}

#[test]
fn each_way_to_connect_has_its_text_with_the_whole_key() {
    for (slug, own) in [
        ("agent", "https://lens.example.com/agents.md"),
        ("script", "/c.js"),
        ("npm", "@openlens-obs/web"),
        ("server", "OPENLENS_KEY="),
    ] {
        let mut v = view(SettingsTab::Install);
        v.via = Via::parse(Some(slug));
        let html = card_of(&page(&v), "connect");
        let text = &html[html.find("id=\"connect-text\"").unwrap()..];
        let text = &text[..text.find("</pre>").unwrap()];
        assert!(text.contains(own) && text.contains(P.key), "{text}");
        let on = html.find("aria-current=\"true\"").unwrap();
        let on = &html[html[..on].rfind("<a ").unwrap()..on];
        assert!(on.contains(&format!("via={slug}#connect")), "{on}");
    }
    assert_eq!(Via::parse(None), Via::Agent);
    assert_eq!(Via::parse(Some("curl")), Via::Agent);
}

#[test]
fn only_an_admin_changes_the_key() {
    let mut v = view(SettingsTab::Install);
    assert!(page(&v).contains("?confirm=rotate"));
    v.admin = false;
    assert!(!page(&v).contains("confirm=rotate"));
}
