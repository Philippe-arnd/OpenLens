//! Where people struggle (#1062): the friction groups of `frictions.list`
//! (D-155) as rows, on the Pages page and on a feature's page. One row
//! per group: what happened in words, its page, the recorded sessions it
//! touched, its trend against the window before, and the latest example
//! to watch. The texts come from the app's pages: escaped, never trusted.

use maud::{Markup, html};
use openlens_engine::frictions::{BEFORE_FIRST_PAGE, Group, Trend};
use openlens_engine::session_digest::{IDLE_MS, Kind, UTURN_MS};

use crate::{compact, icon};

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

/// The trend against the window before, in a few words, and its tone.
fn trend(g: &Group) -> (String, &'static str) {
    match g.trend {
        Trend::Up if g.before.sessions == 0 => ("▲ new".into(), "bad"),
        Trend::Up if g.sessions >= 2 * g.before.sessions => (
            format!("▲ ×{}", g.sessions / g.before.sessions.max(1)),
            "warn",
        ),
        Trend::Up => ("▲ up".into(), "warn"),
        Trend::Down => ("▼ down".into(), "good"),
        Trend::Flat => ("= same".into(), "muted"),
        Trend::Unknown => ("—".into(), "muted"),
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
                @let (t, tone) = trend(g);
                li {
                    span.what {
                        span.title { (what(g)) }
                        span.lbl { (g.page.as_deref().unwrap_or(BEFORE_FIRST_PAGE)) }
                    }
                    span.n { strong.num { (compact(g.sessions as i64)) } " " span.lbl { @if g.sessions == 1 { "session" } @else { "sessions" } } }
                    span class={ "trend tone-" (tone) } title="Against the window before, of the same length" { (t) }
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
            },
            trend: Trend::Up,
            examples: vec![Example {
                session: "s-1".into(),
                at: "0:42".into(),
                link: "https://elsewhere.example/p/p1/replays/s-1?t=42000".into(),
            }],
            score: 0.0,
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
        // A doubled group says by how much.
        let up = rows("p1", &[group(Kind::Rage, "Pay", 10)], 5).into_string();
        assert!(up.contains("×3"), "{up}");
    }
}
