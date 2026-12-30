//! The Tickets page.

use super::*;

/// One ticket in the list.
pub struct TicketRow {
    /// Title.
    pub title: String,
    /// insight, release, error, goal, map, route or retire.
    pub kind: String,
    /// Day recorded.
    pub created: String,
    /// The issue.
    pub url: Option<String>,
    /// The metric it should move.
    pub metric: Option<String>,
    /// The release that shipped it.
    pub shipped_in: Option<String>,
    /// Its issue was closed without being done: no release will ship it.
    pub dropped: bool,
    /// (conclusion, reason) of the finding on it.
    pub outcome: Option<(String, String)>,
    /// Who concluded and when, with the days measured.
    pub by: Option<String>,
    /// What was predicted of it and concluded (#1092).
    pub memory: Option<openlens_engine::commands::learnings::Tried>,
}

/// The tag tone of what a ticket did.
fn effect_tone(word: &str) -> &'static str {
    match word {
        "improved" => "good",
        "worse" => "bad",
        _ => "warn",
    }
}

/// Tickets and the learning log (#245, #551): an empty state until the
/// first ticket, else the tickets as a table; then the GitHub connection
/// as a form card (instance admins, D-254). OpenLens creates no ticket
/// (D-166): the agent files the issue and records its link, and it shows here.
/// `token`: one is stored, for every project, with or without a repository.
pub fn tickets(
    p: &ProjectInfo<'_>,
    rows: &[TicketRow],
    calibration: &[openlens_engine::commands::learnings::predictions::Calibration],
    (repo, token): (&str, bool),
    admin: bool,
) -> Markup {
    let measured: Vec<&TicketRow> = rows
        .iter()
        .filter(|r| r.outcome.as_ref().is_some_and(|o| o.0 != "no metric"))
        .collect();
    let improved = measured
        .iter()
        .filter(|r| r.outcome.as_ref().is_some_and(|o| o.0 == "improved"))
        .count();
    layout(
        "Tickets",
        Some(p),
        html! {
            div.heading { div {
                h1 { "Tickets" }
                p.muted { "From a finding to an issue, a release, and what it did: your agent files the issue with its own tools and records its link here; OpenLens follows it to the release that ships it and measures its metric whenever it is asked. Your agent reads those numbers and concludes, when the evidence is enough. The findings to act on, ranked, with what agents propose: " a href={ "/p/" (p.id) "/actions" } { "Next actions" } "." }
            } }
            @if !measured.is_empty() {
                // no_detail (#409): the measured tickets are listed below.
                section.tiles aria-label="Learning" {
                    (tile("mint", "star", "Changes that moved their metric", &format!("{improved} of {}", measured.len()), "as concluded on each ticket below"))
                }
            }
            @if rows.is_empty() {
                section.card.empty aria-labelledby="no-tickets" {
                    (crate::tables::empty_art())
                    div {
                        h2 #no-tickets { "No ticket yet" }
                        p { "Ask your agent to file it; it will appear here. It reads the finding's draft (" code { "ticket_draft" } "), files the issue in your tracker, then records its link (" code { "record_ticket" } "): OpenLens follows it to the release that ships it and measures the effect on request." }
                        div.actions {
                            a.btn.primary href={ "/p/" (p.id) } { "Open the Focus board" }
                            a.btn href={ "/p/" (p.id) "/errors" } { "Errors" }
                        }
                    }
                }
            } @else {
                (crate::tables::TableCard {
                    label: "Tickets",
                    head: html! { h2 { (icon("task")) "Tickets" } },
                    cols: &[
                        crate::tables::Col::Shown("Ticket"), crate::tables::Col::Shown("From"),
                        crate::tables::Col::Shown("Metric"), crate::tables::Col::Shown("Shipped in"),
                        crate::tables::Col::Shown("Effect"),
                    ],
                    body: html! { @for r in rows {
                        tr {
                            th scope="row" { @match &r.url { Some(u) => a href=(u) { (r.title) }, None => (r.title) } br; span.muted.small { (r.created) } }
                            td { span.tag.tone-info { (openlens_engine::commands::tickets::from_words(&r.kind)) } }
                            td.small { (r.metric.as_deref().unwrap_or("—")) }
                            td.small { @match &r.shipped_in { Some(s) => a href=(crate::releases::link(p.id, s)) { code { (s) } }, None => span.muted { @if r.dropped { "closed, not done" } @else { "not yet" } } } }
                            td.small { @match &r.outcome {
                                Some((w, ev)) => { span class={ "tag tone-" (effect_tone(w)) } { (openlens_engine::findings::words(w)) } br; span.muted { (ev) } @if let Some(by) = &r.by { br; span.muted { (by) } } },
                                None => span.muted { @if r.shipped_in.is_some() { "Not analysed yet" } @else if r.dropped { "—" } @else { "waiting" } },
                            } (crate::product_memory::beside(r.memory.as_ref())) }
                        }
                    } },
                    foot: html! {},
                }
                .render())
                (crate::product_memory::calibration(calibration, rows.iter().any(|r| r.memory.as_ref().is_some_and(|m| !m.predictions.is_empty()))))
            }
            @if admin {
                form.card.wide.form-card method="post" action={ "/p/" (p.id) "/tickets/target" } aria-labelledby="github-h" {
                    div.section-head {
                        h2 #github-h { (icon("code")) "GitHub" }
                        p { @if token { span.tag.tone-good { (icon("task")) "token stored" } } @else { span.tag { "no token" } } }
                    }
                    div.form-grid {
                        label.field { "Repository" input type="text" name="repo" value=(repo) placeholder="owner/name" maxlength="140"; small { "The app's repository, as owner/name: issues recorded on it are followed." } }
                        label.field { "Token"
                            input type="password" name="token" autocomplete="off" placeholder=(if token { "stored (leave empty to keep it)" } else { "fine-grained, Issues: read and write" });
                            small { "Stored encrypted (or set " code { "OPENLENS_GITHUB_TOKEN" } ") and shared by every project." }
                        }
                    }
                    (crate::project_settings::form_foot("Save", html! { "OpenLens opens no issue. It reads the recorded issues on this repository to know when they close, and comments the finding on them. Without it, your agent records the day an issue closed." }))
                }
            } @else if repo.is_empty() || !token {
                p.muted.small { "An instance admin links the app's GitHub repository here." }
            }
        },
    )
}
