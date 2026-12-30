//! Next actions (#715, D-114, #1091, #1329): the decisions that wait for a
//! person, one card at a time. A card asks a question; Dismiss, Later and
//! Approve are at its foot, and *Later* only shows the next one. Without a
//! script each card is at its own address (`#card-…`) and the links move
//! between them. OpenLens files no ticket (D-166): the agent files the
//! issue and records its link.

use crate::*;
use openlens_engine::commands::actions::{
    Action, Curves, DISMISS_DAYS, Decision, Inbox, Just, State,
};
use openlens_engine::commands::learnings::Choice;

use crate::page_head::{PageHead, page_head};

mod card;
mod page;
use card::{label, question};
pub use page::{RecommendationAt, recommendation};

/// How the page opens.
#[derive(Debug, Clone, Default)]
pub struct ActionsAt {
    /// The card shown first; the first one without it.
    pub card: Option<String>,
    /// Why what was just sent on that card saved nothing.
    pub refused: Option<String>,
    /// What was typed to ask for more.
    pub note: String,
    /// What was typed to dismiss it.
    pub reason: String,
    /// What was just decided, or taken back.
    pub just: Option<Just>,
}

/// The answers to "Why do you dismiss it?" that take one tap. They are kept
/// as the reason, and the history shows them as they are.
const REASONS: [&str; 4] = [
    "Not now",
    "Too much work",
    "Already done",
    "I do not believe it",
];

/// The tag tone of a state.
fn tone(s: State) -> &'static str {
    match s {
        State::New => "info",
        State::Proposed | State::NeedsEvidence => "warn",
        State::Approved | State::Shipped => "good",
        State::Learned => "accent",
        State::Dismissed => "muted",
    }
}

/// What the person reads, sent back with their decision (D-325).
fn seen(a: &Action) -> Markup {
    html! { input type="hidden" name="seen" value=(a.mark); }
}

fn row(a: &Action, pid: &str, admin: bool) -> Markup {
    let base = format!("/p/{pid}/actions/{}", a.id);
    html! {
        tr {
            th scope="row" {
                a href=(base) { (a.finding.title) }
                @for e in &a.finding.evidence { br; span.muted.small { (e) } }
                @if !a.finding.app_outcomes.is_empty() {
                    br; span.small { "Serves " @for (i, o) in a.finding.app_outcomes.iter().enumerate() { @if i > 0 { ", " } strong { (o.name) } } }
                }
                @if let Some((day, note)) = &a.proposed {
                    br; span.small { "Proposed by an agent on " (day) @if !note.is_empty() { ": " (note) } }
                }
                @if let Some(q) = &a.asked {
                    br; span.small { "You asked on " (q.day) ": " (q.note) ". It comes back above once your agent answers." }
                }
                @if let Some(md) = &a.draft {
                    details { summary.small { "Drafted ticket" } pre.mono.small { (md) } }
                }
                br;
                span.small {
                    @for (i, l) in a.finding.links.iter().enumerate() {
                        @if i > 0 { " · " }
                        a href=(l) { (label(l)) }
                    }
                    @if let Some(u) = a.ticket.as_ref().and_then(|t| t.url.as_ref()) {
                        " · " a href=(u) rel="noopener noreferrer" { "Issue" }
                    }
                }
                @if a.state == State::Approved && a.ticket.is_none() {
                    br; span.muted.small { "Ask your agent to file it; it will appear here." }
                }
            }
            td { span.tag.tone-info { (a.finding.kind) } }
            td {
                span class={ "tag tone-" (tone(a.state)) } { (a.state.label()) }
                @if let Some(rel) = a.ticket.as_ref().and_then(|t| t.shipped_in.as_ref()) { br; span.muted.small { "in " a href=(crate::releases::link(pid, rel)) { code { (rel) } } } }
                @if let Some((w, _)) = a.ticket.as_ref().and_then(|t| t.outcome.as_ref()) { br; span.muted.small { (openlens_engine::findings::words(w)) } }
            }
            td { @match a.finding.priority { Some(p) => (p.word()), None => span.muted { "—" } } }
            @if admin {
                td.small {
                    @if a.state == State::NeedsEvidence {
                        form method="post" action={ (base) "/approve" } {
                            (seen(a))
                            (crate::product_memory::expect_fields())
                            button.btn.primary type="submit" { "Approve" }
                        }
                    }
                    form method="post" action={ (base) "/dismiss" } {
                        (seen(a))
                        label.sr-only for={ "why-" (a.id) } { "Why dismiss it" }
                        input id={ "why-" (a.id) } type="text" name="reason" required maxlength="500" placeholder="Why (hidden 30 days)";
                        button.btn type="submit" { "Dismiss" }
                    }
                }
            }
        }
    }
}

