//! The About page of the administration.

use super::*;

/// Administration → About (#438, #551): the version, whether a newer
/// one is out (a tag says it besides the line), and where the docs are.
pub fn about() -> Markup {
    let update = crate::update_available();
    let (tone, word) = match &update {
        Some(u) if u.security => ("bad", "Security update"),
        Some(_) => ("warn", "Update available"),
        None => ("good", "Up to date"),
    };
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
                    span class={ "tag tone-" (tone) } { (icon(if tone == "good" { "task" } else { "alert" })) (word) }
                }
                dl.facts {
                    dt { "Version" } dd { "OpenLens " (env!("CARGO_PKG_VERSION")) }
                    dt { "Updates" } dd {
                        @match &update {
                            Some(u) => (crate::update_notice(u)),
                            None => "Up to date, as far as the last daily check knows.",
                        }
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
