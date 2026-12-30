//! One recommendation (#1329): what was found, its curve, its numbers, what
//! the agent proposes, then the details. The cards of the page and the page
//! of one recommendation show the same.

use openlens_engine::card_curves::CardCurve;
use openlens_engine::commands::actions::{Action, Curves, Expected, Fact, State, Tag};
use openlens_engine::commands::learnings::predictions::{Author, PredictionView};
use openlens_engine::goals::{Standing, kpi_info, wanted};
use openlens_engine::shares;

use crate::draw::Tone;
use crate::goals::{day_in_words, kpi_fmt};
use crate::measure::{Chart, Day, Release, big_chart};
use crate::rows::state;
use crate::*;

/// Numbers under the curve at most.
const FACTS: usize = 3;

/// The question to answer with yes: the one of the proposal, else what was
/// found.
pub(super) fn question(a: &Action) -> &str {
    a.proposed_title.as_deref().unwrap_or(&a.finding.title)
}

/// The sentence under it.
fn sentence(a: &Action) -> Option<&str> {
    match a.proposed_title {
        Some(_) => Some(a.finding.title.as_str()),
        None => a.finding.evidence.first().map(String::as_str),
    }
}

/// A link's label: the page it opens.
fn label(link: &str) -> &str {
    let path = link.split(['?', '#']).next().unwrap_or(link);
    if path.contains("/features/") {
        return "Feature";
    }
    if path.contains("/actions/") {
        return "The recommendation";
    }
    match path.rsplit('/').next().unwrap_or("") {
        "errors" => "Errors",
        "goals" => "Goals",
        "map" => "Feature map",
        "features" => "Features",
        "releases" => "Releases",
        "replays" => "Replays",
        _ => "Home",
    }
}

/// The card: what was found, then what the agent proposes, side by side once
/// it is open. `more` is whether the details show, behind their button; none
/// shows them all without a button, on the page of one recommendation.
pub(super) fn body(
    a: &Action,
    predictions: &[PredictionView],
    curves: &Curves,
    title: &Markup,
    more: Option<bool>,
) -> Markup {
    let numbers = facts(a);
    let (first, others) = numbers.split_at(numbers.len().min(FACTS));
    let (why, ticket) = (reasons(a), ticket_side(a));
    html! {
        div.card.nc-card {
            (title)
            (front(a))
            div.nc-cols {
                div {
                    @match curves.of.get(&a.id) {
                        Some(Ok(Some(c))) => (curve(c, &curves.releases)),
                        Some(Err(_)) => p.muted.small { "The curve could not be read now." },
                        Some(Ok(None)) | None => {},
                    }
                    (rows(first))
                    div.nc-extra { (rows(others)) (closer(a)) }
                }
                div.nc-plan {
                    div { (plan(a, predictions)) @if let Some(w) = &why { div.nc-extra { (w) } } }
                    @if let Some(t) = &ticket { div.nc-extra { (t) } }
                }
            }
            @if let Some(open) = more {
                details.nc-open open[open] {
                    summary.btn { span.when-shut { "See why, and the details" } span.when-open { "Show less" } (icon("chev")) }
                    p.sr-only { "The details are above, in the card." }
                }
            }
        }
    }
}

/// What it says first: the sentence, and where it stands.
fn front(a: &Action) -> Markup {
    html! {
        @if let Some(s) = sentence(a) { p.nc-line { (s) } }
        @if !a.current { p.muted.small { "No longer among the findings: this is how it was last seen." } }
        @if let Some(q) = &a.asked {
            p.nc-asked { (icon("clock")) " Waiting for your agent. You asked on " (day_in_words(&q.day)) ": " q { (q.note) } }
        }
    }
}

