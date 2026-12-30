//! The About page of the administration (#438, #551, #1431): what runs
//! here, whether a newer version is out, and what to read.

use super::*;
use crate::draw::Tone;
use crate::replay_story::when;
use crate::rows::{SettingRow, setting_rows, state};
use crate::setting_line::card_head;

const REPO: &str = "https://github.com/Philippe-arnd/OpenLens";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What the page says of this server.
pub struct AboutView<'a> {
    /// Its public address.
    pub address: &'a str,
    /// When it started.
    pub since: chrono::DateTime<chrono::Utc>,
    /// The reader's time zone.
    pub tz: &'a str,
}

/// The state of the version, in a word and its tone.
fn standing(c: &UpdateCheck) -> (Tone, &'static str) {
    match &c.newer {
        Some(u) if u.security => (Tone::Worse, "Security update"),
        Some(_) => (Tone::Close, "Update available"),
        None if c.off => (Tone::Quiet, "Checks turned off"),
        None if c.failed => (Tone::Close, "Could not check"),
        None if c.checked_at.is_some() => (Tone::Better, "Up to date"),
        None => (Tone::Quiet, "Not checked yet"),
    }
}

/// When the check ran, and whether it worked (#1415).
fn said(c: &UpdateCheck, tz: &str) -> String {
    let at = c
        .checked_at
        .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
        .map(|t| when(t, tz));
    match (c.off, c.failed, at) {
        (true, ..) => {
            "OPENLENS_UPDATE_CHECK is off: this server does not look for newer versions".into()
        }
        (_, true, Some(at)) => {
            format!("The last check got no answer from GitHub. The last one that worked: {at}")
        }
        (_, true, None) => {
            "GitHub did not answer. No check has worked since this server started".into()
        }
        (_, false, Some(at)) => format!("Checked {at}, once a day"),
        (_, false, None) => "The first check runs a minute after the server starts".into(),
    }
}

/// The notes of the newer version when there is one, else of the one that
/// runs.
fn notes(c: &UpdateCheck) -> String {
    let tag = c.newer.as_ref().map(|u| u.tag.as_str());
    let tag = tag.map_or_else(|| format!("v{VERSION}"), str::to_owned);
    format!("{REPO}/releases/tag/{tag}")
}

/// A file of the source, as it is in the version that runs.
fn doc(path: &str) -> String {
    format!("{REPO}/blob/v{VERSION}/{path}")
}

fn page(v: &AboutView<'_>, check: &UpdateCheck) -> Markup {
    let (tone, word) = standing(check);
    let checked = said(check, v.tz);
    let link = |href: &str, what: &str| html! { a.btn.ghost.sm href=(href) { "Read" span.sr-only { ": " (what) } } };
    let read = [
        (
            "Guide for coding agents",
            "How to connect an app and read its numbers",
            "/agents.md".to_owned(),
        ),
        (
            "What each number means",
            "Every measure, and how it is counted. On GitHub",
            doc("docs/kpis.md"),
        ),
        (
            "Privacy",
            "What is collected, and what never is. On GitHub",
            doc("docs/privacy.md"),
        ),
        (
            "Source code",
            "Open source, on GitHub",
            format!("{REPO}/tree/v{VERSION}"),
        ),
        (
            "Security policy",
            "How to report a problem. On GitHub",
            doc("SECURITY.md"),
        ),
    ];
    let rows: Vec<SettingRow<'_>> = read
        .iter()
        .map(|(label, about, href)| SettingRow {
            label,
            value: html! { (about) },
            note: "",
            action: link(href, label),
        })
        .collect();
    layout(
        "About",
        None,
        html! {
            (crate::page_head::admin_head(html! { "What runs here, and what to read about it." }))
            @if let Some(u) = check.newer.as_ref().filter(|u| u.security) {
                p.alert role="alert" { strong { "Security update " (u.tag) "." } " It closes holes that are public now: update this server soon. " a href=(notes(check)) { "Read its notes on GitHub" } }
            }
            section.card.wide aria-labelledby="about-h" {
                (card_head("about-h", "This server", None, html! {}))
                (setting_rows(&[
                    SettingRow {
                        label: "Version",
                        value: html! {
                            (VERSION) " " (state(word, tone))
                            @if let Some(u) = &check.newer { " " (u.tag) }
                        },
                        note: &checked,
                        action: html! { a.btn.ghost.sm href=(notes(check)) { "Notes" span.sr-only { " of the version, on GitHub" } } },
                    },
                    SettingRow {
                        label: "Address",
                        value: html! { (v.address) },
                        note: "",
                        action: html! {},
                    },
                    SettingRow {
                        label: "Running since",
                        value: html! { (when(v.since, v.tz)) },
                        note: "One program, one folder of data",
                        action: html! {},
                    },
                ]))
            }
            section.card.wide aria-labelledby="read-h" {
                (card_head("read-h", "Read more", None, html! {}))
                (setting_rows(&rows))
            }
        },
    )
}

