//! The list of the Releases page (#1368): one line per release, with its
//! state in words, its days, and how many measures changed clearly against
//! the release before. A line opens in place on the rest: its share, its
//! people, its deploy, its time in staging, its finding, its notes, its
//! routes.

use maud::{Markup, html};
use openlens_engine::Filters;
use openlens_engine::deploys::Status;
use openlens_engine::release_changes::{ReleaseChanges, State as Counted};
use openlens_engine::releases::{PRODUCTION, Release, State};

use crate::components::detail_url;
use crate::delivery::span;
use crate::glossary::bubble;
use crate::page_head::days_read;
use crate::release_top::day;
use crate::rows::{ListLine, list_line_with};
use crate::{ReleasesView, pct, url_enc};

/// Where a release stands, in words, with the class of its dot.
fn state(x: &Release) -> (&'static str, String) {
    match x.state {
        State::Live => ("rl-dot live", "Live".to_owned()),
        State::RollingOut => (
            "rl-dot rolling",
            format!("Rolling out to {} of people", pct(x.share)),
        ),
        State::Superseded => ("rl-dot", "Replaced".to_owned()),
        State::RolledBack => ("rl-dot", "Rolled back".to_owned()),
        State::Failed => ("rl-dot", "Failed".to_owned()),
        State::Deploying => ("rl-dot rolling", "Deploying".to_owned()),
    }
}

/// The days it was seen; its deploy for one that never was.
fn days(x: &Release) -> String {
    if x.first_seen.is_empty() || x.events == 0 {
        let at = x.deployed_at.as_deref().map(day);
        return at.map_or_else(String::new, |d| days_read(d, d));
    }
    match x.state {
        State::Live | State::RollingOut => {
            let first = day(&x.first_seen);
            format!("Since {}", days_read(first, first))
        }
        _ => days_read(day(&x.first_seen), day(&x.last_seen)),
    }
}

/// How many measures changed clearly against the release before.
fn counts(c: Option<&ReleaseChanges>) -> Markup {
    let Some(c) = c else {
        return html! {};
    };
    html! {
        @match (c.state, c.better, c.worse) {
            (Counted::Compared, Some(better), Some(worse)) => {
                span class=(if better > 0 { "up" } else { "muted" }) { (better) " better" }
                " " span class=(if worse > 0 { "down" } else { "muted" }) { (worse) " worse" }
            }
            (Counted::NoReleaseBefore, ..) => span.muted { "No release before it" },
            (Counted::Failed, ..) => span.muted { "Could not be compared" },
            _ => span.muted { "Not compared yet" },
        }
    }
}

fn deploy_label(s: Status) -> &'static str {
    match s {
        Status::Started => "started",
        Status::Succeeded => "succeeded",
        Status::Failed => "failed",
        Status::RolledBack => "rolled back",
    }
}

/// When it was deployed, and how its last deploy ended.
fn deployed(x: &Release) -> Option<String> {
    match (&x.deployed_at, x.deploy) {
        (Some(t), Some(Status::Succeeded) | None) => Some(t.clone()),
        (Some(t), Some(s)) => Some(format!("{t}, then {}", deploy_label(s))),
        (None, Some(s)) => Some(deploy_label(s).to_owned()),
        (None, None) => None,
    }
}

/// What a line shows when it is open.
fn facts(v: &ReleasesView<'_>, i: usize, x: &Release) -> Vec<(&'static str, Markup)> {
    let list = v.list;
    let mut out = vec![(
        "Finding",
        crate::release_verdict::concluded(x.finding.as_ref()),
    )];
    if x.events > 0 {
        // Newest first within an environment: the one before is the next
        // line of the same environment.
        let mut older = list.releases.iter().skip(i + 1);
        let before = older.find(|y| y.environment == x.environment);
        // The change of the averages when they are ones: not of the whole
        // numbers shown.
        let change = before.and_then(|b| {
            let change = x.users_change.map(crate::board::relative);
            let change = change.or_else(|| crate::board::delta(x.users as f64, b.users as f64));
            Some((change?, b))
        });
        out.push((
            "Share",
            html! { (pct(x.share)) " of the people of the latest day" },
        ));
        out.push((
            "Users",
            html! {
                (x.users)
                @if let Some((d, b)) = change {
                    " " (crate::board::delta_mark(&d)) span.muted.small { " vs " (b.release) }
                }
            },
        ));
        out.push(("All visitors", html! { (x.all_visitors) }));
        out.push(("First seen", html! { (x.first_seen) }));
        out.push(("Last seen", html! { (x.last_seen) }));
    }
    if let Some(d) = deployed(x) {
        out.push(("Deployed", html! { (d) }));
    }
    if let Some(s) = x.staging_secs {
        let other = x.staged_as.as_ref().filter(|n| **n != x.release);
        out.push((
            "Time in staging",
            html! { (span(s)) @if let Some(n) = other { span.muted { " as " code { (n) } } } },
        ));
    }
    let runtime = crate::release_runtime::compact_line(x.runtime.as_ref());
    if !runtime.0.is_empty() {
        out.push(("Runtime", runtime));
    }
    // Those of the environment asked for, or of production.
    let theirs = v.asked.unwrap_or(PRODUCTION);
    let armed = list.armed.iter().find(|a| a.release == x.release);
    if let Some(a) = armed.filter(|_| x.environment == theirs) {
        out.push(("Read first", crate::release_impact::of(a)));
    }
    let mut notes = list.notes.releases.iter();
    if let Some(n) = notes.find(|n| n.release == x.release && n.environment == x.environment) {
        out.push(("Release notes", crate::release_notes::one(n)));
    }
    out
}