/// Where a card is among those shown.
struct Place<'a> {
    /// From 0.
    i: usize,
    /// (id, question) of each.
    all: &'a [(String, String)],
}

impl Place<'_> {
    fn href(&self, i: usize) -> String {
        let id = self.all.get(i % self.all.len().max(1));
        format!("#card-{}", id.map_or("", |c| c.0.as_str()))
    }

    fn next(&self) -> String {
        self.href(self.i + 1)
    }

    /// "2 of 5", a segment for each card, and the previous and next one.
    fn nav(&self) -> Markup {
        let n = self.all.len();
        html! {
            nav.nc-nav aria-label="Decisions" {
                span.num { (self.i + 1) " of " (n) }
                @if n > 1 {
                    span.nc-segs {
                        @for (i, (_, title)) in self.all.iter().enumerate() {
                            a href=(self.href(i)) aria-label=(title) title=(title) aria-current=[(i == self.i).then_some("true")] {}
                        }
                    }
                    a.btn.ghost href=(self.href(self.i + n - 1)) data-go="prev" aria-label="Previous" { (icon("left")) }
                    a.btn.ghost href=(self.next()) data-go="next" aria-label="Next" { (icon("right")) }
                }
            }
        }
    }
}

/// Ask the agent for more before deciding (#1091).
fn ask(a: &Action, base: &str, typed: &str) -> Markup {
    let id = format!("ask-{}", a.id);
    html! {
        form.nc-ask method="post" action={ (base) "/ask" } {
            (seen(a))
            label.field for=(id) { "Ask your agent for more" }
            span.nc-send {
                input id=(id) type="text" name="note" required maxlength="500" value=(typed) placeholder="A cheaper test, more evidence…";
                button.btn type="submit" { "Ask" }
            }
        }
    }
}

/// Why it is dismissed, in a panel over the card.
fn why(a: &Action, base: &str, typed: &str) -> Markup {
    let (panel, id) = (format!("why-{}", a.id), format!("reason-{}", a.id));
    html! {
        div.nc-why id=(panel) popover role="dialog" aria-labelledby={ (panel) "-h" } {
            h3 id={ (panel) "-h" } { "Why do you dismiss it?" }
            p.muted.small { "Your agent reads your answer before it proposes this again. It is hidden for " (DISMISS_DAYS) " days." }
            form.nc-reasons method="post" action={ (base) "/dismiss" } {
                (seen(a))
                @for r in REASONS { button.btn type="submit" name="reason" value=(r) { (r) } }
            }
            // Its own form: Enter in the field sends what is typed, and not
            // the first of the buttons above.
            form method="post" action={ (base) "/dismiss" } {
                (seen(a))
                label.field for=(id) { "Another reason" }
                span.nc-send {
                    input id=(id) type="text" name="reason" required maxlength="500" value=(typed);
                    button.btn type="submit" { "Dismiss" }
                }
            }
            button.btn.ghost type="button" popovertarget=(panel) popovertargetaction="hide" { "Cancel" }
        }
    }
}

