//! The weekly digest's page (#1445): which week, its story, then four cards:
//! the numbers, what to decide, what changed and what people said. The other
//! parts are in a closed "More of this week". The same page is what a share
//! link shows, without what stays inside the team.

use super::*;
use crate::digest_story as parts;
use crate::draw::Tone;
use openlens_engine::{Digest, MapStatus, Measure, Quote};

/// What the page shows.
pub struct DigestView<'a> {
    /// The digest.
    pub digest: &'a Digest,
    /// The texts of the week that this reader may read; none when they could
    /// not be read. Never on a share link.
    pub quotes: Option<&'a [Quote]>,
    /// What it says about the email.
    pub email: DigestEmail,
}

/// What the page says to its reader about the email of a Monday.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DigestEmail {
    /// Nothing: a share link, or a server without a mail server, which the
    /// reader does not run.
    Nothing,
    /// What the admin has to set on the server.
    ToSet(&'static str),
    /// A mail server without a sender, for a reader who does not run it.
    NoSender,
    /// The reader has no address: the owner's sign-in, or the admin token.
    Nobody,
    /// The reader is in the list of the server's settings.
    BySettings,
    /// The reader chooses: on or off.
    Choice(bool),
    /// Their choice could not be read.
    Unread,
}

/// Decisions named on the page; a button leads to all of them.
const DECISIONS: usize = 2;

/// "21 December" for a day.
pub fn day_words(day: chrono::NaiveDate) -> String {
    let day = day.to_string();
    days_read(&day, &day)
}

/// Whether the part `what` could not be read.
pub(crate) fn not_read(d: &Digest, what: &str) -> bool {
    d.unread.iter().any(|u| u == what)
}

/// The weekly digest page.
pub fn digest(p: &ProjectInfo<'_>, v: &DigestView<'_>) -> Markup {
    let d = v.digest;
    let monday = day_words(d.week.days().0);
    let head = PageHead {
        title: "Digest",
        about: Some(html! {
            "A week, Monday to Sunday in UTC, against the 7 days before it, on production. "
            @if matches!(v.email, DigestEmail::Choice(_) | DigestEmail::BySettings | DigestEmail::Nobody) {
                "The same text goes by email every Monday, with links to each page. "
            }
            (by_email(v.email))
        }),
        line: html! {
            "Week of " (monday)
            @if d.week.so_far() { " so far, the first of this app" } @else { ", against the week before" }
        },
        actions: html! {
            @if !shared() { (week_picker(p.id, d)) }
            @if let DigestEmail::Choice(on) = v.email { (email_switch(p.id, on)) }
        },
    };
    layout(
        "Weekly digest",
        Some(p),
        html! {
            // Outside of the rest: the shell puts the tabs under it.
            (page_head(&head))
            div.digest {
                @if v.email == DigestEmail::Unread {
                    p.muted { "Whether it is emailed to you could not be read now." }
                }
                @if let Some(p) = &d.population { (crate::population_note(&p.note)) }
                section.card.pad aria-label="The week in short" { p.dg-story { (story(&d.story)) } }
                div.dg-cards {
                    (the_numbers(d))
                    @if !shared() { (to_decide(p.id, d)) }
                    (what_changed(p.id, d))
                    @if !shared() { (what_people_said(p.id, v)) }
                }
                (more(p, d))
            }
        },
    )
}

/// The reader's own switch: a button that sends a form, so it works without a
/// script, with its state in a word beside its drawing.
fn email_switch(pid: &str, on: bool) -> Markup {
    html! {
        form.dg-email method="post" action={ "/p/" (pid) "/digest/email" } {
            input type="hidden" name="email" value=(if on { "off" } else { "on" });
            button.btn type="submit" role="switch" aria-checked=(on) {
                "Email me every Monday " span.dg-knob aria-hidden="true" {} strong { @if on { "On" } @else { "Off" } }
            }
        }
    }
}

/// The sentences of the week, with what the first one opens on in bold: how
/// many people came.
fn story(said: &[String]) -> Markup {
    let all = said.join(" ");
    html! {
        @match all.split_once(", ") {
            Some((who, rest)) => { strong { (who) } ", " (rest) },
            None => (all),
        }
    }
}

