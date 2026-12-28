//! Searches with no result and help asked for (#1104, D-220), on the Pages
//! page and on a feature's page. Shown only when there are some: an app
//! that sends none sees nothing new. What people searched is for admins; a
//! viewer gets the counts.

use maud::{Markup, html};
use openlens_engine::searches::Searches;

use crate::{compact, icon, local_time, th_num};

/// The section, or nothing when no search failed and nobody asked for
/// help. `places` adds the table by page (the Pages page).
pub(crate) fn section(x: &Searches, places: bool, tz: &str) -> Markup {
    if x.is_empty() {
        return html! {};
    }
    let s = |n: i64| if n == 1 { "" } else { "s" };
    html! {
        section.card.wide aria-labelledby="searches-h" {
            h2 #searches-h { (icon("search")) "Searches with no result, and help" }
            p.muted.small {
                "Last " (x.days) " days: "
                @if x.searches > 0 {
                    (compact(x.no_result)) " of " (compact(x.searches)) " search" @if x.searches != 1 { "es" } " found nothing"
                    @if x.people > 0 { " (" (compact(x.people)) " " (if x.people == 1 { "person" } else { "people" }) ")" }
                }
                @if x.searches > 0 && x.help > 0 { "; " }
                @if x.help > 0 { "help was asked for " (compact(x.help)) " time" (s(x.help)) }
                "."
            }
            @if places && !x.places.is_empty() {
                table.plain {
                    thead { tr { th { "Page" } th { "Feature" } (th_num("No result")) (th_num("Searches")) (th_num("Help")) } }
                    tbody { @for p in &x.places {
                        tr {
                            td { code { (p.page.as_deref().unwrap_or("—")) } }
                            td { (p.feature.as_deref().unwrap_or("—")) }
                            td.num { (compact(p.no_result)) }
                            td.num { (compact(p.searches)) }
                            td.num { (compact(p.help)) }
                        }
                    } }
                }
            }
            @if x.no_result > 0 {
                @if !x.texts {
                    p.muted.small { "Only admins read what users searched." }
                } @else if x.top.is_empty() {
                    p.muted.small { "No text came with these searches." }
                } @else {
                    table.plain {
                        thead { tr { th { "Searched" } (th_num("Times")) (th_num("People")) th { "Last" } } }
                        tbody { @for t in &x.top {
                            tr {
                                td { (t.text) }
                                td.num { (compact(t.searches)) }
                                td.num { (compact(t.people)) }
                                td.mono { (local_time(&t.last, tz, false)) }
                            }
                        } }
                    }
                    p.muted.small {
                        "The searches that found nothing most often. Texts are removed after 90 days; the counts stay."
                        @if x.capped { " Read from the latest " (compact(openlens_engine::searches::MAX_ROWS as i64)) "." }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openlens_engine::searches::{Place, SearchText};

    fn found() -> Searches {
        Searches {
            days: 30,
            searches: 9,
            no_result: 4,
            people: 3,
            help: 2,
            places: vec![Place {
                page: Some("/orders".into()),
                no_result: 4,
                searches: 9,
                help: 2,
                ..Place::default()
            }],
            ..Searches::default()
        }
    }

    #[test]
    fn nothing_shows_without_a_search_or_a_help_click() {
        let calm = Searches {
            searches: 12,
            ..Searches::default()
        };
        assert!(section(&calm, true, "UTC").into_string().is_empty());
    }

    #[test]
    fn texts_are_escaped_and_a_viewer_gets_the_counts() {
        let viewer = section(&found(), true, "UTC").into_string();
        assert!(viewer.contains("Only admins read"), "{viewer}");
        assert!(viewer.contains("/orders"), "{viewer}");
        let admin = Searches {
            texts: true,
            top: vec![SearchText {
                text: "<b>refund</b>".into(),
                searches: 4,
                people: 3,
                last: "2026-12-01T10:00:00".into(),
            }],
            ..found()
        };
        let html = section(&admin, false, "UTC").into_string();
        assert!(html.contains("&lt;b&gt;refund"), "{html}");
        assert!(!html.contains("Only admins read"), "{html}");
        assert!(!html.contains("/orders"), "{html}");
    }
}
