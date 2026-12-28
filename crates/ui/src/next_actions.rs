//! Next actions (#715, D-114): the findings of the board, the errors, the
//! goals and the feature map, ranked in one list with where each stands
//! (new, proposed by an agent, approved, shipped, learned). An admin
//! approves an action or dismisses it for 30 days. OpenLens files no
//! ticket (D-166): the agent files the issue and records its link.

use crate::*;
use openlens_engine::commands::actions::{Action, NextActions, State};

/// The tag tone of a state.
fn tone(s: State) -> &'static str {
    match s {
        State::New => "info",
        State::Proposed => "warn",
        State::Approved | State::Shipped => "good",
        State::Learned => "accent",
        State::Dismissed => "muted",
    }
}

/// A link's label: the page it opens.
fn label(link: &str) -> &str {
    let path = link.split('?').next().unwrap_or(link);
    match path.rsplit('/').next().unwrap_or("") {
        "errors" => "Errors",
        "goals" => "Goals",
        "features" => "Feature map",
        "releases" => "Releases",
        "replays" => "Replays",
        "tickets" => "Tickets",
        _ => "Focus board",
    }
}

fn row(a: &Action, pid: &str, admin: bool) -> Markup {
    let base = format!("/p/{pid}/actions/{}", a.id);
    html! {
        tr {
            th scope="row" {
                (a.finding.title)
                @for e in &a.finding.evidence { br; span.muted.small { (e) } }
                @if !a.finding.app_outcomes.is_empty() {
                    br; span.small { "Serves " @for (i, o) in a.finding.app_outcomes.iter().enumerate() { @if i > 0 { ", " } strong { (o.name) } } }
                }
                @if let Some((day, note)) = &a.proposed {
                    br; span.small { "Proposed by an agent on " (day) @if !note.is_empty() { ": " (note) } }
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
                span class={ "tag tone-" (tone(a.state)) } { (a.state.word()) }
                @if let Some(rel) = a.ticket.as_ref().and_then(|t| t.shipped_in.as_ref()) { br; span.muted.small { "in " code { (rel) } } }
                @if let Some((w, _)) = a.ticket.as_ref().and_then(|t| t.outcome.as_ref()) { br; span.muted.small { (w) } }
            }
            td.num { (format!("{:.2}", a.rank)) }
            @if admin {
                td.small {
                    @if matches!(a.state, State::New | State::Proposed) {
                        form method="post" action={ (base) "/approve" } {
                            (crate::product_memory::expect_fields())
                            button.btn.primary type="submit" { "Approve" }
                        }
                    }
                    form method="post" action={ (base) "/dismiss" } {
                        label.sr-only for={ "why-" (a.id) } { "Why dismiss it" }
                        input id={ "why-" (a.id) } type="text" name="reason" required maxlength="500" placeholder="Why (hidden 30 days)";
                        button.btn type="submit" { "Dismiss" }
                    }
                }
            }
        }
    }
}

/// The page: the ranked actions, with Approve and Dismiss for admins,
/// then the standing orders ([`orders_section`]).
pub fn next_actions(p: &ProjectInfo<'_>, v: &NextActions, admin: bool, orders: &Markup) -> Markup {
    let cols: Vec<crate::tables::Col<'_>> = [
        crate::tables::Col::Shown("Action"),
        crate::tables::Col::Shown("From"),
        crate::tables::Col::Signal("State"),
        crate::tables::Col::Num("Rank"),
    ]
    .into_iter()
    .chain(admin.then_some(crate::tables::Col::Shown("Decide")))
    .collect();
    layout(
        "Next actions",
        Some(p),
        html! {
            div.heading { div {
                h1 { "Next actions" }
                p.muted { "What to work on next: the board's findings, the errors, the missed goals and the feature map's errors in one list, ranked by impact × confidence. An agent proposes to take one (its ticket is drafted, nothing is posted); an admin approves it; the agent files the issue with its own tools and records its link; OpenLens then follows it to the release that ships it and to its measured effect." }
            } }
            @if !v.unavailable.is_empty() {
                p.muted.small { "Not read now, so missing from the list: " (v.unavailable.join("; ")) }
            }
            @if v.actions.is_empty() {
                section.card.empty aria-labelledby="no-actions" {
                    (crate::tables::empty_art())
                    div {
                        h2 #no-actions { "Nothing to act on" }
                        p { "No finding on the board, the errors, the goals or the feature map right now"
                            @if v.dismissed > 0 { " (" (v.dismissed) " dismissed for now)" } "." }
                        div.actions {
                            a.btn.primary href={ "/p/" (p.id) } { "Open the Focus board" }
                            a.btn href={ "/p/" (p.id) "/tickets" } { "Tickets" }
                        }
                    }
                }
            } @else {
                (crate::tables::TableCard {
                    label: "Next actions",
                    head: html! { h2 { (icon("task")) "Ranked" } },
                    cols: &cols,
                    body: html! { @for a in &v.actions { (row(a, p.id, admin)) } },
                    foot: html! {
                        @if v.more > 0 || v.dismissed > 0 {
                            p.muted.small {
                                @if v.more > 0 { (v.more) " more after the first 20. " }
                                @if v.dismissed > 0 { (v.dismissed) " dismissed for now." }
                            }
                        }
                    },
                }
                .render())
            }
            (orders)
        },
    )
}