/// Why the reader has no switch for the email, behind the ⓘ of the page.
fn by_email(email: DigestEmail) -> Markup {
    let said = match email {
        DigestEmail::Nothing | DigestEmail::Choice(_) | DigestEmail::Unread => return html! {},
        DigestEmail::ToSet(what) => format!("By email: {what}."),
        DigestEmail::NoSender => {
            "By email: not yet, the server has no address to send from. An admin can set it."
                .to_owned()
        }
        DigestEmail::Nobody => {
            "To get it by email, sign in as yourself: the owner's sign-in has no address."
                .to_owned()
        }
        DigestEmail::BySettings => "Sent to you by the server's settings.".to_owned(),
    };
    html! { (said) }
}

/// The weeks that can be read, as a form that works without a script.
fn week_picker(pid: &str, d: &Digest) -> Markup {
    let current = d.week.days().0;
    html! {
        form.dg-pick method="get" action={ "/p/" (pid) "/digest" } aria-label="Pick a week" data-autosubmit {
            select name="week" aria-label="Week" {
                @if d.week.so_far() { option value="" selected { "This week so far" } }
                @for m in d.week.mondays() {
                    option value=(m) selected[!d.week.so_far() && m == current] { "Week of " (day_words(m)) }
                }
            }
            button.btn type="submit" { "Show" }
        }
    }
}

/// What a map push did to the feature a measure is on (#1001).
fn map_note(d: &Digest, m: &Measure) -> Option<String> {
    let key = m
        .kpi
        .strip_prefix("success:")
        .or_else(|| m.kpi.strip_prefix("feature_adoption:"))?;
    d.map_status.get(key).map(status_words)
}

/// How a push touched a feature, in words.
fn status_words(s: &MapStatus) -> String {
    match s {
        MapStatus::Added { .. } => "new in the map".to_owned(),
        MapStatus::Changed { on } => format!("map changed on {on}"),
    }
}

/// The change of a measure. A colour only when the range of a share leaves
/// zero out, with an icon that says the same; a count of people has an arrow
/// and no colour, since nothing says how sure it is.
fn moved(m: &Measure) -> Markup {
    let Some(by) = m.moved() else {
        return html! { span.muted { "—" } };
    };
    match (m.clear, m.wanted()) {
        (Some(false), _) => html! { span.muted { "No clear change" } },
        (Some(true), Some(wanted)) => {
            let tone = if wanted { Tone::Better } else { Tone::Worse };
            rows::state(&by, tone)
        }
        // "+0" once rounded.
        _ if !by.contains(|c: char| matches!(c, '1'..='9')) => {
            html! { span.muted { "No change" } }
        }
        _ => {
            let glyph = if by.starts_with('+') { "up" } else { "down" };
            html! { span.muted { (icon(glyph)) (by) } }
        }
    }
}

/// The measures Home follows and those with a goal.
fn the_numbers(d: &Digest) -> Markup {
    let missing: Vec<&str> = [
        "the sessions with errors",
        "the performance",
        "the features with a goal",
        "the measures with a goal",
    ]
    .into_iter()
    .filter(|what| not_read(d, what))
    .collect();
    html! {
        section.card.pad aria-labelledby="dg-numbers" {
            div.title-row {
                h2 id="dg-numbers" { "The numbers" }
                (crate::glossary::bubble("digest-numbers", "The numbers", html! {
                    "The measures Home follows and those with a goal. A change of a share is coloured only when its 95% range leaves zero out."
                }))
            }
            ul.dg-rows {
                @for m in &d.measures {
                    li.dg-num {
                        span.dg-name {
                            strong { (m.name) }
                            @if let Some(n) = map_note(d, m) { span.muted.small { (n) } }
                            @if m.now.is_none() { span.muted.small { (m.note.unwrap_or("Not measured")) } }
                        }
                        @if let Some(now) = m.value() {
                            span.dg-value {
                                strong.num { (now) } " "
                                span.muted.small { @match m.value_before() { Some(b) => { (b) " before" }, None => "not measured before" } }
                            }
                            span.dg-moved { (moved(m)) }
                        }
                    }
                }
            }
            @if !missing.is_empty() { p.muted.small { "Could not be read now: " (missing.join(", ")) "." } }
            @if let Some(c) = &d.map_change {
                p.muted.small { "Feature map updated on " (c.on) " ("
                    @if let Some(f) = c.from { "v" (f) } @else { "no map" }
                    " → v" (c.to) "): trends of the changed features are not comparable." }
            }
        }
    }
}

