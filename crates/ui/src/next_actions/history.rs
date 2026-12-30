//! The History tab of Next actions (#1332): every decision, with what was
//! expected next to what happened. The three readings against what was
//! expected say where a number stands, not whether the change was good: what
//! the agent concluded is beside them, and named as its own.

use std::collections::BTreeMap;

use openlens_engine::commands::actions::{History, Made, Measured, Outcome, Past};
use openlens_engine::commands::learnings::predictions::{Author, Calibration};
use openlens_engine::goals::Standing;
use openlens_engine::ranges::Range;

use super::page::issue;
use super::*;
use crate::draw::Tone;
use crate::goals::{day_in_words, kpi_fmt};
use crate::rows::{Choice as Filter, pills, show_more, state};
use crate::shapes::{RangeLine, range_line};

/// What the History tab shows.
#[derive(Debug)]
pub struct PastView<'a> {
    /// A page of the decisions.
    pub history: &'a History,
    /// The filter of the address: `all`, or a state.
    pub filter: &'a str,
    /// The decisions that can be undone now, by action.
    pub undo: &'a BTreeMap<String, Made>,
    /// How many decisions wait; none when that could not be read.
    pub waiting: Option<usize>,
    /// When the app was last analysed and by whom, as the other tab says it.
    pub last: String,
}

/// The two tabs of the page.
pub(super) fn sides(pid: &str, waiting: Option<usize>, past: bool) -> Markup {
    let list = format!("/p/{pid}/actions");
    let waits = match waiting {
        Some(n) if n > 0 => format!("To decide {n}"),
        _ => "To decide".to_owned(),
    };
    crate::components::tabs(
        "Next actions",
        &[
            (list.clone(), waits.as_str(), !past),
            (format!("{list}/history"), "History", past),
        ],
    )
}

/// "Of 9 predictions checked, 6 were right."
fn right(all: &[Calibration]) -> Markup {
    let of = |who: Author| {
        all.iter()
            .find(|c| c.author == who)
            .filter(|c| c.judged > 0)
    };
    let said = |c: &Calibration| {
        html! {
            "Of " (c.judged) (if c.judged == 1 { " prediction" } else { " predictions" }) " checked, "
            strong { (c.right) (if c.right == 1 { " was right" } else { " were right" }) } "."
        }
    };
    html! {
        p.h-right {
            @match of(Author::Agent) {
                Some(c) => (said(c)),
                None => "No prediction of your agent is checked yet.",
            }
            " "
            (crate::glossary::bubble("i-predictions", "a prediction checked", html! {
                "What was expected when a recommendation was approved, next to what happened. A prediction counts once your agent concludes on the change, and it is right when the conclusion says what was predicted. The pale band is the 95% range. "
                @match of(Author::Person) {
                    Some(c) => { "What people predicted: " (said(c)) },
                    None => "No prediction of a person is checked yet.",
                }
            }))
        }
    }
}

/// The filters, with how many decisions each holds.
fn filters(base: &str, v: &PastView<'_>) -> Markup {
    let c = v.history.counts;
    let all = [
        ("all", "All", c.all),
        ("under_way", "Under way", c.under_way),
        ("shipped", "Shipped", c.shipped),
        ("dismissed", "Dismissed", c.dismissed),
        ("dropped", "Closed without being done", c.dropped),
    ];
    // The last one is rare: it shows when there is one.
    let shown: Vec<_> = all
        .into_iter()
        .filter(|(word, _, n)| *word != "dropped" || *n > 0 || v.filter == *word)
        .map(|(word, label, n)| {
            let href = if word == "all" {
                base.to_owned()
            } else {
                format!("{base}?state={word}")
            };
            (word, label, n.to_string(), href)
        })
        .collect();
    let choices: Vec<Filter<'_>> = shown
        .iter()
        .map(|(word, label, n, href)| Filter {
            label,
            count: Some(n),
            href,
            on: *word == v.filter,
        })
        .collect();
    pills("Decisions", &choices)
}

/// "Today", else the month: "December", with its year when it is not this
/// one.
fn month(day: &str, today: chrono::NaiveDate) -> String {
    use chrono::Datelike;
    match chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d") {
        Ok(d) if d == today => "Today".to_owned(),
        Ok(d) => {
            let words = if d.year() == today.year() {
                "%B"
            } else {
                "%B %Y"
            };
            d.format(words).to_string()
        }
        Err(_) => "No date".to_owned(),
    }
}

/// The rows, under "Today" or their month.
fn by_month(rows: &[Past], today: chrono::NaiveDate) -> Vec<(String, Vec<&Past>)> {
    let mut out: Vec<(String, Vec<&Past>)> = Vec::new();
    for r in rows {
        let m = month(&r.day, today);
        match out.last_mut() {
            Some((last, all)) if *last == m => all.push(r),
            _ => out.push((m, vec![r])),
        }
    }
    out
}

/// "Approved 9 December, in v2.4 since 12 December".
fn decision(pid: &str, p: &Past) -> Markup {
    html! {
        @match p.decision {
            "approved" => "Approved ",
            "dismissed" => "Dismissed ",
            _ => "Filed without a decision, ",
        }
        (day_in_words(&p.day))
        @if let Some(r) = &p.release {
            ", in " a href=(crate::releases::link(pid, r)) { (r) }
            @if let Some(d) = &p.shipped { " since " (day_in_words(d)) }
        }
        @if let Some(m) = p.measure.as_ref().filter(|_| p.state == Outcome::Shipped) { ". " (m.label) }
    }
}

/// A state that no number says: in ink.
fn plain(glyph: &str, words: &str) -> Markup {
    html! { span.state-words { (icon(glyph)) (words) } }
}

