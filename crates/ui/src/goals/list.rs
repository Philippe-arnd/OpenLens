//! The lines of the Goals page (#1337): a goal says its value, where it is
//! between its range and the target, and how it stands; it opens on what is
//! behind it. A measure without a goal says the target we would suggest.

use openlens_engine::commands::goals::HOME;
use openlens_engine::goals::{Behind, Spread, Standing, wanted};

use super::*;
use crate::draw::Tone;
use crate::measure::{Chart, Day, GoalLine, big_chart};
use crate::rows::{ListLine, line_title, list_line, state};
use crate::shapes::{Goal, RangeLine, range_line};

/// The features shown under "Without a goal" before "All measures".
const FEATURES: usize = 3;

/// A value and its target, on one line: a goal, or a key result.
pub(super) struct Against<'a> {
    pub(super) name: &'a str,
    pub(super) current: Option<f64>,
    pub(super) behind: Behind,
    pub(super) standing: Standing,
    pub(super) target: f64,
    pub(super) up: bool,
    pub(super) share: bool,
    /// The values read by week could not be read.
    pub(super) unread: bool,
}

impl<'a> Against<'a> {
    fn of(r: &'a GoalRow, unread: bool) -> Self {
        Self {
            name: &r.name,
            current: r.current,
            behind: r.behind,
            standing: r.standing,
            target: r.goal.target,
            up: r.goal.up,
            share: r.share,
            unread,
        }
    }

    /// How it stands, in words. Nothing is said of a value without a range.
    fn reading(&self) -> Markup {
        let quiet = |words: &str| html! { span.muted { (words) } };
        match (self.standing, self.current) {
            (Standing::Better, _) => state("Better than the goal", Tone::Better),
            (Standing::Close, _) => state("Too close to call", Tone::Close),
            (Standing::Worse, _) => state("Worse than the goal", Tone::Worse),
            (Standing::None, Some(_)) => quiet("no range for this measure"),
            (Standing::None, None) if self.unread => quiet("could not be read now"),
            (Standing::None, None) => quiet("not measured"),
        }
    }

    /// The value, its line, the target and the reading, after a title.
    pub(super) fn cells(&self) -> Markup {
        let words = wanted(self.target, self.up, self.share);
        let show = |v| kpi_fmt(v, self.share);
        html! {
            strong.gl-value.num { (self.current.map_or_else(|| "—".into(), |c| kpi_beside(c, self.target, self.share))) }
            span class={ "gl-range" @if self.standing == Standing::None { " gl-quiet" } } {
                @if let Some(value) = self.current {
                    (range_line(&RangeLine {
                        name: self.name,
                        value,
                        range: self.behind.spread.range(),
                        goal: Some(Goal { target: self.target, up: self.up, words: &words }),
                        standing: self.standing,
                        before: None,
                        expected: None,
                        show: &show,
                    }))
                }
            }
            span.gl-goal { (words) }
            span.gl-read { (self.reading()) }
        }
    }
}

/// "open" as the start of a line: "Open".
pub(super) fn capital(words: &str) -> String {
    let mut c = words.chars();
    c.next()
        .map_or_else(String::new, |first| first.to_uppercase().chain(c).collect())
}

/// The goals that run.
/// `changing` is the one whose dialog is open.
pub(super) fn your_goals(pid: &str, ev: &Evaluated, admin: bool, changing: Option<&str>) -> Markup {
    html! {
        section.card.pad.goal-list aria-labelledby="goals-h" {
            div.title-row {
                h2 id="goals-h" { "Your goals" }
                (bubble("goals-scale", "the scale", html! { "The dot is the value now, its pale band the 95% range. The mark is the goal, and the darker side is where you want to be." }))
            }
            @for r in &ev.rows {
                div.goal-line {
                    (goal_line(pid, r, admin, ev.unread.is_some()))
                    // One whose last day is over waits for its value.
                    @if admin && (r.days_left >= 0 || r.goal.releases.is_some()) {
                        a.btn.ghost href={ "/p/" (pid) "/goals?change=" (crate::url_enc(&r.goal.id)) } aria-label={ "Change the goal on " (r.name) } title="Change"
                            data-opener[changing == Some(r.goal.id.as_str())] { (icon("edit")) }
                    }
                }
            }
        }
    }
}

