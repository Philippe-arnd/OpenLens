//! The About page of the administration.

use super::*;

/// The tag of the version: its tone and its words.
fn standing(c: &UpdateCheck) -> (&'static str, &'static str) {
    match &c.newer {
        Some(u) if u.security => ("bad", "Security update"),
        Some(_) => ("warn", "Update available"),
        None if c.off => ("muted", "Checks turned off"),
        None if c.failed => ("warn", "Could not check"),
        None if c.checked_at.is_some() => ("good", "Up to date"),
        None => ("muted", "Not checked yet"),
    }
}

/// When the check ran, and whether it worked (#1415).
fn said(c: &UpdateCheck) -> String {
    let at = c
        .checked_at
        .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
        .map(|d| d.format("%Y-%m-%d %H:%M UTC").to_string());
    match (c.off, c.failed, at) {
        (true, ..) => {
            "OPENLENS_UPDATE_CHECK is off: this server does not look for newer versions.".into()
        }
        (_, true, Some(at)) => {
            format!("The last check got no answer from GitHub. The last one that worked: {at}.")
        }
        (_, true, None) => {
            "GitHub did not answer. No check has worked since this server started.".into()
        }
        (_, false, Some(at)) => format!("Checked on {at}. OpenLens checks once a day."),
        (_, false, None) => "The first check runs a minute after the server starts.".into(),
    }
}

/// Administration → About (#438, #551): the version, whether a newer
/// one is out (a tag says it besides the line), and where the docs are.
pub fn about() -> Markup {
    let check = crate::update_check();
    let (tone, word) = standing(&check);
    layout(
        "About",
        None,
        html! {
            div.heading { div {
                h1 { "Administration" }
                p.muted { "What runs here, for the whole install." }
            } }
            section.card.wide.about aria-labelledby="about-h" {
                div.section-head {
                    h2 #about-h { (icon("idea")) "About" }
                    span class={ "tag tone-" (tone) } { @if tone == "good" { (icon("task")) } @else if tone != "muted" { (icon("alert")) } (word) }
                }
                dl.facts {
                    dt { "Version" } dd { "OpenLens " (env!("CARGO_PKG_VERSION")) }
                    dt { "Updates" } dd {
                        @if let Some(u) = &check.newer { (crate::update_notice(u)) " " }
                        (said(&check))
                    }
                }
                div.actions {
                    a.btn href="/agents.md" { "Wiring guide for agents" }
                    a.btn href="https://github.com/Philippe-arnd/OpenLens/tree/main/docs" { "Documentation" }
                    a.btn href="https://github.com/Philippe-arnd/OpenLens/blob/main/SECURITY.md" { "Security policy" }
                }
            }
        },
    )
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
        assert_ne!(standing(&newer(true)), standing(&newer(false)));
        for c in [&checked, &failed, &newer(false)] {
            assert!(said(c).contains("2027-01-15"), "when: {}", said(c));
        }
        assert_ne!(said(&checked), said(&failed));
        assert!(said(&off).contains("OPENLENS_UPDATE_CHECK"));
    }
}