/// A decision that changes nothing: muted.
fn over(words: &str) -> Markup {
    html! { span.state-words.tone-quiet { (icon("close")) (words) } }
}

/// What a decision came to, in words.
fn came_to(p: &Past) -> Markup {
    let standing = p.measure.as_ref().map_or(Standing::None, |m| m.standing);
    match (p.state, standing) {
        (Outcome::UnderWay, _) => plain("clock", "Under way"),
        (Outcome::Dismissed, _) => over("Dismissed"),
        (Outcome::Dropped, _) => over("Closed without being done"),
        (Outcome::Shipped, Standing::Better) => state("Better than expected", Tone::Better),
        (Outcome::Shipped, Standing::Close) => state("Too close to call", Tone::Close),
        (Outcome::Shipped, Standing::Worse) => state("Below what was expected", Tone::Worse),
        (Outcome::Shipped, Standing::None) => plain("check", "Shipped"),
    }
}

/// The value now, on its line when its range is known, else in words.
pub(super) fn measure(m: &Measured) -> Markup {
    let show = |v: f64| kpi_fmt(v, m.share);
    let line = m.now.zip(m.low.zip(m.high)).map(|(value, (low, high))| {
        range_line(&RangeLine {
            name: &m.label,
            value,
            range: Some(Range { low, high }),
            goal: None,
            standing: m.standing,
            before: m.before,
            expected: m.expected,
            show: &show,
        })
    });
    let said: Vec<String> = [
        m.before.map(|v| format!("Before: {}", show(v))),
        m.expected.map(|v| match &m.by {
            Some(day) => format!("Expected: {} by {}", show(v), day_in_words(day)),
            None => format!("Expected: {}", show(v)),
        }),
    ]
    .into_iter()
    .flatten()
    .collect();
    html! {
        div.h-measure {
            @if let Some(line) = &line { (line) }
            @else if !said.is_empty() { span.small { (said.join(". ")) "." } }
            @if let Some(why) = m.missing { span.muted.small { (why) } }
        }
        @if let Some(v) = m.now { strong.num.h-now { (show(v)) } }
    }
}

/// What is known of a change that no release has.
fn under_way(p: &Past) -> Markup {
    html! {
        div.h-measure {
            @match &p.issue {
                Some(u) => { span { "Ticket open. " (issue(u)) } },
                None => span.muted { "Your agent opens the ticket." },
            }
        }
    }
}

fn row(pid: &str, p: &Past, made: Option<&Made>) -> Markup {
    let base = format!("/p/{pid}/actions/{}", p.id);
    let title = p.proposed_title.as_deref().unwrap_or(&p.title);
    // Of this dismissal, not of another one on the same action.
    let made = made.filter(|m| {
        p.state == Outcome::Dismissed && m.decision.word() == p.decision && m.day == p.day
    });
    html! {
        li.h-row {
            div.h-what {
                a href=(base) { strong { (title) } }
                span.muted.small { (decision(pid, p)) }
            }
            @match (p.state, &p.measure) {
                // Its name is under the title.
                (Outcome::Shipped, Some(m)) => (measure(m)),
                (Outcome::UnderWay, _) => (under_way(p)),
                _ => div.h-measure {
                    @if let Some(why) = &p.reason { q { (why) } }
                    @if let Some(u) = &p.issue { (issue(u)) }
                },
            }
            div.h-state { (came_to(p)) @if let Some(m) = made { (undo(&base, &m.id)) } }
            @if let Some(c) = &p.conclusion {
                p.h-agent.small {
                    "Your agent: " (openlens_engine::findings::words(&c.conclusion)) "."
                    @if !c.reason.is_empty() { " " (c.reason) }
                }
            }
        }
    }
}

/// What each mark of a line is.
fn legend() -> Markup {
    html! {
        p.h-legend.small.muted aria-hidden="true" {
            span { svg.rline width="14" height="14" { circle.before cx="7" cy="7" r="5" {} } "Before" }
            span { svg.rline width="14" height="14" { line.expected x1="7" x2="7" y1="0" y2="14" {} } "Expected" }
            span { svg.rline.tone-quiet width="14" height="14" { circle.value cx="7" cy="7" r="6" {} } "Now" }
        }
    }
}

/// The History tab.
pub fn next_history(p: &ProjectInfo<'_>, v: &PastView<'_>, admin: bool) -> Markup {
    let h = v.history;
    let base = format!("/p/{}/actions/history", p.id);
    let at = |page: usize| match v.filter {
        "all" => format!("{base}?page={page}"),
        state => format!("{base}?state={state}&page={page}"),
    };
    let drawn = h
        .rows
        .iter()
        .filter_map(|r| r.measure.as_ref())
        .any(|m| m.now.is_some() && m.low.is_some());
    layout(
        "Next actions",
        Some(p),
        html! {
            (page_head(&PageHead { title: "Next actions", about: Some(about()), line: html! { (v.last) }, actions: html! {} }))
            div.actions-page {
                (sides(p.id, v.waiting, true))
                (right(&h.calibration))
                div.h-top { (filters(&base, v)) @if drawn { (legend()) } }
                @if h.rows.is_empty() {
                    p.muted {
                        @if h.counts.all == 0 { "Nothing was decided yet. What you approve and dismiss shows here, with what came of it." }
                        @else { "No decision here." }
                    }
                }
                @for (name, rows) in by_month(&h.rows, chrono::Utc::now().date_naive()) {
                    section.card.h-month {
                        h2 { (name) }
                        ul { @for r in rows { (row(p.id, r, v.undo.get(&r.id).filter(|_| admin))) } }
                    }
                }
                @if h.page > 1 { p { a href=(at(1)) { "Back to the newest ones" } } }
                @if h.page < h.pages { (show_more(&at(h.page + 1), "Show the older ones")) }
            }
        },
    )
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
