//! The lines of Home beside its two cards (#1316): what needs someone now,
//! each shown only when it applies, and at the end, how many decisions wait
//! and when the app was last analysed.

use crate::*;

/// The open incidents: how many, and of which kinds.
fn incidents(pid: &str, s: &openlens_engine::commands::alerts::Status) -> Markup {
    let mut kinds: Vec<&str> = Vec::new();
    for (rule, _, _) in &s.open {
        let k = crate::live_screens::incident_kind(rule);
        if !kinds.contains(&k) {
            kinds.push(k);
        }
    }
    kinds.truncate(3);
    let n = s.open.len();
    html! {
        @if n > 0 {
            p.alert role="status" {
                strong { @if n == 1 { "1 incident is open" } @else { (n) " incidents are open" } }
                ": " (kinds.join(", ")) "."
                @if !shared() { " " a href={ "/p/" (url_enc(pid)) "/uptime" } { "Open Uptime" } }
            }
        }
    }
}

/// The alert channels that failed their last messages (#800): their names
/// are the team's, so never on a shared page.
fn channels(pid: &str, failing: &[String]) -> Markup {
    html! {
        @if !failing.is_empty() && !shared() {
            p.alert role="status" {
                strong { "Alerts were not delivered" } " to " (failing.join(", ")) ". "
                a href={ "/p/" (url_enc(pid)) "/settings/alerts#channels" } { "Check the channels" }
            }
        }
    }
}

/// The required setup steps left; the server gives them to admins only.
fn setup(pid: &str, steps: Option<(usize, usize)>) -> Markup {
    html! {
        @if let Some((done, total)) = steps.filter(|(done, total)| done < total && !shared()) {
            p.notice role="status" {
                (icon("alert")) " " (done) " of " (total) " required setup steps are done. "
                a href={ "/p/" (url_enc(pid)) "/setup" } { "Finish the setup" }
            }
        }
    }
}

/// What needs someone now: nothing when nothing does.
pub(super) fn notices(pid: &str, b: &Board) -> Markup {
    html! {
        @if let Some(s) = &b.alerts {
            (incidents(pid, s))
            (channels(pid, &s.failing_channels))
            @if !shared() { (crate::rules_page::stopped_notice(pid, s.stopped_alerts)) }
        }
        (setup(pid, b.setup))
    }
}

/// From which day changes show, while the data are too young for them.
pub(super) fn compares_from(b: &Board) -> Markup {
    let from = b.window.as_ref().and_then(|w| w.compares_from.as_deref());
    html! {
        @if let Some(day) = from {
            p.muted.small { "Changes show from " (super::states::day(day)) ", once there are two periods to compare." }
        }
    }
}

/// The last line: the decisions that wait, the last analysis, and where to
/// go. `waiting`: how many next actions wait for a decision.
pub(super) fn last_line(pid: &str, f: &Filters, b: &Board, waiting: Option<usize>) -> Markup {
    let a = &b.analysed;
    let goals = &b.in_flight;
    let no_goal = goals.goals.is_empty() && !goals.goals_unread;
    let nothing_yet = a.last_analysis.is_none() && a.unavailable.is_none() && no_goal;
    html! {
        section.card.home-card.last-line aria-label="Next actions" {
            p {
                @match waiting.filter(|n| *n > 0 && !shared()) {
                    Some(1) => { strong { "1 decision waits for you." } " " }
                    Some(n) => { strong { (n) " decisions wait for you." } " " }
                    None => {}
                }
                span.muted.small { (crate::analysed::last(a.last_analysis.as_ref(), a.unavailable.is_some())) "." }
                @if nothing_yet { " No goal is set: with one, its number shows in colour." }
            }
            @if !shared() {
                @if nothing_yet { a.btn href={ "/p/" (url_enc(pid)) "/goals" } { "Set a goal" } }
                @else { a.small.mlink href=(detail_url(pid, "/actions", f)) { "Next actions" } }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{full, page, shared_page};
    use super::*;
    use openlens_engine::analysed::Analysed;
    use openlens_engine::commands::alerts::Status;

    fn status(open: &[&str], failing: &[&str]) -> Status {
        Status {
            state: "up",
            since: None,
            open: open
                .iter()
                .map(|r| ((*r).to_owned(), 1_700_000_000, "cause".to_owned()))
                .collect(),
            maintenance: Vec::new(),
            failing_channels: failing.iter().map(|c| (*c).to_owned()).collect(),
            last_event: None,
            stopped_alerts: 0,
        }
    }

    /// One line for each thing that needs someone, and none on a quiet day.
    #[test]
    fn a_line_shows_only_when_it_applies() {
        let quiet = Board {
            alerts: Some(status(&[], &[])),
            setup: Some((5, 5)),
            ..full()
        };
        assert!(notices("p1", &quiet).into_string().is_empty());
        let b = Board {
            alerts: Some(Status {
                stopped_alerts: 7,
                ..status(&["down", "job:backup:failed", "job:mail:failed"], &["#ops"])
            }),
            setup: Some((3, 5)),
            ..full()
        };
        let html = page(&b);
        for said in [
            "3 incidents are open",
            ": down, job.",
            "Alerts were not delivered",
            "#ops",
            "7 alerts stopped with the upgrade",
            "3 of 5 required setup steps are done.",
        ] {
            assert!(html.contains(said), "{said}: {html}");
        }
        for href in ["/p/p1/uptime", "/settings/alerts#channels", "/p/p1/setup"] {
            assert!(html.contains(href), "{href}: {html}");
        }
        // Behind a share link: what is wrong with the app, not the team's
        // own business.
        let html = shared_page(&b);
        assert!(html.contains("3 incidents are open"), "{html}");
        for theirs in ["#ops", "stopped with the upgrade", "setup steps", "/uptime"] {
            assert!(!html.contains(theirs), "{theirs}: {html}");
        }
    }

    /// The last line says what waits, and when and by whom the app was
    /// analysed: by nobody named, on a shared page.
    #[test]
    fn the_last_line_says_what_waits_and_the_last_analysis() {
        let b = full();
        let f = Filters::default();
        let line = |b: &Board, n| last_line("p1", &f, b, n).into_string();
        assert!(line(&b, Some(1)).contains("1 decision waits for you."));
        assert!(line(&b, Some(4)).contains("4 decisions wait for you."));
        for none in [None, Some(0)] {
            assert!(!line(&b, none).contains("wait"), "{none:?}");
        }
        let said = line(&b, None);
        assert!(said.contains("Last analysis: 27 Dec 2026, by claude"));
        assert!(said.contains("/p/p1/actions?"), "{said}");
        let shared = shared_page(&b);
        assert!(shared.contains("Last analysis: 27 Dec 2026"), "{shared}");
        assert!(!shared.contains("claude"), "{shared}");
    }

    /// Neither an analysis nor a goal: both are said, and the way to a goal.
    /// What could not be read is not "none".
    #[test]
    fn a_new_project_is_led_to_a_goal() {
        let f = Filters::default();
        let mut b = Board {
            analysed: Analysed::default(),
            ..full()
        };
        let html = last_line("p1", &f, &b, None).into_string();
        assert!(html.contains("Not analysed yet"), "{html}");
        assert!(html.contains("/p/p1/goals") && html.contains("Set a goal"));
        b.in_flight.goals_unread = true;
        let html = last_line("p1", &f, &b, None).into_string();
        assert!(!html.contains("Set a goal"), "{html}");
    }
}