/// Dismiss, Later and Approve: they stay in view.
fn foot(a: &Action, base: &str, later: Option<&str>, admin: bool) -> Markup {
    html! {
        @if admin || later.is_some() {
            div.nc-foot {
                @if admin { button.btn type="button" popovertarget={ "why-" (a.id) } { (icon("close")) "Dismiss" } }
                @if let Some(next) = later { a.btn href=(next) { (icon("clock")) "Later" } }
                @if admin {
                    form method="post" action={ (base) "/approve" } {
                        (seen(a))
                        button.btn.primary type="submit" { (icon("check")) "Approve" }
                    }
                }
            }
        }
    }
}

fn one(
    d: &Decision,
    pid: &str,
    place: &Place<'_>,
    curves: &Curves,
    at: &ActionsAt,
    admin: bool,
) -> Markup {
    let a = &d.action;
    let base = format!("/p/{pid}/actions/{}", a.id);
    let here = at.card.as_deref() == Some(a.id.as_str());
    let first = here || (place.i == 0 && place.all.iter().all(|c| Some(&c.0) != at.card.as_ref()));
    let (note, reason) = if here {
        (at.note.as_str(), at.reason.as_str())
    } else {
        ("", "")
    };
    let several = place.all.len() > 1;
    html! {
        article class={ "ncard card" @if first { " on" } } id={ "card-" (a.id) } tabindex="-1" aria-labelledby={ "q-" (a.id) } {
            (place.nav())
            @if let Some(r) = at.refused.as_ref().filter(|_| here) { p.alert role="alert" { (r) } }
            h2 id={ "q-" (a.id) } { (question(a)) }
            (card::front(a, &d.predictions, curves))
            details.nc-open open[here && !note.is_empty()] {
                summary { span.when-shut { "See why, and the details" } span.when-open { "Show less" } (icon("chev")) }
                (card::details(a))
                @if admin { (ask(a, &base, note)) }
            }
            (foot(a, &base, several.then(|| place.next()).as_deref(), admin))
            @if admin { (why(a, &base, reason)) }
        }
    }
}

/// The decisions that wait for the agent, which a person asked for more.
fn asked<'a>(pid: &str, all: impl Iterator<Item = &'a Action>) -> Markup {
    let all: Vec<&Action> = all.filter(|a| a.state == State::NeedsEvidence).collect();
    html! {
        @if !all.is_empty() {
            section.card.pad aria-labelledby="asked-h" {
                h2 #asked-h { "Waiting for your agent" }
                ul.plain-list { @for a in &all {
                    li { a href={ "/p/" (pid) "/actions/" (a.id) } { (question(a)) } @if let Some(q) = &a.asked { br; span.muted { "You asked: " (q.note) } } }
                } }
            }
        }
    }
}

/// What was just done, with Undo: until the page loads again.
fn done(pid: &str, j: &Just, admin: bool) -> Markup {
    html! {
        div.nc-done role="status" {
            p {
                strong {
                    @match j.made.as_ref().map(|m| m.decision) {
                        None => { "Taken back." },
                        Some(Choice::Dismissed) => { "Dismissed for " (DISMISS_DAYS) " days." },
                        Some(_) => { "Approved." },
                    }
                }
                " " (j.title)
            }
            @if let Some(m) = j.made.as_ref().filter(|_| admin) {
                (undo(&format!("/p/{pid}/actions/{}", j.id), &m.id))
            }
        }
    }
}

/// The button that takes the decision `id` back.
fn undo(base: &str, id: &str) -> Markup {
    html! {
        form method="post" action={ (base) "/undo" } {
            input type="hidden" name="decision" value=(id);
            button.btn type="submit" { (icon("undo")) "Undo" }
        }
    }
}

