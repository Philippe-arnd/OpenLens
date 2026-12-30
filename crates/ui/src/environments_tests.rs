//! The *Environments* tab as a reader sees it (#1422).

use super::*;
use openlens_engine::commands::status_page::EnvironmentState;
use openlens_engine::environments::{Alias, Monitor, Rule};

fn row(environment: &str, host: &str, events: i64) -> HostRow {
    HostRow {
        environment: environment.into(),
        host: host.into(),
        events,
        first_seen: "2026-11-20 08:00:00".into(),
        since_before: false,
        last_seen: "2026-11-26 01:54:22".into(),
        rule: None,
    }
}

fn some() -> Environments {
    Environments {
        days: 30,
        hosts: vec![
            row("production", "shop.example.com", 900),
            row("production", "www.example.com", 100),
            row("staging", "staging.example.com", 50),
            row("unknown", "new.example.com", 7),
        ],
        rules: vec![Rule {
            host: "*.preview.example.com".into(),
            env: "preview".into(),
        }],
        unclassified: vec!["new.example.com".into()],
        aliases: vec![Alias {
            from: "live-eu".into(),
            to: "production".into(),
        }],
        hidden: vec![],
        monitors: vec![Monitor {
            env: "staging".into(),
            url: "https://staging.example.com".into(),
            level: LOG.into(),
        }],
    }
}

fn shown(v: &crate::SettingsView<'_>, e: &Environments) -> String {
    tab("/p/p1/settings", v, e).into_string()
}

fn view() -> crate::SettingsView<'static> {
    crate::project_settings::tests::view(crate::SettingsTab::Environments)
}

/// The line of the environment `name`.
fn line<'a>(html: &'a str, name: &str) -> &'a str {
    let at = html.find(&format!("<strong>{name}</strong>")).unwrap();
    let rest = &html[at..];
    &rest[..rest.find("class=\"lrow\"").unwrap_or(rest.len())]
}

#[test]
fn one_click_sorts_an_address_and_ignoring_it_asks_first() {
    let html = shown(&view(), &some());
    let card = crate::project_settings::tests::card_of(&html, "env-sort");
    assert!(card.contains("1 address</strong> is not sorted"), "{card}");
    assert!(card.contains("7 events since"), "{card}");
    // The two usual answers post at once, and move what was sent.
    for env in ["production", "staging"] {
        let field = format!(r#"name="env" value="{env}""#);
        let form = card.split("<form").find(|f| f.contains(&field)).unwrap();
        assert!(form.contains(r#"name="relabel" value="1""#), "{form}");
    }
    // Ignoring is in a dialog that says what stays.
    let dialog = crate::components::tests::dialog_of(&html, "sort-ignore-0");
    assert!(dialog.contains("What was received stays"), "{dialog}");
    assert!(dialog.contains(r#"name="env" value="ignore""#), "{dialog}");
    let before = &card[..card.find("<dialog").unwrap()];
    assert!(!before.contains("ignore\""), "not without the dialog");
}

#[test]
fn past_ten_addresses_the_rest_is_counted_and_reachable() {
    let mut e = some();
    e.unclassified = (0..13).map(|i| format!("a{i}.example.com")).collect();
    let mut v = view();
    let html = shown(&v, &e);
    assert!(html.contains("3 more to sort") && !html.contains("sort-ignore-10"));
    v.edit = Some("addresses");
    let html = shown(&v, &e);
    assert!(html.contains("sort-ignore-12") && !html.contains("more to sort"));
}

#[test]
fn an_environment_says_its_addresses_its_check_and_its_alerts() {
    let mut v = view();
    v.env_states = vec![EnvironmentState {
        environment: "production".into(),
        state: "operational",
        since: None,
        last_check: None,
    }];
    let mut e = some();
    let html = shown(&v, &e);
    let html = &html[html.find("id=\"environments\"").unwrap()..];
    let production = line(html, "production");
    assert!(production.contains("shop.example.com") && production.contains("www.example.com"));
    assert!(production.contains("Up<") && production.contains("All of them"));
    assert!(production.contains("<svg") && !production.contains("env-more"));
    let staging = line(html, "staging");
    assert!(staging.contains("None sent") && staging.contains("Stop checking it"));
    assert!(line(html, "unknown").contains("count nowhere"));
    assert!(line(html, "unknown").contains("Not checked"));
    e.monitors[0].level = NOTIFY.into();
    let html = shown(&v, &e);
    let html = &html[html.find("id=\"environments\"").unwrap()..];
    assert!(line(html, "staging").contains("All of them"));
}

#[test]
fn the_rules_are_one_list_and_two_lines_open_in_place() {
    let mut v = view();
    let e = some();
    let card = |v: &crate::SettingsView<'_>| {
        crate::project_settings::tests::card_of(&shown(v, &e), "env-rules")
    };
    let closed = card(&v);
    assert!(
        closed.contains("*.preview.example.com") && closed.contains("live-eu, sent by the app")
    );
    assert_eq!(closed.matches(">Remove</button>").count(), 2);
    assert!(closed.contains("?edit=relabel#line-relabel") && !closed.contains("name=\"days\""));
    v.edit = Some("relabel");
    assert!(card(&v).contains("name=\"days\""));
}

/// A reader who may not wire the app reads the page and changes nothing.
#[test]
fn a_viewer_has_nothing_to_press() {
    let mut v = view();
    v.wire = false;
    let html = shown(&v, &some());
    assert!(html.contains("new.example.com") && html.contains("live-eu"));
    assert!(!html.contains("<form") && !html.contains("popovertarget=\"env-more"));
}