/// A line of a card: a link when `href` leads somewhere.
fn line(href: Option<String>, title: &str, note: &str) -> Markup {
    let cells = rows::line_title(title, note);
    match href.filter(|_| !shared()) {
        Some(href) => rows::link_line(&href, cells),
        None => html! { div.dg-line { (cells) } },
    }
}

/// The decisions waiting (#1091), and when the app was last analysed: an
/// empty list never reads as "all is well" (D-212).
fn to_decide(pid: &str, d: &Digest) -> Markup {
    let actions = format!("/p/{pid}/actions");
    html! {
        section.card.pad aria-labelledby="dg-decide" {
            h2 id="dg-decide" { "To decide" }
            @if let Some(w) = &d.decisions {
                @for t in w.titles.iter().take(DECISIONS) { (line(Some(actions.clone()), t, "")) }
                p.dg-all { a.btn href=(actions) { @if w.waiting == 1 { "See it" } @else { "See the " (w.waiting) } } }
            } @else if d.week.past() {
                p.muted { "What waited that week is not kept. " a href=(actions) { "Next actions" } " has what waits now." }
            } @else if not_read(d, "the decisions waiting") {
                p.muted { "The decisions could not be read now." }
            } @else {
                p { "Nothing waits for you." }
            }
            @if !d.week.past() {
                p.muted.small { (crate::analysed::last(d.last_analysis.as_ref(), d.findings_unavailable.is_some())) "." }
            }
        }
    }
}

/// The releases and the flags of the week, and the alerts still open.
fn what_changed(pid: &str, d: &Digest) -> Markup {
    let to = |page: &str| Some(format!("/p/{pid}/{page}"));
    let shipped = d.release_week.as_ref().map_or(0, |w| w.shipped);
    let more = shipped.saturating_sub(d.releases.len());
    let flags = d.rollouts.as_deref().unwrap_or_default();
    let alerts = d.alerts_open.as_deref().unwrap_or_default();
    let nothing = d.releases.is_empty() && flags.is_empty() && alerts.is_empty();
    let missing: Vec<&str> = ["the releases", "the flags changed", "the open alerts"]
        .into_iter()
        .filter(|what| not_read(d, what))
        .collect();
    html! {
        section.card.pad aria-labelledby="dg-changed" {
            h2 id="dg-changed" { "What changed" }
            @for (name, said) in &d.releases {
                (line(to("releases?env=production"), name, said))
            }
            @if more > 0 { p.muted.small { "And " (more) " more release" @if more != 1 { "s" } "." } }
            @for f in flags { (line(to("flags"), &f.flag, &format!("Flag {}", f.words()))) }
            @for a in alerts {
                (line(to("rules"), &format!("Still open: {}", a.cause), &format!("Alert since {}", a.since)))
            }
            @if nothing && missing.is_empty() {
                p.muted { @if shared() { "No release this week." } @else { "No release and no flag changed this week." } }
            }
            @if !missing.is_empty() { p.muted.small { "Could not be read now: " (missing.join(", ")) "." } }
        }
    }
}

/// The feedback of the week: its counts, and two texts at most for a reader
/// who may read them.
fn what_people_said(pid: &str, v: &DigestView<'_>) -> Markup {
    let d = v.digest;
    html! {
        section.card.pad aria-labelledby="dg-said" {
            h2 id="dg-said" { "What people said" }
            @for q in v.quotes.unwrap_or_default() {
                p.dg-quote { "“" (q.text) "”" @if let Some(f) = &q.feature { " " span.muted.small { (f) } } }
            }
            @if v.quotes.is_none() { p.muted.small { "The texts could not be read now." } }
            @if let Some(f) = &d.feedback {
                p.muted {
                    strong { (f.total) } " this week"
                    @if let Some(m) = f.mean { ", " (format!("{m:.1}")) " of 5 on average" }
                    ", " (f.low) " rated 1 or 2."
                    @if let Some((k, n)) = &f.top { " Most about " code { (k) } " (" (n) ")." }
                }
            } @else if not_read(d, "the feedback") {
                p.muted { "The feedback could not be read now." }
            } @else {
                p.muted { "Nobody sent feedback this week." }
            }
            p.dg-all { a.btn.ghost href={ "/p/" (pid) "/feedback" } { "All feedback" } }
        }
    }
}

