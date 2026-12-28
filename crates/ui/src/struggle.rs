//! Where people struggle (#1062): the friction groups of `frictions.list`
//! (D-155) as rows, on the Pages page and on a feature's page. One row
//! per group: what happened in words, its page, the recorded sessions it
//! touched, its trend against the window before, and the latest example
//! to watch. The texts come from the app's pages: escaped, never trusted.

use maud::{Markup, html};
use openlens_engine::frictions::{BEFORE_FIRST_PAGE, Group};
use openlens_engine::session_digest::{IDLE_MS, Kind, UTURN_MS};

use crate::{compact, icon, pct};

/// What happened, in words, with the element in bold.
fn what(g: &Group) -> Markup {
    let el = g.element.as_deref().filter(|e| !e.trim().is_empty());
    let secs = UTURN_MS / 1000;
    html! {
        @match (g.kind, el) {
            (Kind::DeadClick, Some(e)) => { "Clicked " b { (e) } ", nothing happened" },
            (Kind::DeadClick, None) => "Clicked, nothing happened",
            (Kind::Rage, Some(e)) => { "Clicked " b { (e) } " again and again" },
            (Kind::Rage, None) => "Clicked again and again",
            (Kind::UTurn, _) => { "Went back within " (secs) " s" },
            (Kind::Correction, Some(e)) => {
                "Corrected " b { (e) }
                @if g.moments >= 2 * g.sessions { " several times" }
            },
            (Kind::Correction, None) => "Corrected a field",
            (Kind::Idle, _) => { "Paused " (IDLE_MS / 1000) " s or more before acting" },
            (Kind::Error, Some(e)) => { "Hit an error: " b { (e) } },
            (Kind::FailedRequest, Some(e)) => { "A request failed: " b { (e) } },
            (Kind::Error | Kind::FailedRequest, None) => "Hit an error",
            (Kind::SearchNoResult, _) => "Searched and found nothing",
            (Kind::Help, Some(e)) => { "Asked for help: " b { (e) } },
            (Kind::Help, None) => "Asked for help",
            _ => "Struggled",
        }
    }
}

/// A group as the title of a board card (#1060): the element in quotes,
/// what it did, and on which page.
pub(crate) fn headline(g: &Group) -> Markup {
    let el = g.element.as_deref().filter(|e| !e.trim().is_empty());
    let page = g.page.as_deref().unwrap_or(BEFORE_FIRST_PAGE);
    html! {
        @match (g.kind, el) {
            (Kind::DeadClick, Some(e)) => { "“" (e) "” does nothing on " (page) },
            (Kind::Rage, Some(e)) => { "“" (e) "” clicked again and again on " (page) },
            (Kind::Correction, Some(e)) => { "“" (e) "” corrected again and again on " (page) },
            (Kind::Error, Some(e)) => { "Error “" (e) "” on " (page) },
            (Kind::FailedRequest, Some(e)) => { "Request “" (e) "” fails on " (page) },
            (Kind::Help, Some(e)) => { "Help asked for with “" (e) "” on " (page) },
            _ => { (what(g)) " on " (page) },
        }
    }
}

/// The share of the page's sessions in the window before and now; `new`
/// when the window before had none, a dash when nothing was recorded then.
fn trend(g: &Group) -> String {
    match g.before.share {
        None => "—".into(),
        Some(_) if g.before.sessions == 0 => "▲ new".into(),
        Some(b) => format!("{} → {}", pct(b), pct(g.share)),
    }
}

/// The player at the group's moment in its latest example, as a link of
/// this dashboard (the engine's link may carry the public address).
pub(crate) fn watch(pid: &str, g: &Group) -> Option<String> {
    let e = g.examples.first()?;
    let at = e.link.rsplit_once("?t=").map(|(_, t)| t);
    Some(match at {
        Some(t) if t.bytes().all(|b| b.is_ascii_digit()) => {
            format!("/p/{pid}/replays/{}?t={t}", crate::url_enc(&e.session))
        }
        _ => format!("/p/{pid}/replays/{}", crate::url_enc(&e.session)),
    })
}

