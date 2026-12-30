//! The tests of the list of channels (#1418).

#![allow(clippy::unwrap_used)]
use openlens_engine::commands::alert_channels::{Severity, Shown};

use super::*;

fn sent(rule: &str, status: Option<i64>) -> AlertDelivery {
    AlertDelivery {
        at: 1_700_000_000,
        project: "p1".into(),
        rule: rule.into(),
        attempt: 1,
        status,
        error: (status != Some(200)).then(|| "refused by the service".to_owned()),
        excerpt: None,
    }
}

fn channel(id: i64, label: &str, project: Option<&str>, log: Vec<AlertDelivery>) -> ChannelView {
    ChannelView {
        id,
        project: project.map(str::to_owned),
        kind: "webhook".into(),
        target: "hooks.slack.com/…abcd".into(),
        label: label.into(),
        delivery: Shown {
            format: "slack".into(),
            detected: true,
            chat_id: None,
            headers: Vec::new(),
            key_set: false,
            routing: Routing::default(),
        },
        inherited: false,
        active: true,
        created_at: 0,
        log,
        failed_in_a_row: 0,
    }
}

fn page_of(channels: Vec<ChannelView>, open: Option<i64>) -> String {
    let listing = Listing {
        inherit: None,
        channels,
    };
    let v = ChannelsCard {
        listing: &listing,
        action: "/settings/alerts/channels".into(),
        project: None,
        admin: true,
        pending: None,
        projects: &[("p1".to_owned(), "Shopfront".to_owned())],
        failed: None,
        open,
        timezone: "UTC",
    };
    alert_channels_page(&v, None).into_string()
}

/// The line of the channel `id`.
fn line_of(html: &str, id: i64) -> &str {
    let at = html.find(&format!("id=\"channel-{id}\"")).unwrap();
    let rest = &html[at..];
    &rest[..rest.find("</summary>").unwrap()]
}

#[test]
fn the_state_and_the_sentence_come_from_the_last_message() {
    let html = page_of(
        vec![
            channel(1, "prod", None, vec![sent("down", Some(200))]),
            channel(
                2,
                "support",
                None,
                vec![sent("down", Some(404)), sent("down", Some(200))],
            ),
            channel(3, "", None, vec![]),
            channel(4, "phone", None, vec![sent("test", None)]),
        ],
        None,
    );
    assert!(line_of(&html, 1).contains("Works"));
    assert!(line_of(&html, 2).contains("Failed"));
    let unused = line_of(&html, 3);
    assert!(
        unused.contains("Not used yet") && unused.contains("Slack"),
        "{unused}"
    );
    let said: Vec<&str> = html.split("class=\"said").skip(1).collect();
    assert_eq!(said.len(), 2);
    assert!(said[0].contains("support") && said[0].contains("the address no longer exists"));
    assert!(said[1].contains("phone") && said[1].contains("no answer"));
}

#[test]
fn a_refusal_is_in_words_and_an_unknown_code_as_it_is() {
    let of = |status| refusal(&sent("down", status));
    assert_eq!(of(Some(410)), of(Some(404)));
    assert_eq!(of(Some(403)), "the key was refused");
    assert_eq!(of(Some(502)), "the service did not work");
    assert_eq!(of(None), "no answer");
    assert_eq!(of(Some(429)), "HTTP 429");
}

#[test]
fn the_routing_is_said_whole() {
    let mut r = Routing::default();
    assert_eq!(routing_words(&r), "Everything");
    r.rules = vec!["down".into()];
    assert_eq!(routing_words(&r), "Only when an app is down");
    // Nothing of it is left out when no short sentence covers it.
    r.rules.push("jobs".into());
    r.environments = vec!["staging".into()];
    r.min_severity = Severity::Warning;
    (r.resolutions, r.quiet_hours) = (false, false);
    let all = routing_words(&r);
    for part in [
        "App down",
        "Job",
        "staging",
        "Warnings",
        "when it ends",
        "quiet hours",
    ] {
        assert!(all.contains(part), "{part}: {all}");
    }
}

#[test]
fn a_projects_own_channels_are_apart_with_its_name_and_a_link() {
    let mut limited = channel(1, "ops", None, vec![]);
    limited.delivery.routing.projects = vec!["p1".into()];
    let html = page_of(vec![limited, channel(2, "duty", Some("p1"), vec![])], None);
    let own = html.find("Channels of one project").unwrap();
    assert!(html.find("id=\"channel-1\"").unwrap() < own);
    assert!(html.find("id=\"channel-2\"").unwrap() > own);
    for id in [1, 2] {
        assert!(line_of(&html, id).contains("Shopfront"), "{id}");
    }
    assert!(html[own..].contains("href=\"/p/p1/settings/alerts\""));
}

#[test]
fn one_line_opens_on_its_actions() {
    let html = page_of(
        vec![channel(1, "a", None, vec![]), channel(2, "b", None, vec![])],
        Some(2),
    );
    assert_eq!(html.matches("<details class=\"lline\"").count(), 2);
    let head = |id| {
        let at = html.find(&format!("id=\"channel-{id}\"")).unwrap();
        &html[at..at + html[at..].find('>').unwrap()]
    };
    assert!(!head(1).contains("open") && head(2).contains("open"));
    let line = &html[html.find("id=\"channel-2\"").unwrap()..];
    for part in [
        "/2/test\"",
        "/2/edit\"",
        "confirm=remove&amp;item=2",
        "Messages sent (0)",
    ] {
        assert!(line.contains(part), "{part}");
    }
}

/// A project tests a channel of the administration, and changes its own.
#[test]
fn a_project_does_not_change_what_it_inherits() {
    let mut inherited = channel(1, "ops", None, vec![]);
    inherited.inherited = true;
    let listing = Listing {
        inherit: Some(true),
        channels: vec![channel(2, "own", Some("p1"), vec![]), inherited],
    };
    let mut v = ChannelsCard {
        listing: &listing,
        action: "/p/p1/settings/alerts/channels".into(),
        project: Some("p1"),
        admin: true,
        pending: None,
        projects: &[],
        failed: None,
        open: None,
        timezone: "UTC",
    };
    let html = alert_channels_card(&v).into_string();
    assert!(html.contains("/channels/2/edit") && !html.contains("/channels/1/edit"));
    assert!(html.contains("/channels/1/test") && html.contains("From the administration"));
    v.admin = false;
    let html = alert_channels_card(&v).into_string();
    assert!(!html.contains("<form") && html.contains("own"), "{html}");
}
