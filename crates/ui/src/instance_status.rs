//! The instance status page (#803) and its settings page. The public page
//! follows the project page's rules (no shell, no script, no form, no
//! inline style, a refresh every minute, the system's theme) and prints
//! only what [`InstancePublic`] holds: sections under their public names,
//! never a project id. Each section shows its app's icon, addressed by
//! the section's place; its icon and name link to the app only when the
//! admin chose to (D-147).

use openlens_engine::commands::instance_status_page::{ICON_PATH, InstancePublic, Section};

use super::status_page::{
    announcement, app_name, art, at, component, no_address, row_bars, span, tone,
};
use super::*;

/// From this many apps, the page gives each one row (#1156).
const COMPACT_FROM: usize = 5;

/// One app in the compact view, at `place` from 1: a row with its state
/// and production's 90 days, its components below when it is `open` or
/// not operational. The row opens with a plain link, so the address keeps
/// it open when the page refreshes.
fn row(place: usize, s: &Section, open: bool) -> Markup {
    let working = s.state == "operational";
    html! {
        section.card.status-row id={ "app-" (place) } {
            div.status-line {
                h2.status-app { (app_name(&format!("{ICON_PATH}?n={place}"), "20", &s.name, s.url.as_deref())) }
                span class={ "tag " (tone(s.state)) } { (state_words(s.state)) }
            }
            @if let Some(c) = s.components.first() { (row_bars(c)) }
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
            @for c in &s.components { (component(c, &html! {})) }
        }
    }
}

/// The public page, served at `/status`.
#[must_use]
pub fn instance_status_page(v: &InstancePublic, open: Option<usize>) -> Markup {
    let base = "/status";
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
                        span class={ "tag " (tone(v.state)) } { (v.summary.text) }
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
                                        @if m.item.state == "running" { span.tag.tone-warn { "Now" } } @else { span.tag.tone-info { "Planned" } }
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
                        (row(k + 1, s, open == Some(k + 1)))
                    }
                    @for (k, s) in v.sections.iter().enumerate().filter(|_| !compact) {
                        section.card.status-now {
                            div.status-line {
                                h2.status-app { (app_name(&format!("{ICON_PATH}?n={}", k + 1), "20", &s.name, s.url.as_deref())) }
                                span class={ "tag " (tone(s.state)) } { (state_words(s.state)) }
                            }
                            @if let Some(t) = s.since.filter(|_| s.state != "operational") {
                                p.muted { "Since " (at(t)) "." }
                            }
                        }
                        @for c in &s.components { (component(c, &html! {})) }
                    }
                    p.muted.small.status-legend { "Green: no down time. Amber: down less than an hour. Red: down an hour or more. Grey: not checked. Days are UTC." }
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

/// One project of the settings page.
#[derive(Debug, Clone, Default)]
pub struct InstanceStatusRow {
    /// Project id (the form's field names).
    pub project: String,
    /// The project's name.
    pub name: String,
    /// Its public name on the page; empty: the project's name.
    pub public_name: String,
    /// Its own page's slug; `None` when that page is off.
    pub slug: Option<String>,
    /// Its app address, when one is set.
    pub address: Option<String>,
    /// Its section name links to the app (D-147).
    pub link: bool,
    /// Shown on the instance page.
    pub shown: bool,
    /// Its place on the page, from 1.
    pub order: Option<usize>,
}

/// What the settings page shows.
#[derive(Debug, Clone, Default)]
pub struct InstanceStatusSettings<'a> {
    /// The page is on.
    pub enabled: bool,
    /// Its title.
    pub title: String,
    /// Its full address.
    pub url: String,
    /// Selected projects first, then the others whose own page is on.
    pub rows: Vec<InstanceStatusRow>,
    /// Projects shown at most.
    pub max: usize,
    /// A notice after saving.
    pub notice: Option<&'a str>,
    /// Why saving failed.
    pub error: Option<&'a str>,
}

/// Administration → Status page.
#[must_use]
pub fn instance_status_settings(v: &InstanceStatusSettings<'_>) -> Markup {
    layout(
        "Instance status page",
        None,
        html! {
            div.heading { div {
                h1 { "Administration" }
                p.muted { "One public status page for the whole instance, with the projects you choose." }
            } }
            @if let Some(n) = v.notice { (flash(n)) }
            @if let Some(e) = v.error { p.alert role="alert" { (e) } }
            section.card.wide.form-card #instance-status {
                div {
                    h2 { (icon("pulse")) "Instance status page" }
                    p.muted.small {
                        "A read-only page anyone can open without signing in, with one section per project: its state, its components and their 90 daily bars, and the announcements and planned maintenance of every project shown, merged and labelled. "
                        "Each section is what the project's own status page shows, so only projects whose own page is on can be listed, and turning that page off takes the project off this one. Off by default."
                    }
                    p.small { @if v.enabled { span.tag.tone-good { "On" } " " a href=(v.url) { (v.url) } } @else { span.tag.tone-info { "Off" } " Its address will be " (v.url) } }
                }
                form method="post" action="/settings/status-page" {
                    div.form-grid {
                        div.field {
                            span { "Page" }
                            label.check { input type="checkbox" name="enabled" checked[v.enabled]; " Serve it to anyone" }
                            small { "Off: /status and its JSON, badge and feed answer 404." }
                        }
                        label.field {
                            span { "Title" }
                            input type="text" name="title" value=(v.title) placeholder="Status" maxlength="60";
                            small { "Shown at the top of the page and in the feed." }
                        }
                    }
                    @if v.rows.is_empty() {
                        p.muted { "No project has its own status page on yet. Turn one on in its Settings → Sharing, then come back to list it here." }
                    } @else {
                        div.table-scroll { table {
                            thead { tr { th { "Show" } th { "Project" } th { "Public name" } th { "Link to the app" } th { "Order" } } }
                            tbody { @for r in &v.rows {
                                tr {
                                    td { input type="checkbox" name={ "show:" (r.project) } checked[r.shown] aria-label={ "Show " (r.name) }; }
                                    td {
                                        (r.name)
                                        @match &r.slug {
                                            Some(s) => { " " span.muted.small.mono { "/status/" (s) } }
                                            None => { " " span.tag.tone-warn { "Its own page is off: not shown" } }
                                        }
                                    }
                                    td { input type="text" name={ "name:" (r.project) } value=(r.public_name) placeholder=(r.name) maxlength="60" aria-label={ "Public name of " (r.name) }; }
                                    td {
                                        label.check {
                                            input type="checkbox" name={ "link:" (r.project) } checked[r.link] aria-label={ "Link " (r.name) " to its app" };
                                            @match &r.address {
                                                Some(a) => { " " span.muted.small.mono { (a) } }
                                                None => { " " (no_address(&r.project)) }
                                            }
                                        }
                                    }
                                    td { input type="number" name={ "order:" (r.project) } value=[r.order] min="1" max=(v.max) aria-label={ "Place of " (r.name) }; }
                                }
                            } }
                        } }
                    }
                    small.muted { (v.max) " projects at most. Link to the app makes that project's app address public on this page and in its JSON (off by default). A dedicated host name (status.example.com) is a reverse-proxy rule: see the deploy guide." }
                    div.form-foot {
                        button.btn.primary type="submit" { "Save" }
                        p { "Saving replaces the published page at once." }
                    }
                }
            }
        },
    )
}