/// Administration → About.
pub fn about(v: &AboutView<'_>) -> Markup {
    page(v, &crate::update_check())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_state_of_the_update_check_has_its_words() {
        let checked = UpdateCheck {
            checked_at: Some(1_800_000_000),
            ..UpdateCheck::default()
        };
        let failed = UpdateCheck {
            failed: true,
            ..checked.clone()
        };
        let off = UpdateCheck {
            off: true,
            ..UpdateCheck::default()
        };
        let newer = |security| UpdateCheck {
            newer: Some(Update {
                tag: "v9.0.0".into(),
                security,
            }),
            ..failed.clone()
        };
        assert_eq!(standing(&checked).1, "Up to date");
        assert_eq!(standing(&failed).1, "Could not check");
        assert_eq!(standing(&off).1, "Checks turned off");
        assert_eq!(standing(&UpdateCheck::default()).1, "Not checked yet");
        // A check that fails never hides an update that is known.
        assert_eq!(standing(&newer(false)).1, "Update available");
        assert_ne!(standing(&newer(true)).1, standing(&newer(false)).1);
        assert!(notes(&newer(false)).ends_with("/v9.0.0"));
        assert!(notes(&checked).ends_with(&format!("/v{VERSION}")));
        for c in [&checked, &failed, &newer(false)] {
            assert!(
                said(c, "UTC").contains("15 Jan 2027"),
                "when: {}",
                said(c, "UTC")
            );
        }
        assert_ne!(said(&checked, "UTC"), said(&failed, "UTC"));
        assert!(said(&off, "UTC").contains("OPENLENS_UPDATE_CHECK"));
    }

    #[test]
    fn the_page_reads_the_docs_of_the_version_that_runs() {
        let v = AboutView {
            address: "https://lens.example.com",
            since: chrono::Utc::now(),
            tz: "UTC",
        };
        let html = page(&v, &UpdateCheck::default()).into_string();
        assert!(html.contains("https://lens.example.com") && html.contains("today at"));
        assert!(!html.contains("/main/") && !html.contains("role=\"alert\""));
        for file in ["docs/kpis.md", "docs/privacy.md", "SECURITY.md"] {
            assert!(html.contains(&format!("/blob/v{VERSION}/{file}")), "{file}");
        }
        // Each link that leaves the server says where it goes.
        for link in html
            .split("<div class=\"srow\"")
            .skip(1)
            .filter(|r| r.contains(REPO))
        {
            assert!(link.contains("GitHub"), "{link}");
        }
        let newer = |security| UpdateCheck {
            newer: Some(Update {
                tag: "v9.0.0".into(),
                security,
            }),
            ..UpdateCheck::default()
        };
        let loud = page(&v, &newer(true)).into_string();
        assert!(loud.contains("role=\"alert\"") && loud.contains("v9.0.0"));
        assert!(
            !page(&v, &newer(false))
                .into_string()
                .contains("role=\"alert\"")
        );
    }
}