/// Where a line leads.
fn actions(pid: &str, v: &ReleasesView<'_>, i: usize, x: &Release) -> Markup {
    let here = x.environment == v.environment;
    let mut older = v.list.releases.iter().skip(i + 1);
    let before = older.find(|y| y.environment == x.environment && y.events > 0);
    html! {
        @if x.events > 0 {
            @if let Some(b) = before {
                a.btn.sm href={
                    "/p/" (url_enc(pid)) "/releases?env=" (url_enc(&x.environment))
                    "&release=" (url_enc(&x.release)) "&with=" (url_enc(&b.release))
                } { "Compare with " (b.release) }
            }
            a.btn.sm href=(detail_url(pid, "", &Filters {
                environment: x.environment.clone(),
                release: Some(x.release.clone()),
                ..Filters::default()
            })) { "Home on " (x.release) }
        }
        (crate::releases::waits(pid, v.waiting.filter(|_| here), &x.release))
    }
}

/// One release.
fn line(pid: &str, v: &ReleasesView<'_>, i: usize, x: &Release, several: bool) -> Markup {
    // One anchor per name: its newest line, whatever the environment.
    let mut all = v.list.releases.iter();
    let anchor = (all.position(|y| y.release == x.release) == Some(i))
        .then(|| format!("release-{}", x.release));
    let (dot, words) = state(x);
    let latest = v.list.latest.as_ref();
    let latest = latest.filter(|l| l.release == x.release && l.environment == x.environment);
    let late = v.latest_late
        && x.environment == v.environment
        && v.comparable().first() == Some(&x.release.as_str());
    let more = html! {
        @if let Some(l) = latest { (crate::release_verdict::latest(pid, l, &v.list.timezone)) }
        @if late { p.muted.small role="status" { "Its measures and routes are being read. Reload the page in a moment." } }
    };
    list_line_with(
        &ListLine {
            id: anchor.as_deref(),
            cells: html! {
                strong.rl-name { (x.release) }
                span.rl-state {
                    span class=(dot) aria-hidden="true" {}
                    span { (words) @if several { span.muted { ", " (x.environment) } } }
                }
                span.rl-days { (days(x)) }
                span.rl-counts { (counts(x.changes.as_ref())) }
            },
            facts: facts(v, i, x),
            actions: actions(pid, v, i, x),
            open: false,
        },
        &more,
    )
}

/// Every release, newest first within an environment.
pub(crate) fn card(pid: &str, v: &ReleasesView<'_>) -> Markup {
    let r = v.list;
    let mut environments = r.releases.iter().map(|x| x.environment.as_str());
    let first = environments.next();
    let several = environments.any(|e| Some(e) != first);
    html! {
        section.card.rl-list aria-labelledby="rl-list-h" {
            div.title-row {
                h2 #rl-list-h { "All releases" }
                (bubble("rl-list-about", "this list", html! {
                    "Better and worse count the measures with a clear change against the release before, in " (v.environment) ". Last " (r.days) " days, times in " (r.timezone) "."
                }))
            }
            @if let Some(day) = &r.read_from { p.muted.small { "The days before " (day) " were not read: there are more releases and days than one read returns. States and shares rest on the days since." } }
            @if let Some(n) = r.kept_per_day { p.muted.small { "There are more releases and days than one read returns: states and shares rest on " (n) " releases a day at most, those with the most people first, with a part kept for every environment." } }
            div { @for (i, x) in r.releases.iter().enumerate() { (line(pid, v, i, x, several)) } }
            @if r.changes_left_out > 0 {
                p.muted.small { "The older releases have no count: open one to compare it." }
            }
        }
    }
}