/// The goals whose time is over, closed at first.
pub(super) fn past_goals(pid: &str, ev: &Evaluated, admin: bool) -> Markup {
    let reached = ev.past.iter().filter(|r| r.good).count();
    html! {
        @if !ev.past.is_empty() {
            details.card.pad.goal-list.goals-over {
                summary { h2 { "Past goals" } span.muted.small { (ev.past.len()) ", " (reached) " reached" } (icon("chev")) }
                p.muted.small { "Each keeps its value on the last day." }
                @for r in &ev.past { div.goal-line { (goal_line(pid, r, admin, false)) } }
            }
        }
    }
}

/// One goal: its line, and what is behind it.
fn goal_line(pid: &str, r: &GoalRow, admin: bool, unread: bool) -> Markup {
    let note = r.goal.ended.as_ref().map_or_else(
        || format!("{}, until {}", r.status, day_in_words(&r.goal.deadline)),
        |e| format!("{} on {}", r.status, day_in_words(&e.day)),
    );
    let remove =
        crate::detail::confirm_item_href(&format!("/p/{pid}/goals"), Confirm::Remove, &r.goal.id);
    list_line(&ListLine {
        id: Some(&format!("goal-{}", r.goal.id)),
        cells: html! { (line_title(&r.name, &capital(&note))) (Against::of(r, unread).cells()) },
        facts: facts(r, unread),
        actions: html! { @if admin { a.btn.ghost href=(remove) { "Remove…" } } },
        open: false,
    })
}

/// What an open line says, the parts that have something to say.
fn facts(r: &GoalRow, unread: bool) -> Vec<(&'static str, Markup)> {
    let g = &r.goal;
    let mut out = Vec::new();
    match &g.ended {
        Some(e) => out.push((
            "Ended",
            html! {
                (capital(&day_in_words(&e.day))) ". "
                @if e.value.is_some() { "The value is the one of that day." }
                @else { "The value of that day could not be read." }
            },
        )),
        None => out.push(("Trend", trend(r, unread))),
    }
    if let Some(t) = travelled(g, r.current) {
        out.push((
            "Progress",
            html! { (goal_progress(t)) span.small.muted { (pct(t)) " of the way from " (kpi_fmt(g.baseline, r.share)) } },
        ));
    }
    if let Some(gap) = r.gap {
        out.push(("Gap", html! { (kpi_fmt(gap.abs(), r.share)) }));
    }
    if let Some(v) = r.projected {
        out.push((
            "Straight line",
            html! { (kpi_fmt(v, r.share)) " at the deadline, if the trend goes on" },
        ));
    }
    if !r.moves.is_empty() || !r.marks.is_empty() {
        out.push(("What moved it", moved(r)));
    }
    if !r.guards.is_empty() {
        out.push(("Guardrails", guards(r)));
    }
    if g.ended.is_none() {
        out.push(("Deadline", deadline_of(r)));
    }
    if !g.owner.is_empty() {
        out.push(("Owner", html! { (g.owner) }));
    }
    if !r.app_outcomes.is_empty() {
        let names: Vec<&str> = r.app_outcomes.iter().map(|o| o.name.as_str()).collect();
        out.push(("App outcome", html! { (names.join(", ")) }));
    }
    out
}

/// The measure per release, or per week, with the target.
fn trend(r: &GoalRow, unread: bool) -> Markup {
    if r.series.is_empty() {
        let said = if unread {
            "Could not be read now."
        } else {
            "No trend yet."
        };
        return html! { span.muted { (said) } };
    }
    let days: Vec<Day<'_>> = r
        .series
        .iter()
        .map(|(day, v)| Day {
            day,
            value: Some(*v),
            before: None,
        })
        .collect();
    big_chart(&Chart {
        name: &r.name,
        days: &days,
        before: "Before",
        show: &|v| kpi_fmt(v, r.share),
        whole: false,
        goal: Some(GoalLine {
            target: r.goal.target,
            words: &wanted(r.goal.target, r.goal.up, r.share),
        }),
        standing: r.standing,
        releases: &[],
    })
}

fn moved(r: &GoalRow) -> Markup {
    html! {
        ul.plain-list {
            @for m in &r.moves {
                li { "Release " code { (m.release) } " (" (m.day) "): "
                    strong { (if m.delta > 0.0 { "+" } else { "−" }) (kpi_fmt(m.delta.abs(), r.share)) } }
            }
            @for m in &r.marks { li { span.muted { (m.day) } " " (m.text) } }
        }
    }
}