/// The curve of the last days, with the days before.
fn curve(c: &CardCurve, releases: &[(String, String)]) -> Markup {
    let days: Vec<Day<'_>> = c
        .days
        .iter()
        .enumerate()
        .map(|(i, p)| Day {
            day: &p.day,
            value: p.value,
            before: c.previous.get(i).and_then(|p| p.value),
        })
        .collect();
    let releases: Vec<Release<'_>> = releases
        .iter()
        .map(|(day, name)| Release { day, name })
        .collect();
    let before = format!("{} days before", c.previous.len());
    html! {
        h3.nc-measure { (c.label) }
        (big_chart(&Chart {
            name: &c.label,
            days: &days,
            before: &before,
            show: &|v| kpi_fmt(v, c.share),
            whole: !c.share,
            goal: None,
            standing: Standing::None,
            releases: &releases,
        }))
    }
}

/// A change as people read it: "+10 pts", "−3".
fn by(f: &Fact) -> String {
    let d = f.by.unwrap_or_default();
    let sign = if d < 0.0 { "−" } else { "+" };
    if f.number.share {
        let points = (d * 100.0).abs();
        let shown = if points < 1.0 {
            format!("{points:.1}")
        } else {
            format!("{points:.0}")
        };
        format!("{sign}{shown} pts")
    } else {
        format!("{sign}{}", kpi_fmt(d.abs(), false))
    }
}

fn tag(f: &Fact) -> Markup {
    html! {
        @match f.standing {
            Some(Standing::Better) => (state("Better than the goal", Tone::Better)),
            Some(Standing::Close) => (state("Too close to call", Tone::Close)),
            Some(Standing::Worse) => (state("Worse than the goal", Tone::Worse)),
            Some(Standing::None) | None => @match f.tag {
                Some(Tag::New) => span.nc-by { "New" },
                Some(Tag::NoClearChange) => span.nc-by { "No clear change" },
                Some(Tag::Change) => span.nc-by { (by(f)) },
                None => {},
            },
        }
    }
}

/// The numbers, a line each: the value, what it is, how it changed. Those of
/// a removal come first: they are what the feature costs and gives.
fn facts(a: &Action) -> Vec<Markup> {
    let mut all: Vec<Markup> = Vec::new();
    if let Some(r) = &a.removes {
        all.push(html! { strong.num { (r.users) } " " span { (if r.users == 1 { "person" } else { "people" }) " used it in " (r.value_days) " days" } });
        if let Some(e) = &r.effort {
            all.push(html! { strong.num { (e.files) } " " span { "changes to its files in " (r.effort_days) " days" } });
        }
    }
    for f in &a.finding.numbers {
        let value = if f.number.share {
            shares::words(f.number.value)
        } else {
            kpi_fmt(f.number.value, false)
        };
        all.push(html! { strong.num { (value) } " " span { (f.number.label) } " " (tag(f)) });
    }
    all
}

fn rows(all: &[Markup]) -> Markup {
    html! { @if !all.is_empty() { ul.nc-facts { @for f in all { li { (f) } } } } }
}

/// "Sessions with errors: 3% or less, by 10 January".
fn expects(e: &Expected) -> String {
    let (label, up, share) = kpi_info(&e.metric);
    format!(
        "{label}: {}, by {}.",
        wanted(e.value, up, share),
        day_in_words(&e.by)
    )
}

/// What the agent proposes: its plan, the work, and what it expects.
fn plan(a: &Action, predictions: &[PredictionView]) -> Markup {
    let note = a.proposed.as_ref().map(|p| p.1.as_str()).unwrap_or("");
    let does = [note, a.case.recommendation.as_deref().unwrap_or("")]
        .into_iter()
        .find(|s| !s.is_empty());
    let sure = predictions
        .iter()
        .rev()
        .find(|p| p.author == Author::Agent && !p.late)
        .map(|p| p.prediction.confidence * 100.0);
    html! {
        @if a.proposed.is_some() {
            p.muted.small { "Your agent proposes" }
            @if let Some(d) = does { p.nc-does { (d) } }
        } @else if matches!(a.state, State::New | State::NeedsEvidence) {
            p.muted { "No recommendation yet: ask for more, and your agent makes the case." }
        }
        @if a.work.is_some() || a.expected.is_some() {
            dl {
                @if let Some(w) = &a.work { div { dt { "Work" } dd { (w) } } }
                @if let Some(e) = &a.expected { div { dt { "Expects" } dd {
                    (expects(e)) @if let Some(s) = sure { " " (format!("{s:.0}")) "% sure." }
                } } }
            }
        }
        @if a.expected.is_none() && !predictions.is_empty() {
            ul.plain-list.small { @for p in predictions { li { (p.line()) } } }
        }
    }
}

