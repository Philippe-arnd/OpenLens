//! In flight (#617): next to the usage chart, whether the last actions
//! worked. Three rows: the goals and how far along they are (or the
//! Goals page's suggested target), the tickets the agent filed from
//! findings and recorded (D-166) with the release that shipped them and
//! what the finding on them says,
//! and the flags running with their cohort result. An empty row says how
//! the loop works in one sentence and offers one action; when all three
//! are empty, one row says it for the three. A part that could not be read
//! says so, and never why. On a share link
//! the actions and the issue links, which need a login, are left out, and a
//! ticket is its number: its title is the team's (D-333).

use crate::features::difference_words;
use crate::*;
use openlens_engine::commands::in_flight::{GoalProgress, InFlight, Measured, Running, Stage};

/// The card.
pub(super) fn in_flight(pid: &str, b: &Board) -> Markup {
    let d = &b.in_flight;
    html! {
        section.card.pad aria-labelledby="loop-h" {
            div.section-head {
                h2 id="loop-h" { "In flight" } // no_detail: each row links to its own page
                span.muted.small { "Act, then compare" }
            }
            div.loop {
                @if !d.unread() && d.goals.is_empty() && d.more_goals == 0 && d.suggestion.is_none() && d.tickets.is_empty() && d.flags.is_empty() {
                    (nothing_yet(pid))
                } @else {
                    (goals(pid, d))
                    (tickets(pid, b))
                    (flags(pid, b))
                }
            }
        }
    }
}

/// Nothing in flight at all: one row, one sentence, the three actions,
/// instead of three empty rows each explaining itself (~60 words that
/// read the same every visit).
fn nothing_yet(pid: &str) -> Markup {
    html! {
        div.loop-item {
            span.chip-icon { (icon("flag")) }
            div {
                b { "Nothing in flight yet" }
                p.muted.small { "Set a goal, ask your agent to file a card as an issue, or run a flag: each shows here with its effect." }
                @if !shared() {
                    div.actions {
                        a.btn.sm href={ "/p/" (pid) "/goals#set-goal-h" } { "Set goal" }
                        a.btn.sm href={ "/p/" (pid) "/tickets" } { "Tickets" }
                        a.btn.sm href={ "/p/" (pid) "/flags" } { "Flags" }
                    }
                }
            }
        }
    }
}

/// One row: its icon, its title and body, and at most one action (not
/// on a share link).
fn row(glyph: &str, title: &str, body: Markup, action: Option<(String, &str)>) -> Markup {
    html! {
        div.loop-item {
            span.chip-icon { (icon(glyph)) }
            div {
                b { (title) }
                (body)
            }
            @if let (false, Some((href, label))) = (shared(), action) {
                a.btn.sm href=(href) { (label) }
            }
        }
    }
}

/// The row of a part (`what`) that could not be read.
fn unread(glyph: &str, title: &str, what: &str, href: String) -> Markup {
    row(
        glyph,
        title,
        html! { p.muted.small { "The " (what) " could not be read now." } },
        Some((href, title)),
    )
}

/// "and 2 more", under a list cut at three.
fn more(n: usize) -> Markup {
    html! { @if n > 0 { p.muted.small { "And " (n) " more." } } }
}

fn status_tag(status: &str) -> Markup {
    let tone = match status {
        "reached" => "good",
        "missed" => "bad",
        _ => "info",
    };
    html! { span class={ "tag tone-" (tone) } { (status) } }
}

fn goal(g: &GoalProgress) -> Markup {
    let fmt = |v| crate::goals::kpi_fmt(v, g.share);
    html! {
        li {
            span { (g.label) ": " }
            @match (g.current, g.progress()) {
                (Some(now), Some(frac)) => {
                    strong { (fmt(now)) } " now, target " (crate::goals::kpi_limit(g.target, g.share)) " by " (g.deadline)
                    // From the value when the goal was set to the target.
                    (super::bar_with(frac, &format!("{} of the way", pct(frac))))
                }
                _ => { "target " (crate::goals::kpi_limit(g.target, g.share)) " by " (g.deadline) span.muted { " · measured within the hour" } }
            }
            @if let Some(s) = &g.status { " " (status_tag(s)) }
        }
    }
}

