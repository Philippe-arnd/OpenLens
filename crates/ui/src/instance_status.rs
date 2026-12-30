//! The instance status page (#803) (its settings are in
//! `admin_status`). It follows the project page's rules (no shell, no script, no form, no
//! inline style, a refresh every minute, the system's theme) and prints
//! only what [`InstancePublic`] holds: sections under their public names,
//! never a project id. Each section shows its app's icon, addressed by
//! the section's place; its icon and name link to the app only when the
//! admin chose to (D-147).

use openlens_engine::commands::instance_status_page::{ICON_PATH, InstancePublic, Section};

use super::status_page::{announcement, app_name, art, at, component, day_bars, span, state_mark};
use super::*;

/// From this many apps, the page gives each one row (#1156).
const COMPACT_FROM: usize = 5;

/// One app in the compact view, at `place` from 1: a row with its state
/// and production's 90 days, its components below when it is `open` or
/// not operational. The row opens with a plain link, so the address keeps
/// it open when the page refreshes.
fn row(place: usize, s: &Section, open: bool, now: i64) -> Markup {
    let working = s.state == "operational";
    html! {
        section.card.status-row id={ "app-" (place) } {
            div.status-line {
                h2.status-app { (app_name(&format!("{ICON_PATH}?n={place}"), "20", &s.name, s.url.as_deref())) }
                (state_mark(s.state, state_words(s.state)))
            }
            @if let Some(c) = s.components.first() { (day_bars(c)) }
            @if let Some(t) = s.since.filter(|_| !working) {
                p.muted { "Since " (at(t)) "." }
            }
            @if working {
                @if open {
                    a.small href="/status" aria-label={ "Hide the details of " (s.name) } { "Hide the details" }
                } @else {
                    a.small href={ "/status?app=" (place) "#app-" (place) } aria-label={ "Show the details of " (s.name) } { "Show the details" }
                }
            }
        }
        @if open || !working {
            @for c in &s.components { (component(c, now, &html! {})) }
        }
    }
}

/// The public page, served at `/status`.
#[must_use]
pub fn instance_status_page(v: &InstancePublic, open: Option<usize>) -> Markup {
    let base = "/status";
    let now = v.generated_at;
    let compact = v.sections.len() >= COMPACT_FROM;
    let notices: Vec<i64> = v
        .sections
        .iter()
        .filter_map(|s| s.notice.as_ref().map(|n| n.id))
        .collect();
    let (current, past): (Vec<_>, Vec<_>) = v
        .announcements
        .iter()
        .filter(|a| !notices.contains(&a.item.id))
        .partition(|a| a.item.active || a.item.starts_at > v.generated_at);
    html! {
        (maud::DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                meta name="color-scheme" content="light dark";
                meta http-equiv="refresh" content="60";
                title { (v.name) }
                link rel="stylesheet" href=(crate::css_href());
                link rel="icon" type="image/svg+xml" href="/assets/favicon.svg";
                link rel="alternate" type="application/atom+xml" title={ (v.name) " announcements" } href={ (base) "/feed.atom" };
            }
            body.status-page {
                main.status {
                    header.status-head {
                        div {
                            h1 { (v.name) }
                            p.muted { "Service status" }
                        }
                    }
                    section.card.status-now {
                        (state_mark(v.state, &v.summary.text))
                    }
                    @for s in &v.sections {
                        @if let Some(n) = &s.notice {
                            section.card.status-list {
                                div.status-line { strong { (s.name) ": " (n.title) } span.tag.tone-info { "Notice" } }
                                @if !n.body.is_empty() { p.comment-body { (crate::announcements::linked(&n.body)) } }
                            }
                        }
                    }
                    @if !v.maintenance.is_empty() {
                        section.card.status-list {
                            h2 { "Planned maintenance" }
                            ul { @for m in &v.maintenance {
                                li {
                                    div.status-line {
                                        strong { (m.project) " · " (m.item.components.join(", ")) }
                                        @if m.item.state == "running" { span.tag.tone-info { "Now" } } @else { span.tag.tone-info { "Planned" } }
                                    }
                                    p.muted.small { (span(m.item.starts_at, Some(m.item.ends_at))) }
                                }
                            } }
                        }
                    }
                    @if !current.is_empty() {
                        section.card.status-list {
                            h2 { "Now" }
                            ul { @for a in &current { (announcement(&a.item, Some(&a.project))) } }
                        }
                    }
                    @for (k, s) in v.sections.iter().enumerate().filter(|_| compact) {
                        (row(k + 1, s, open == Some(k + 1), now))
                    }
                    @for (k, s) in v.sections.iter().enumerate().filter(|_| !compact) {
                        section.card.status-now {
                            div.status-line {
                                h2.status-app { (app_name(&format!("{ICON_PATH}?n={}", k + 1), "20", &s.name, s.url.as_deref())) }
                                (state_mark(s.state, state_words(s.state)))
                            }
                            @if let Some(t) = s.since.filter(|_| s.state != "operational") {
                                p.muted { "Since " (at(t)) "." }
                            }
                        }
                        @for c in &s.components { (component(c, now, &html! {})) }
                    }
                    (crate::uptime_views::legend())
                    @if !past.is_empty() {
                        section.card.status-list {
                            h2 { "Past announcements" }
                            ul { @for a in &past { (announcement(&a.item, Some(&a.project))) } }
                        }
                    }
                    @if v.incidents.is_empty() {
                        section.card.empty {
                            (art())
                            div {
                                h2 { "No incident in 90 days" }
                                p { "No component was detected down over the last 90 days." }
                            }
                        }
                    } @else {
                        section.card.table-card {
                            h2 { "Detected incidents, last 90 days" }
                            div.table-scroll { table {
                                thead { tr { th { "Service" } th { "Component" } th { "Down" } th.num { "Length" } } }
                                tbody { @for i in &v.incidents {
                                    tr {
                                        td { (i.project) }
                                        td { (i.item.component) @if i.item.ended_at.is_none() { " " span.tag.tone-bad { "Ongoing" } } }
                                        td { (span(i.item.started_at, i.item.ended_at)) }
                                        td.num { (openlens_engine::maintenance::length(i.item.seconds)) }
                                    }
                                } }
                            } }
                        }
                    }
                    footer.status-foot {
                        "Times are UTC. This page refreshes every minute (last at " (at(v.generated_at)) "). "
                        a href={ (base) ".json" } { "JSON" } " · "
                        a href={ (base) "/feed.atom" } { "Atom feed" } " · "
                        a href={ (base) "/badge.svg" } { "Badge" }
                        " · Served by OpenLens."
                    }
                }
            }
        }
    }
}