/// Under the numbers of an open card: where to look, and what it is based on.
fn closer(a: &Action) -> Markup {
    // The first one is the sentence of the card, and a number of the card is
    // not said twice.
    let from = usize::from(a.proposed_title.is_none());
    let shown = |e: &str| a.finding.numbers.iter().any(|f| f.number.line() == e);
    let evidence: Vec<&String> = a
        .finding
        .evidence
        .iter()
        .skip(from)
        .filter(|e| !shown(e))
        .collect();
    // Not the page of the action itself.
    let links: Vec<&String> = a
        .finding
        .links
        .iter()
        .filter(|l| !l.ends_with(&format!("/actions/{}", a.id)))
        .collect();
    html! {
        @if !links.is_empty() {
            h3 { "Look closer" }
            p.nc-links { @for l in &links { a.btn href=(l) { (label(l)) } } }
        }
        @if !evidence.is_empty() || !a.finding.app_outcomes.is_empty() || a.finding.priority.is_some() {
            h3 { "What it is based on" }
            ul.plain-list {
                @for e in evidence { li { (e) } }
                @if let Some(p) = a.finding.priority { li { "Its author gave it a " (p.word()) " priority." } }
                @if !a.finding.app_outcomes.is_empty() {
                    li { "Serves " @for (i, o) in a.finding.app_outcomes.iter().enumerate() { @if i > 0 { ", " } (o.name) } }
                }
            }
        }
    }
}

/// Under what is proposed: why, and what else could be done.
fn reasons(a: &Action) -> Option<Markup> {
    let c = &a.case;
    let note = a.proposed.as_ref().is_some_and(|p| !p.1.is_empty());
    let why = c.recommendation.as_ref().filter(|_| note);
    if why.is_none() && c.answers.is_none() && c.options.is_empty() {
        return None;
    }
    Some(html! {
        @if why.is_some() || c.answers.is_some() {
            h3 { "Why" }
            @if let Some(w) = why { p { (w) } }
            @if let Some(q) = &c.answers { p.small { "You asked: " q { (q) } } }
        }
        @if !c.options.is_empty() {
            h3 { "Other options" }
            ul.nc-rows { @for o in &c.options { li { (o.what) @if !o.cost.is_empty() { " " span.muted.small { "Cost: " (o.cost) } } } } }
        }
    })
}

/// Beside them: what the change touches, what to watch, and the ticket.
fn ticket_side(a: &Action) -> Option<Markup> {
    let touches = a.case.touches.as_ref();
    let code = a.removes.as_ref().and_then(|r| r.effort_unknown.as_ref());
    if touches.is_none() && code.is_none() && a.draft.is_none() {
        return None;
    }
    Some(html! {
        @if let Some(t) = touches {
            h3 { "Touches" }
            p { (t.summary) }
            @if !t.features.is_empty() {
                p { @for (i, (name, users)) in t.features.iter().enumerate() { @if i > 0 { ", " } (name) " (" (users) " people)" } }
            }
            @if !t.guardrails.is_empty() {
                h3 { "To watch once it ships" }
                ul.nc-rows { @for g in &t.guardrails { li { (g) } } }
            }
        }
        @if let Some(r) = code {
            h3 { "Its code" }
            p.muted { "How often it changes is not known: " (r) }
        }
        @if let Some(md) = &a.draft {
            h3 { "The ticket your agent will open" }
            pre.nc-ticket.small tabindex="0" aria-label="The ticket" { (md) }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::label;

    /// The list of the features and their map are two pages, each with its
    /// own name; one feature is neither.
    #[test]
    fn a_link_has_the_name_of_the_page_it_opens() {
        for (link, name) in [
            ("/p/p1/features?env=staging", "Features"),
            ("/p/p1/map#finding-dead-export", "Feature map"),
            ("/p/p1/features/export", "Feature"),
        ] {
            assert_eq!(label(link), name, "{link}");
        }
    }
}
