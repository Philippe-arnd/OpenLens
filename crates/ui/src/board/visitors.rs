//! The board's Visitors block (#709, D-111): the anonymous traffic of the
//! window, per entry page and per channel (top 10 each), with sessions,
//! bounce rate and signup rate. Shown only when the window has anonymous
//! sessions: a project where everyone logs in never sees it. A share link
//! shows the channels only: it names no page of the app (D-281). Plain
//! tables, no script.

use crate::*;
use openlens_engine::visitors::VisitorRow;

/// One table: the entry pages or the channels.
fn table(id: &str, title: &str, first: &str, rows: &[VisitorRow], signups: bool) -> Markup {
    html! {
        div.stack {
            h3 id=(id) { (title) }
            div.scroll {
                table aria-labelledby=(id) {
                    thead { tr {
                        th scope="col" { (first) }
                        (th_num("Visitors"))
                        (th_num("Bounce"))
                        @if signups { (th_num("Signup rate")) }
                    } }
                    tbody {
                        @for r in rows {
                            tr {
                                th scope="row" { span.mono { (r.value) } }
                                td.num title={ (compact(r.sessions)) " sessions" } { (compact(r.visitors)) }
                                td.num { (pct(r.bounce_rate())) }
                                @if signups { td.num title={ (compact(r.signed_up)) " signed up" } { (pct(r.signup_rate())) } }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The Visitors block, when the window has anonymous sessions.
pub(super) fn visitors(b: &Board) -> Markup {
    let Some(v) = b.visitors.as_ref() else {
        return html! {};
    };
    let period = super::period(b, "in the last 30 days");
    let bounce = v.bounces as f64 / v.sessions.max(1) as f64;
    let signups = !super::few_people(b);
    let channels = table(
        "visit-channels",
        "Channels",
        "Channel",
        &v.channels,
        signups,
    );
    html! {
        section.card.pad.stack aria-labelledby="visit-h" {
            div.section-head {
                h2 id="visit-h" { "Visitors" }
                span.small.muted {
                    (compact(v.sessions)) " anonymous sessions " (period) ", " (pct(bounce)) " bounced"
                }
            }
            @if shared() {
                (channels)
            } @else {
                div.split {
                    (table("visit-pages", "Entry pages", "Page", &v.pages, signups))
                    (channels)
                }
            }
            p.muted.small {
                "An anonymous session is one sent before login. "
                @if shared() { "Its channel is that of its first page view. " }
                @else { "Its entry page is its first page view, its channel that page's landing. " }
                @if signups { "Signup rate: visitors linked by identify to an account created in the period ÷ visitors, a lower bound (a signup on another device leaves no link). " }
                "Top 10"
                @if !shared() { " each" }
                "."
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{full, page, shared_page};
    use super::*;
    use openlens_engine::visitors::Visitors;

    /// D-281: what a stranger with the link reads is how many came and from
    /// where, never which pages the app has.
    #[test]
    fn a_share_link_keeps_the_channels_and_names_no_entry_page() {
        let row = |value: &str| VisitorRow {
            value: value.into(),
            sessions: 30,
            visitors: 20,
            bounces: 6,
            signed_up: 2,
        };
        let b = Board {
            visitors: Some(Visitors {
                sessions: 30,
                bounces: 6,
                pages: vec![row("/internal/margins")],
                channels: vec![row("search")],
            }),
            ..full()
        };
        let html = page(&b);
        assert!(
            html.contains("Entry pages") && html.contains("/internal/margins"),
            "{html}"
        );
        let shared = shared_page(&b);
        assert!(
            shared.contains("visit-channels") && shared.contains(">search<"),
            "{shared}"
        );
        for gone in ["/internal", "visit-pages", "ntry page"] {
            assert!(!shared.contains(gone), "{gone}: {shared}");
        }
    }
}