fn nothing(p: &ProjectInfo<'_>, v: &Inbox, last: &str) -> Markup {
    html! {
        section.card.empty aria-labelledby="no-actions" {
            (crate::tables::empty_art())
            div {
                h2 #no-actions { "Nothing left to decide" }
                p { (last) ". Nobody asks you anything now"
                    @if v.dismissed > 0 { " (" (v.dismissed) " dismissed for now)" } ". That does not say that all is well." }
                @if v.last_analysis.is_none() {
                    p { "Your agent reads the measures and proposes what to do. Connect it, and its proposals show here." }
                }
                div.actions {
                    @if v.last_analysis.is_none() { a.btn.primary href={ "/p/" (p.id) "/settings/install" } { "Connect your agent" } }
                    a.btn href={ "/p/" (p.id) } { "Open Home" }
                }
            }
        }
    }
}

/// The page (#1091, D-236): the decisions waiting, a few at a time, then
/// what waits for the agent, what was already decided and the standing orders
/// ([`orders_section`]).
pub fn next_actions(
    p: &ProjectInfo<'_>,
    v: &Inbox,
    curves: &Curves,
    at: &ActionsAt,
    admin: bool,
    orders: &Markup,
) -> Markup {
    let cols: Vec<crate::tables::Col<'_>> = [
        crate::tables::Col::Shown("Action"),
        crate::tables::Col::Shown("From"),
        crate::tables::Col::Signal("State"),
        crate::tables::Col::Shown("Priority"),
    ]
    .into_iter()
    .chain(admin.then_some(crate::tables::Col::Shown("Decide")))
    .collect();
    let unread = v.unavailable.iter().any(|u| u.starts_with("findings:"));
    let last = crate::analysed::last(v.last_analysis.as_ref(), unread);
    let all: Vec<(String, String)> = v
        .waiting
        .iter()
        .map(|d| (d.action.id.clone(), question(&d.action).to_owned()))
        .collect();
    let lost = at
        .refused
        .as_ref()
        .filter(|_| all.iter().all(|c| Some(&c.0) != at.card.as_ref()));
    let about = html! { "OpenLens measures, your agent proposes, you decide. Nothing is filed until you approve: then your agent opens the ticket." };
    layout(
        "Next actions",
        Some(p),
        html! {
            div.actions-page {
                (page_head(&PageHead { title: "Next actions", about: Some(about), line: html! { (last) }, actions: html! {} }))
                @if let Some(j) = &at.just { (done(p.id, j, admin)) }
                // About an action that is not on the list any more.
                @if let Some(r) = lost { p.alert role="alert" { (r) } }
                @if !v.unavailable.is_empty() {
                    p.muted.small { "Not read now, so missing from the list: " (v.unavailable.join("; ")) }
                }
                @if v.waiting.is_empty() {
                    (nothing(p, v, &last))
                } @else {
                    @if curves.releases_unread { p.muted.small { "The releases could not be read now, so the curves do not mark them." } }
                    div.ncards {
                        @for (i, d) in v.waiting.iter().enumerate() { (one(d, p.id, &Place { i, all: &all }, curves, at, admin)) }
                    }
                    @if v.more > 0 { p.muted.nc-after { (v.more) " more: they show as you decide." } }
                    @if v.dismissed > 0 { p.muted.small.nc-after { (v.dismissed) " dismissed for now." } }
                }
                (asked(p.id, v.decided.iter()))
                @if !v.decided.is_empty() {
                    details {
                        summary { "Already decided (" (v.decided.len() + v.decided_more) ")" }
                        (crate::tables::TableCard {
                            label: "Already decided",
                            head: html! {},
                            cols: &cols,
                            body: html! { @for a in &v.decided { (row(a, p.id, admin)) } },
                            foot: html! {
                                @if v.decided_more > 0 { p.muted.small { (v.decided_more) " more after the first " (v.decided.len()) "." } }
                            },
                        }
                        .render())
                    }
                }
                (orders)
            }
        },
    )
}

#[cfg(test)]
mod tests;
