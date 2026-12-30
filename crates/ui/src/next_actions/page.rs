//! The page of one recommendation (#1331): its card, opened, then what was
//! decided, its issue, and what the person expects of it.

use openlens_engine::commands::actions::{One, Outcome, Past};
use openlens_engine::commands::learnings::predictions::Author;
use openlens_engine::commands::tickets::from_words;

use super::history::measure;
use super::*;
use crate::goals::day_in_words;

/// What was just sent to the page and refused, with what was typed.
#[derive(Debug, Clone, Default)]
pub struct RecommendationAt {
    /// Of the form that records the issue: its fields are `issue-url` and
    /// `issue-closed`.
    pub errors: FormErrors,
    /// Of the prediction: `expect-direction`, `expect-confidence` and
    /// `expect-size`.
    pub expect: FormErrors,
}

/// What a decision came to.
fn outcome(p: &Past) -> &'static str {
    match p.state {
        Outcome::UnderWay if p.issue.is_some() => "Ticket open",
        Outcome::UnderWay => "Under way",
        Outcome::Shipped => "Shipped",
        Outcome::Dismissed => "Dismissed",
        Outcome::Dropped => "Closed without being done",
    }
}

/// An address out of the app: over https only, else its text.
pub(super) fn issue(url: &str) -> Markup {
    html! {
        @if url.starts_with("https://") {
            a href=(url) rel="noopener noreferrer" { "The issue" (icon("external")) }
        } @else { (url) }
    }
}

/// One decision, in words.
fn past(pid: &str, p: &Past) -> Markup {
    html! {
        li {
            strong {
                @match p.decision {
                    "approved" => { "Approved on " (day_in_words(&p.day)) },
                    "dismissed" => { "Dismissed on " (day_in_words(&p.day)) },
                    _ => { "Filed without a decision on " (day_in_words(&p.day)) },
                }
            }
            @if p.state != Outcome::Dismissed { ". " (outcome(p)) }
            @if let Some(r) = &p.release { ", in " a href=(crate::releases::link(pid, r)) { (r) } }
            @if let Some(d) = &p.shipped { " on " (day_in_words(d)) }
            "."
            @if let Some(why) = &p.reason { " " q { (why) } }
            @if let Some(u) = &p.issue { " " (issue(u)) }
            @if let Some(m) = p.measure.as_ref().filter(|_| p.state == Outcome::Shipped) {
                div.nc-past { (measure(m)) }
                @if let Some(d) = &m.days { span.muted.small { "Read from " (day_in_words(&d.from.to_string())) " to " (day_in_words(&d.to.to_string())) "." } }
            }
            @if let Some(c) = &p.conclusion {
                br; "Your agent: " (openlens_engine::findings::words(&c.conclusion)) "."
                @if !c.reason.is_empty() { " " (c.reason) }
                br; span.muted.small { (c.by) ", " (day_in_words(c.at.get(..10).unwrap_or(&c.at))) }
            }
        }
    }
}

/// The form that says which issue was opened for it.
fn record(base: &str, e: &FormErrors) -> Markup {
    html! {
        section.card aria-labelledby="record-h" {
            h2 #record-h { "Record the issue" }
            p.muted { "Your agent does it when it opens the issue. If somebody opened it by hand, give its address. OpenLens opens and changes nothing in your tracker." }
            (e.summary())
            form.nc-form method="post" action={ (base) "/record" } {
                label.field { "Address of the issue"
                    input #issue-url type="url" name="url" required maxlength="500" placeholder="https://" value=[e.value("issue-url", None)]
                        aria-invalid=[e.invalid("issue-url")] aria-describedby=[e.described_by("issue-url")];
                    (e.message("issue-url"))
                }
                label.field { "The day it was closed, if it is"
                    input #issue-closed type="date" name="closed" value=[e.value("issue-closed", None)]
                        aria-invalid=[e.invalid("issue-closed")] aria-describedby=[e.described_by("issue-closed")];
                    (e.message("issue-closed"))
                }
                button.btn.primary type="submit" { "Record the issue" }
            }
        }
    }
}

/// The page of the action `id`.
pub fn recommendation(
    p: &ProjectInfo<'_>,
    id: &str,
    v: &One,
    curves: &Curves,
    at: &RecommendationAt,
    admin: bool,
) -> Markup {
    let base = format!("/p/{}/actions/{id}", p.id);
    let title = v
        .action
        .as_ref()
        .map(question)
        .or_else(|| {
            let p = v.past.first()?;
            Some(p.proposed_title.as_deref().unwrap_or(&p.title))
        })
        .unwrap_or_default();
    let open = v
        .action
        .as_ref()
        .filter(|a| matches!(a.state, State::New | State::Proposed | State::NeedsEvidence));
    let mine = v.predictions.iter().find(|x| x.author == Author::Person);
    layout(
        "Next actions",
        Some(p),
        html! {
            div.actions-page.nc-one {
                p.nc-back { a href={ "/p/" (p.id) "/actions" } { (icon("back")) "Next actions" } }
                (page_head(&PageHead { title, about: None, line: html! { @if let Some(a) = &v.action { (from_words(&a.finding.kind)) } }, actions: html! {} }))
                @if !v.unavailable.is_empty() {
                    p.muted.small { "Not read now: " (v.unavailable.join("; ")) }
                }
                @if let Some(a) = &v.action {
                    article.ncard.card.on {
                        (card::front(a, &v.predictions, curves))
                        (card::details(a))
                        @if admin && open.is_some() { (ask(a, &base, "")) }
                        @if open.is_some() { (foot(a, &base, None, admin)) }
                        @if admin && open.is_some() { (why(a, &base, "")) }
                    }
                } @else {
                    p { "Its finding is closed: this is what was kept of it." }
                }
                @if !v.past.is_empty() {
                    section.card aria-labelledby="decided-h" {
                        h2 #decided-h { "What was decided" }
                        ul.plain-list { @for x in &v.past { (past(p.id, x)) } }
                        @if admin {
                            @if let Some(m) = v.action.as_ref().and_then(|a| a.last_decision.as_ref()) { (undo(&base, &m.id)) }
                            @else if let Some(why) = &v.stands { p.muted.small { (why) } }
                        }
                    }
                }
                @if admin && v.action.as_ref().is_some_and(|a| a.state == State::Approved && a.ticket.is_none()) {
                    (record(&base, &at.errors))
                }
                // Refused because there is nothing to predict any more.
                @if !v.can_predict { (at.expect.summary()) }
                @if v.can_predict && admin {
                    section.card aria-labelledby="predict-h" {
                        h2 #predict-h { "Your own prediction" }
                        p.muted { "Say what you expect before the change ships. It is compared with what happens." }
                        (at.expect.summary())
                        form.nc-form method="post" action={ (base) "/predict" } {
                            (crate::product_memory::expect_fields(&at.expect))
                            button.btn type="submit" { "Keep it" }
                        }
                    }
                }
                @if !v.judged.is_empty() {
                    section.card aria-labelledby="judged-h" {
                        h2 #judged-h { "What was predicted" }
                        ul.plain-list { @for x in &v.judged { li { (x.line()) } } }
                    }
                }
                @if let Some(m) = mine { p.muted { (m.line()) } }
            }
        },
    )
}

#[cfg(test)]
#[path = "page_tests.rs"]
mod tests;