/// The rows of `groups`, at most `max`.
pub(crate) fn rows(pid: &str, groups: &[Group], max: usize) -> Markup {
    html! {
        ul.card.struggle role="list" {
            @for g in groups.iter().take(max) {
                li {
                    span.what {
                        span.title { (what(g)) }
                        span.lbl { (g.page.as_deref().unwrap_or(BEFORE_FIRST_PAGE)) }
                    }
                    span.n { strong.num { (compact(g.sessions as i64)) } " " span.lbl { @if g.sessions == 1 { "session" } @else { "sessions" } } }
                    span class="trend tone-muted" title="The share of its page's recorded sessions: in the window before, of the same length, then now" { (trend(g)) }
                    @if let Some(href) = watch(pid, g) {
                        a.btn.ghost.sm href=(href) title="Play the latest example at that moment" { (icon("play")) "Watch" }
                    }
                }
            }
        }
    }
}

/// The section: its title, its window, then the rows or why there are
/// none. `found` is none when the recordings could not be read, else the
/// groups and the recorded sessions they were read from; `nothing` says
/// there were none of those.
pub(crate) fn section(
    pid: &str,
    days: i64,
    found: Option<(&[Group], usize)>,
    max: usize,
    nothing: &str,
) -> Markup {
    html! {
        section.struggle-sec aria-labelledby="struggle-h" {
            div.sec-head {
                h2 #struggle-h { "Where people struggle" }
                span.lbl { "Last " (days) " days, from recorded sessions" }
            }
            @match found {
                None => p.empty-line { "Not available right now: the recordings could not be read. Reload the page in a moment." },
                Some((_, 0)) => p.empty-line { (nothing) },
                Some(([], n)) => p.empty-line { "No friction in the " (compact(n as i64)) " recorded sessions of the last " (days) " days." },
                Some((groups, _)) => (rows(pid, groups, max)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use openlens_engine::frictions::{Before, Example};

    fn group(kind: Kind, element: &str, before: usize) -> Group {
        Group {
            kind,
            page: Some("/checkout/address".into()),
            page_note: None,
            element: Some(element.into()),
            feature: None,
            feature_from: None,
            sessions: 34,
            users: 30,
            moments: 40,
            page_sessions: 90,
            share: 0.38,
            before: Before {
                sessions: before,
                share: Some(0.0),
                page_sessions: 90,
            },
            difference: Some(0.2),
            interval: Some((0.1, 0.3)),
            p: Some(0.001),
            examples: vec![Example {
                session: "s-1".into(),
                at: "0:42".into(),
                link: "https://elsewhere.example/p/p1/replays/s-1?t=42000".into(),
            }],
        }
    }

    #[test]
    fn a_row_says_what_happened_escapes_the_app_text_and_links_this_dashboard() {
        let groups = [group(Kind::DeadClick, "<b>Continue</b>", 0)];
        let html = section("p1", 14, Some((groups.as_slice(), 90)), 5, "none").into_string();
        assert!(html.contains("Where people struggle"), "{html}");
        assert!(html.contains("&lt;b&gt;Continue&lt;/b&gt;"), "{html}");
        assert!(!html.contains("<b><b>"), "{html}");
        assert!(html.contains("nothing happened"), "{html}");
        assert!(html.contains("▲ new"), "{html}");
        // The player of this dashboard, at the moment; never the engine's
        // absolute address.
        assert!(
            html.contains("href=\"/p/p1/replays/s-1?t=42000\""),
            "{html}"
        );
        assert!(!html.contains("elsewhere.example"), "{html}");
    }

    #[test]
    fn no_row_says_why_rather_than_looking_clean() {
        let unread = section("p1", 14, None, 5, "none").into_string();
        assert!(unread.contains("Not available right now"), "{unread}");
        let none: &[Group] = &[];
        let unrecorded = section("p1", 14, Some((none, 0)), 5, "No recording.").into_string();
        assert!(unrecorded.contains("No recording."), "{unrecorded}");
        let clean = section("p1", 14, Some((none, 12)), 5, "none").into_string();
        assert!(
            clean.contains("No friction in the 12 recorded sessions"),
            "{clean}"
        );
        // A group seen before gives its share then and now.
        let up = rows("p1", &[group(Kind::Rage, "Pay", 10)], 5).into_string();
        assert!(up.contains("0.0% → 38.0%"), "{up}");
    }
}