fn guards(r: &GoalRow) -> Markup {
    html! {
        ul.plain-list {
            @for g in &r.guards {
                li {
                    @if g.breached { span.tag.tone-bad { "guardrail breached" } } @else if g.current.is_none() { span.tag { "guardrail not measured" } } @else { span.tag.tone-good { "guardrail ok" } }
                    " " (g.label) " " strong { (g.current.map_or_else(|| "—".into(), |c| kpi_beside(c, g.limit, g.share))) }
                    span.muted { " (limit " (kpi_limit(g.limit, g.share)) ")" }
                }
            }
        }
    }
}

fn deadline_of(r: &GoalRow) -> Markup {
    let g = &r.goal;
    html! {
        (day_in_words(&g.deadline))
        @if r.days_left > 0 {
            ", in " (r.days_left) " " (if r.days_left == 1 { "day" } else { "days" })
        } @else if r.days_left < 0 && g.releases.is_none() {
            ". The deadline is over. The value of the last day is not read yet."
        }
        @if let Some(n) = g.releases {
            span.muted.small { " Set as " (n) " releases from " (day_in_words(g.releases_from.as_ref().unwrap_or(&g.created))) "." }
        }
    }
}

/// The measures without a goal: those of Home and the most used features,
/// then all the others.
pub(super) fn without_a_goal(pid: &str, ev: &Evaluated, admin: bool) -> Markup {
    let mut features = 0;
    let (first, rest): (Vec<&GoalChoice>, Vec<&GoalChoice>) = ev
        .choices
        .iter()
        .filter(|c| ev.rows.iter().all(|r| r.goal.kpi != c.kpi))
        .partition(|c| {
            let feature = c.kpi.starts_with("success:");
            features += usize::from(feature);
            HOME.contains(&c.kpi.as_str()) || (feature && features <= FEATURES)
        });
    // Why one cannot be read may name a setting: for those who can act.
    let missing: &[_] = if admin { &ev.unavailable } else { &[] };
    html! {
        section.card.pad.goal-list aria-labelledby="free-h" {
            div.title-row {
                h2 id="free-h" { "Without a goal" }
                (bubble("goals-free", "the suggestion", html! { "These stay blue. The suggestion is the best release so far, or a step of 10%, whichever is closer." }))
            }
            @if first.is_empty() && rest.is_empty() && ev.rows.is_empty() {
                p.muted {
                    @if ev.unread.is_some() { "The measures could not be read now." }
                    @else { "Nothing to set a goal on yet. A measure shows here once it has a value." }
                }
            }
            @for c in &first { (free_line(pid, c, admin)) }
            @if !rest.is_empty() || !missing.is_empty() {
                details.goals-over {
                    summary { "All measures" (icon("chev")) }
                    @for c in &rest { (free_line(pid, c, admin)) }
                    @if !missing.is_empty() {
                        h3 { "Not available here" }
                        ul.plain-list.small { @for (_, label, why) in missing {
                            li { strong { (label) } ": " (why) }
                        } }
                    }
                }
            }
        }
    }
}

fn free_line(pid: &str, c: &GoalChoice, admin: bool) -> Markup {
    html! {
        div.goal-free {
            span.ll-title { strong { (c.name) } }
            strong.gl-value.num { (kpi_fmt(c.current, c.share)) }
            span.gl-suggest.muted { "Suggested: " (wanted(suggested(c), c.up, c.share)) }
            @if admin {
                a.btn href={ "/p/" (pid) "/goals?set=" (crate::url_enc(&c.kpi)) } data-set=(c.kpi) { "Set a goal" span.sr-only { " on " (c.name) } }
            }
        }
    }
}

/// The suggested target as people write one: a share to a tenth of a
/// point, a count whole.
#[must_use]
pub fn suggested(c: &GoalChoice) -> f64 {
    let to = |of: f64| (c.suggested * of).round() / of;
    if c.share {
        to(1000.0)
    } else if c.suggested.abs() >= 100.0 || c.behind.spread == Spread::Exact {
        to(1.0)
    } else {
        to(100.0)
    }
}