fn goals(pid: &str, d: &InFlight) -> Markup {
    let href = format!("/p/{pid}/goals");
    if d.goals_unread {
        return unread("flag", "Goals", "goals", href);
    }
    let n = d.goals.len() + d.more_goals;
    if n > 0 {
        let title = format!("{n} {}", if n == 1 { "goal" } else { "goals" });
        let body = html! {
            ul.plain-list { @for g in &d.goals { (goal(g)) } }
            (more(d.more_goals))
        };
        return row("flag", &title, body, Some((href, "Goals")));
    }
    let body = match &d.suggestion {
        Some(s) => html! {
            p.muted.small {
                "Suggested: " (s.label) " at " (crate::goals::kpi_limit(s.target, s.share))
                ", from " (crate::goals::kpi_fmt(s.current, s.share)) " now."
            }
        },
        None => html! {
            p.muted.small { "Put a target on a key number and the board follows how far along it is." }
        },
    };
    row(
        "flag",
        "No goal yet",
        body,
        Some((format!("{href}#set-goal-h"), "Set goal")),
    )
}

fn ticket(t: &Measured) -> Markup {
    let (n, url) = &t.issue;
    html! {
        li {
            @if shared() { "Ticket #" (n) }
            @else if !url.starts_with("https://") { (t.title) " (#" (n) ")" }
            @else { a href=(url) rel="noopener noreferrer" { (t.title) " (#" (n) ")" } }
            br;
            span.muted.small {
                @match &t.stage {
                    Stage::Open => { "Issue open: it can be measured from the release that ships it." }
                    Stage::Closed { day } => { "Closed on " (day) ", waiting for a release to ship it." }
                    Stage::Shipped { release, since } => {
                        "Shipped in " code { (release) } " on " (since) ". Not analysed yet."
                    }
                    Stage::Measured { release, word, evidence, by } => {
                        @if !release.is_empty() { "Shipped in " code { (release) } ": " }
                        @let tone = match word.as_str() { "improved" => "good", "worse" => "bad", _ => "info" };
                        span class={ "tag tone-" (tone) } { (word) }
                        @if !evidence.is_empty() { " " (evidence) }
                        @if !by.is_empty() { " (" (by) ")" }
                    }
                }
            }
        }
    }
}

fn tickets(pid: &str, b: &Board) -> Markup {
    let d = &b.in_flight;
    if d.tickets_unread {
        return unread("task", "Tickets", "tickets", format!("/p/{pid}/tickets"));
    }
    if !d.tickets.is_empty() {
        let n = d.tickets.len() + d.more_tickets;
        let title = format!("{n} {} followed", if n == 1 { "ticket" } else { "tickets" });
        let body = html! {
            ul.plain-list { @for t in &d.tickets { (ticket(t)) } }
            (more(d.more_tickets))
        };
        return row(
            "task",
            &title,
            body,
            Some((format!("/p/{pid}/tickets"), "Tickets")),
        );
    }
    // OpenLens files no ticket (D-166): the agent files it and records it.
    row(
        "task",
        "No ticket followed",
        html! { p.muted.small { "Ask your agent to file a card as an issue; it will appear here, with the release that ships it and what your agent concludes." } },
        Some((format!("/p/{pid}/tickets"), "Tickets")),
    )
}

/// `read`: whether the sessions of the flags could be read (D-269).
fn flag(r: &Running, read: bool) -> Markup {
    html! {
        li {
            code { (r.key) } " " span.muted.small { (r.rollout) "% rollout" }
            br;
            span.small {
                @match &r.cohort {
                    Some(c) => {
                        "Sessions with errors " (pct(c.with.error_rate)) " with it, " (pct(c.without.error_rate)) " without: "
                        (difference_words(c.with.error_rate - c.without.error_rate, c.errors_interval(), c.p_errors))
                        @if let (Some(w), Some(o)) = (c.with.value.rate, c.without.value.rate) {
                            "; " (if c.with.value.completion { "task completion " } else { "sessions with a completed task " })
                            (pct(w)) " vs " (pct(o)) ": "
                            (difference_words(w - o, c.value_interval(), c.p_value))
                        }
                        "."
                    }
                    None if !read => { span.muted { "Its sessions could not be read now." } }
                    None => { span.muted { "No session carried it in the last 30 days yet." } }
                }
            }
        }
    }
}