/// Every other part of the week, closed.
fn more(p: &ProjectInfo<'_>, d: &Digest) -> Markup {
    let a_day = if d.population.is_some() { " a day" } else { "" };
    html! {
        details.card.disclose.dg-more {
            summary { h2 { "More of this week" } (icon("chev")) }
            div.body {
                @if !d.not_kept.is_empty() {
                    p.muted.small { "Known for now only, and not kept for a past week: " (d.not_kept.join(", ")) "." }
                }
                section.kpis aria-label="Key numbers" {
                    (digest_tile(&format!("All visitors{a_day}"), d.visitors.now, d.visitors.before, d.visitors.change()))
                    @for (label, x) in [("Sessions", &d.sessions), ("Errors", &d.errors)] {
                        (digest_tile(label, x.now, x.before, x.change()))
                    }
                }
                @if d.failed_requests > 0 { p.muted.small { (compact(d.failed_requests)) " failed requests, counted apart from the errors." } }
                @if !d.tasks.is_empty() {
                    (crate::features::table_card(
                        "Completed tasks",
                        html! { h2 { (icon("task")) "Completed tasks" } },
                        html! { th scope="col" { span.sr-only { "Metric" } } (th_num("This week")) (th_num("Week before")) (th_num("Change")) },
                        html! { @for (k, t) in &d.tasks { (task_row(k, t, d.map_status.get(k))) } },
                        html! {},
                    ))
                }
                (parts::findings(d))
                (parts::people(d))
                (parts::parts(p.id, d))
                @if d.goals_unread {
                    section.card.pad { h2 { (icon("star")) "Goals" } p.muted { "The goals could not be read now." } }
                }
                @if !d.goals.is_empty() || !d.objectives_missed.is_empty() {
                    section.card.pad {
                        h2 { (icon("star")) "Goals" }
                        ul.plain-list {
                            @for o in &d.objectives_missed { li { span.tag.tone-bad { (icon("alert")) "objective missed" } " " (o) } }
                            @for (line, st) in &d.goals { li { (line) " — " strong { (st) } } }
                        }
                    }
                }
            }
        }
    }
}

/// A week's change as the board's delta (#551): an icon and the signed
/// change. Counts have no range, so an arrow and no colour (D-253).
fn digest_delta(change: Option<f64>) -> Markup {
    match change {
        None => html! { span.delta.flat title="nothing the week before to compare with" { "—" } },
        Some(c) => {
            let (glyph, text) = if c.abs() < 0.005 {
                ("right", "same".to_owned())
            } else {
                (
                    if c > 0.0 { "up" } else { "down" },
                    format!("{:+.0}%", c * 100.0).replacen('-', "−", 1),
                )
            };
            html! { span.delta.flat { (icon(glyph)) (text) } }
        }
    }
}

/// One read-only KPI tile of the digest: this week, and the change
/// against the week before.
fn digest_tile(label: &str, now: i64, before: i64, change: Option<f64>) -> Markup {
    html! {
        div.kpi-slot {
            div.card.kpi {
                div.kpi-head { span { (label) } }
                div.kpi-mid { div.kpi-value { (compact(now)) } }
                div.kpi-foot { (digest_delta(change)) span { "vs " (compact(before)) " the week before" } }
            }
        }
    }
}

/// One completed task's row of the digest page. A map push inside the
/// two weeks (#1001) puts its note under the label; an added feature has
/// no change to show.
fn task_row(key: &str, x: &openlens_engine::Delta, map: Option<&MapStatus>) -> Markup {
    let note = map.map(status_words);
    let added = matches!(map, Some(MapStatus::Added { .. }));
    html! {
        tr {
            th scope="row" {
                "Completed: " (key)
                @if let Some(n) = &note { br; span.small.muted { (n) } }
            }
            td.num { strong { (compact(x.now)) } }
            td.num.muted { (compact(x.before)) }
            td.num {
                @if added {
                    span.delta.flat title="not in the map the week before" { "—" }
                } @else {
                    (digest_delta(x.change()))
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "digest_page_tests.rs"]
mod tests;
