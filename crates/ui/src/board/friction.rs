//! A friction group in *What to focus on* (#1060, UI v3 D1): where people
//! struggle across recorded sessions (D-155), ranked among the insights
//! by the engine ([`openlens_engine::Board::focus_cards`]). Its title
//! quotes the element as the app names it (escaped, never trusted); its
//! figure is the sessions touched and how that moved. It reads the last
//! 14 days: recordings are kept 30.

use crate::*;
use openlens_engine::frictions::{Group, MAX_DAYS, Trend};

/// How the sessions touched moved against the 14 days before, in a word
/// or two; none when that is not known.
fn change(g: &Group) -> Option<String> {
    match g.trend {
        Trend::Up if g.before.sessions == 0 => Some("new".into()),
        Trend::Up if g.sessions >= 2 * g.before.sessions => {
            Some(format!("×{}", g.sessions / g.before.sessions.max(1)))
        }
        Trend::Up => Some("up".into()),
        Trend::Down => Some("down".into()),
        Trend::Flat => Some("as before".into()),
        Trend::Unknown => None,
    }
}

/// "34 sessions, new".
fn figure(g: &Group) -> Markup {
    html! {
        strong.num { (compact(g.sessions as i64)) }
        @if g.sessions == 1 { " session" } @else { " sessions" }
        @if let Some(c) = change(g) { ", " (c) }
    }
}

/// Where to go from the card: an example at its moment, and the Pages
/// page's *Where people struggle*.
fn links(pid: &str, f: &Filters, g: &Group) -> Vec<(String, &'static str)> {
    let mut out = Vec::new();
    if let Some(href) = crate::struggle::watch(pid, g) {
        out.push((href, "Watch an example"));
    }
    out.push((
        format!("{}#struggle-h", detail_url(pid, "/pages", f)),
        "Where people struggle",
    ));
    out
}

/// The group as the lead card.
pub(super) fn lead(pid: &str, f: &Filters, g: &Group) -> Markup {
    let page = g.page.as_deref().unwrap_or_default();
    html! {
        article.card.lead {
            div.lead-top {
                span.rank aria-hidden="true" { "01" }
                (super::focus::tag("friction"))
                span.muted.small.mono { (page) }
            }
            div.lead-text {
                h2 { span.sr-only { "Insight 1: " } (crate::struggle::headline(g)) } // no_detail: the actions below
                p.evidence {
                    (compact(g.sessions as i64)) " of " (compact(g.page_sessions as i64))
                    " recorded sessions of " (page) " (" (pct(g.share)) "), "
                    (compact(g.users as i64)) @if g.users == 1 { " person" } @else { " people" }
                    ", in the last " (MAX_DAYS) " days"
                    @if let Some(c) = change(g) { "; " (c) " against the " (MAX_DAYS) " days before" }
                    "."
                }
            }
            div.next {
                (icon("idea"))
                div {
                    strong { "Next step" }
                    p { "Watch an example, find why it does not answer as people expect, and fix it." }
                }
            }
            @if !shared() {
                div.actions {
                    @for (j, (href, label)) in links(pid, f, g).iter().enumerate() {
                        a class=(if j == 0 { "btn primary" } else { "btn ghost" }) href=(href) { (label) }
                    }
                }
            }
        }
    }
}

/// The group as a row of the ranked list, at `rank`.
pub(super) fn row(pid: &str, f: &Filters, rank: usize, g: &Group) -> Markup {
    html! {
        li.row {
            span.rank aria-hidden="true" { (format!("{rank:02}")) }
            div {
                h3 { span.sr-only { "Insight " (rank) ": " } (crate::struggle::headline(g)) }
                div.meta {
                    (super::focus::tag("friction"))
                    span { (figure(g)) " · last " (MAX_DAYS) " days, recorded sessions" }
                }
                @if !shared() {
                    div.links {
                        @for (href, label) in links(pid, f, g) { a href=(href) { (label) } }
                    }
                }
            }
        }
    }
}