fn flags(pid: &str, b: &Board) -> Markup {
    let d = &b.in_flight;
    let href = format!("/p/{pid}/flags");
    if d.flags_unread {
        return unread("release", "Flags", "flags", href);
    }
    if d.flags.is_empty() {
        return row(
            "release",
            "No flag running",
            html! { p.muted.small { "Turn a change on for some users first: each running flag compares their sessions with everyone else's here." } },
            Some((href, "Flags")),
        );
    }
    let n = d.flags.len() + d.more_flags;
    let title = format!("{n} {} running", if n == 1 { "flag" } else { "flags" });
    let read = !b.is_unread(openlens_engine::BoardBlock::FlagCohorts);
    let body = html! {
        ul.plain-list { @for r in &d.flags { (flag(r, read)) } }
        (more(d.more_flags))
    };
    row("release", &title, body, Some((href, "Flags")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use openlens_engine::commands::in_flight::Suggestion;
    use openlens_engine::{CohortStats, FlagCohort};

    /// The card's three rows, in order.
    fn rows(html: &str) -> Vec<String> {
        html.split(r#"<div class="loop-item">"#)
            .skip(1)
            .map(str::to_owned)
            .collect()
    }

    fn card(b: &Board) -> String {
        in_flight("p1", b).into_string()
    }

    #[test]
    fn nothing_in_flight_is_one_row_one_sentence_and_the_three_actions() {
        let b = Board::default();
        let html = card(&b);
        let rs = rows(&html);
        assert_eq!(rs.len(), 1, "{html}");
        let r = &rs[0];
        assert_eq!(r.matches("<p ").count(), 1, "one sentence: {r}");
        for href in ["/p/p1/goals#set-goal-h", "/p/p1/tickets", "/p/p1/flags"] {
            assert!(r.contains(&format!(r#"href="{href}""#)), "{href}: {r}");
        }
        assert_eq!(r.matches(r#"class="btn sm""#).count(), 3, "{r}");
        assert!(!r.contains('%') && !r.contains("<ul"), "{r}");
        // Nothing offers to create a ticket (D-166): the agent files it.
        assert!(!r.contains("/tickets/new"), "{r}");
        // A share link keeps the sentence and drops the actions.
        let shared = render_shared(|| in_flight("p1", &b)).into_string();
        assert_eq!(rows(&shared).len(), 1);
        assert!(!shared.contains("btn"), "{shared}");
        assert!(!shared.contains("/p/p1/"), "{shared}");
    }

    #[test]
    fn a_part_that_could_not_be_read_says_so_and_the_others_still_show() {
        let b = Board {
            in_flight: InFlight {
                goals_unread: true,
                ..InFlight::default()
            },
            ..Board::default()
        };
        let rs = rows(&card(&b));
        assert_eq!(rs.len(), 3, "{rs:?}");
        assert!(rs[0].contains("The goals could not be read now"), "{rs:?}");
        assert!(!rs[0].contains("No goal yet"), "{rs:?}");
        assert!(rs[1].contains("No ticket followed"), "{rs:?}");
        assert!(rs[2].contains("No flag running"), "{rs:?}");
    }

    #[test]
    fn the_goal_suggestion_is_the_one_the_goals_page_computed() {
        let tip = Suggestion {
            kpi: "error_rate".into(),
            label: "Sessions with errors".into(),
            share: true,
            current: 0.041,
            target: 0.029,
        };
        let b = Board {
            in_flight: InFlight {
                suggestion: Some(tip.clone()),
                ..InFlight::default()
            },
            ..Board::default()
        };
        let html = card(&b);
        let rs = rows(&html);
        let r = &rs[0];
        assert!(r.contains(&tip.label), "{r}");
        assert!(
            r.contains(&pct(tip.target)) && r.contains(&pct(tip.current)),
            "{r}"
        );
        assert!(r.contains("Set goal"), "{r}");
    }

    #[test]
    fn populated_rows_show_progress_release_effect_and_cohort_from_the_data() {
        let goal = |current: f64| GoalProgress {
            label: "Sessions with errors".into(),
            share: true,
            baseline: 0.10,
            target: 0.05,
            deadline: "2027-01-31".into(),
            current: Some(current),
            status: Some("open".into()),
        };
        let measured = |stage: Stage| Measured {
            title: "Fix checkout".into(),
            issue: (12, "https://github.com/o/r/issues/12".into()),
            stage,
        };
        let stats = |error_rate: f64, tasks: f64, sessions: i64| CohortStats {
            sessions,
            error_rate,
            tasks_per_session: tasks,
            ..CohortStats::default()
        };
        let cohort = |flag: &str, n: i64, p: f64| FlagCohort {
            flag: flag.into(),
            with: stats(0.021, 2.6, n),
            without: stats(0.034, 2.4, n),
            p_errors: Some(p),
            p_tasks: None,
            p_value: None,
        };
        let b = Board {
            in_flight: InFlight {
                goals: vec![goal(0.09), goal(0.06)],
                tickets: vec![
                    measured(Stage::Shipped {
                        release: "v2.1".into(),
                        since: "2026-12-05".into(),
                    }),
                    measured(Stage::Measured {
                        release: "v2.0".into(),
                        word: "improved".into(),
                        evidence: "4.0% before → 2.9% after".into(),
                        by: "by agent \"wiring\", 27 Dec 2026".into(),
                    }),
                ],
                more_tickets: 2,
                flags: vec![
                    Running {
                        key: "new-cart".into(),
                        rollout: 20,
                        cohort: Some(cohort("new-cart", 10_000, 0.004)),
                    },
                    Running {
                        key: "dark-nav".into(),
                        rollout: 50,
                        cohort: Some(cohort("dark-nav", 40, 0.4)),
                    },
                ],
                ..InFlight::default()
            },
            ..Board::default()
        };
        let html = card(&b);
        let rs = rows(&html);
        // Goals: the values and a bar each; the goal further along has
        // the wider bar.
        let g = &rs[0];
        assert!(
            g.contains("2 goals") && g.contains(&pct(0.09)) && g.contains(&pct(0.06)),
            "{g}"
        );
        assert!(g.contains("target 5%") && g.contains("open"), "{g}");
        let widths: Vec<f64> = g
            .split(r#"class="fg" width=""#)
            .skip(1)
            .filter_map(|s| s.split('"').next()?.parse().ok())
            .collect();
        assert_eq!(widths.len(), 2, "{g}");
        assert!(widths[1] > widths[0], "{widths:?}");
        // Tickets: the release and its day, then what was concluded and
        // by whom.
        let t = &rs[1];
        assert!(
            t.contains("4 tickets followed") && t.contains("And 2 more"),
            "{t}"
        );
        assert!(t.contains("v2.1") && t.contains("2026-12-05"), "{t}");
        assert!(
            t.contains("v2.0")
                && t.contains("improved")
                && t.contains("2.9% after")
                && t.contains("27 Dec 2026"),
            "{t}"
        );
        assert!(
            t.contains(r#"href="https://github.com/o/r/issues/12""#),
            "{t}"
        );
        // Flags: both sides of each cohort, the difference, its interval
        // and its p, with no word on them.
        let f = &rs[2];
        let (first, second) = f.split_at(f.find("dark-nav").unwrap());
        assert!(
            first.contains(&pct(0.021)) && first.contains(&pct(0.034)),
            "{first}"
        );
        assert!(
            first.contains("−1.3 points (−") && first.contains("p = 0.004"),
            "{first}"
        );
        // A few sessions: the interval holds zero, and it is still given.
        assert!(
            second.contains("−1.3 points (−") && second.contains(" to +"),
            "{second}"
        );
        assert!(!first.contains(" to +"), "{first}");
        for word in ["significant", "not yet", "too few"] {
            assert!(!rs[2].contains(word), "{word}: {}", rs[2]);
        }
        // Populated rows keep their sentences out: no empty-state titles.
        assert!(
            !html.contains("No goal yet") && !html.contains("No flag running"),
            "{html}"
        );
        // On a share link the issue links go, and the titles with them.
        let shared = render_shared(|| in_flight("p1", &b)).into_string();
        assert!(
            !shared.contains("github.com") && !shared.contains("Fix checkout"),
            "{shared}"
        );
        assert!(shared.contains("Ticket #12"), "{shared}");
    }
}
