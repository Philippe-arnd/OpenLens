//! The top of the Releases page (#1368): the live release against the one
//! before, or the two asked for. The measures whose change is clear come
//! first, better then worse; every other one is a click away.
//!
//! *Better* and *worse* are the definition of each measure and say nothing
//! of the release: what it did is a finding, written by the owner or their
//! agent. A period is never called quiet here: a note of the timeline says
//! it, when somebody wrote one.

use maud::{Markup, html};
use openlens_engine::Filters;
use openlens_engine::board_verdict::row;
use openlens_engine::verdict::{BETTER, Check, Report, WORSE, each_once};

use crate::components::detail_url;
use crate::feature_line::points;
use crate::glossary::bubble;
use crate::page_head::days_read;
use crate::{ReleasesView, icon, pct, url_enc};

/// Clear changes shown on each side; the others are in the full list.
const SHOWN: usize = 8;
/// Notes shown under the dates.
const NOTES: usize = 3;

/// The comparison at the top of the page.
#[derive(Debug, Clone, Copy)]
pub enum TopRelease<'a> {
    /// No release of the environment had traffic.
    Nothing,
    /// Two releases, or one and the days before it.
    Compared(&'a Report),
    /// What was asked for cannot be compared: why, in words.
    Refused(&'a str),
    /// It takes longer than the page waits for it (D-481).
    BeingCompared,
    /// It could not be read now.
    Unread,
}

/// The card.
pub(crate) fn card(pid: &str, v: &ReleasesView<'_>) -> Markup {
    let page = format!(
        "/p/{}/releases?env={}",
        url_enc(pid),
        url_enc(v.environment)
    );
    html! {
        @match v.top {
            TopRelease::Compared(r) => (compared(pid, v, r)),
            TopRelease::Refused(why) => section.card.rl-top role="alert" {
                p { (why) }
                p { a href=(page) { "Back to the live release" } }
            },
            TopRelease::BeingCompared => section.card.rl-top role="status" {
                p.muted { "The releases are being compared. Reload the page in a moment." }
            },
            TopRelease::Unread => section.card.rl-top role="status" {
                p.muted { "The comparison could not be read right now. Reload the page in a moment." }
            },
            TopRelease::Nothing => section.card.rl-top {
                p.muted { "No release has traffic in " (v.environment) " yet, so there is nothing to compare." }
            },
        }
    }
}

/// The day of a time of the list (`YYYY-MM-DD HH:MM`).
pub(crate) fn day(at: &str) -> &str {
    at.get(..10).unwrap_or(at)
}

/// The days the release was seen, and those it is compared with.
fn periods(v: &ReleasesView<'_>, r: &Report) -> (Option<String>, Option<String>) {
    let mut all = v.list.releases.iter();
    let this = all.find(|x| x.release == r.release && x.environment == r.environment);
    (
        this.map(|x| days_read(day(&x.first_seen), day(&x.last_seen))),
        r.baseline
            .as_ref()
            .map(|b| days_read(day(&b.from), day(&b.to))),
    )
}

fn compared(pid: &str, v: &ReleasesView<'_>, r: &Report) -> Markup {
    let title = match &r.previous_release {
        Some(before) => format!("{} against {before}", r.release),
        None => r.release.clone(),
    };
    let (this, before) = periods(v, r);
    let concluded = crate::release_verdict::concluded(r.finding.as_ref());
    let once = each_once(&r.checks);
    let of = |clear: &str| -> Vec<&Check> {
        let all = once.iter().copied();
        all.filter(|c| c.clear == Some(clear)).collect()
    };
    let (better, worse) = (of(BETTER), of(WORSE));
    let new = r.current.new_errors.len();
    let errors = to(pid, r, "/errors");
    let compared = better.len() + worse.len() + r.unclear > 0;
    html! {
        section.card.rl-top aria-labelledby="rl-top-h" {
            div.rl-head {
                div.title-row {
                    h2 #rl-top-h { (title) }
                    (bubble("rl-about", "this comparison", html! {
                        "Only the measures whose change is clear: the range of the difference (95%) leaves out zero. Better or worse is the definition of each measure, not what the release is worth. "
                        @if let (Some(this), Some(b)) = (&this, &before) { (this) ", against " (b) ". " }
                        @if r.finding.is_none() { (concluded) }
                    }))
                }
                @if let Some(this) = &this { span.muted.small { (this) } }
            }
            @if v.notes.is_none() { p.muted.small { "The notes of these days could not be read now." } }
            @let notes = v.notes.unwrap_or_default();
            @for (day, text) in notes.iter().take(NOTES) {
                p.muted.small { "Note, " (days_read(day, day)) ": " (text) }
            }
            @if notes.len() > NOTES {
                p.small { a href={ "/p/" (url_enc(pid)) "/timeline?show=notes" } { (notes.len() - NOTES) " more on the timeline" } }
            }
            @if r.finding.is_some() { p.rl-said { (concluded) } }
            @if better.is_empty() && worse.is_empty() {
                @if compared {
                    p { strong { "No clear change" } }
                } @else if r.previous.is_some() {
                    p.muted { "No measure could be compared: each needs numbers on both sides." }
                } @else {
                    p.muted { "Nothing came before it to compare it with." }
                }
            } @else {
                div.rl-sides {
                    (side(pid, v, r, "Better", &better))
                    (side(pid, v, r, "Worse", &worse))
                }
            }
            div.rl-foot {
                (others(v, r, &once))
                @if new > 0 {
                    a href=(errors) { (new) @if new == 1 { " new error" } @else { " new errors" } }
                }
                (crate::releases::waits(pid, v.waiting, &r.release))
            }
        }
    }
}

/// The measures that changed clearly one way.
fn side(pid: &str, v: &ReleasesView<'_>, r: &Report, name: &str, all: &[&Check]) -> Markup {
    let (class, glyph) = if name == "Better" {
        ("rl-side up", "check")
    } else {
        ("rl-side down", "arrow-down")
    };
    html! {
        div class=(class) {
            h3 { (icon(glyph)) (name) }
            @if all.is_empty() { p.muted { "No measure" } }
            @for c in all.iter().take(SHOWN) {
                a.rl-measure href=(leads_to(pid, r, c)) { (measure(v, r, c)) }
            }
            @if all.len() > SHOWN { p.muted.small { (all.len() - SHOWN) " more in the full list" } }
        }
    }
}

/// The page that says more on a measure, on this release.
fn leads_to(pid: &str, r: &Report, c: &Check) -> String {
    let feature;
    let path = match c.kind {
        "feature" | "use" | "feature_errors" => {
            feature = format!("/features/{}", url_enc(&c.key));
            feature.as_str()
        }
        "errors" => "/errors",
        "kpi" if c.key == "error_rate" => "/errors",
        "mood" => "/feedback",
        "route" | "runtime" => "/routes",
        _ => "",
    };
    to(pid, r, path)
}

/// A page of the app, on this release.
fn to(pid: &str, r: &Report, path: &str) -> String {
    detail_url(
        &url_enc(pid),
        path,
        &Filters {
            environment: r.environment.clone(),
            release: Some(r.release.clone()),
            ..Filters::default()
        },
    )
}

/// The label of a feature's measure as a column of names reads best: the
/// name the map gives the feature (else its key), then what is measured.
fn named(v: &ReleasesView<'_>, c: &Check, label: String) -> String {
    let (of, what) = match c.kind {
        "feature" => ("Success rate of ", "finished"),
        "use" => ("People who used ", "used by"),
        "feature_errors" => ("Sessions with errors on ", "sessions with errors"),
        _ => return label,
    };
    let rest = label.strip_prefix(of).and_then(|l| l.strip_prefix(&c.key));
    let Some(rest) = rest else { return label };
    let name = v.names.get(&c.key).unwrap_or(&c.key);
    format!("{name}{rest}, {what}")
}

/// A measure: its name, before and now, and the change when it is clear.
fn measure(v: &ReleasesView<'_>, r: &Report, c: &Check) -> Markup {
    let x = row(r, c);
    let label = named(v, c, x.label);
    let change = c.previous.filter(|_| c.clear.is_some() && c.share);
    html! {
        span.rl-what { (label) }
        " " span.num {
            @if let Some(p) = c.previous.filter(|_| c.share) {
                span.muted { (pct(p)) " to" } " "
            } @else if let Some(p) = &x.from {
                span.muted { (p) " to" } " "
            }
            strong { (x.to) }
        }
        @if let Some(p) = change { " " span.rl-change { (points(c.current, p)) } }
    }
}

/// The measures without a clear change, in one line that opens every one of
/// them, with its range and both samples.
fn others(v: &ReleasesView<'_>, r: &Report, all: &[&Check]) -> Markup {
    let (unclear, none) = (r.unclear, r.without_range);
    let clear = r.better + r.worse;
    html! {
        @if !all.is_empty() {
            details.rl-all {
                summary {
                    @if unclear > 0 {
                        (unclear) @if clear > 0 { " other" } @if unclear == 1 { " measure" } @else { " measures" } ": no clear change"
                    }
                    @if none > 0 {
                        @if unclear > 0 { " · " }
                        (none) @if unclear == 0 { @if none == 1 { " measure" } @else { " measures" } } " without a range"
                    }
                    @if unclear + none == 0 { "Every measure" }
                    (icon("chev"))
                }
                p.muted.small { "Every measure, before and now. The range is where the difference lies 95 times in 100; n is the sample before and now. A new error, a time or an average has no range, so nothing says if its change is clear." }
                @for c in all {
                    @if c.kind == "feature" && c.n.is_none() {
                        p.rl-line.small { (c.note) }
                    } @else {
                        @let x = row(r, c);
                        div.rl-line {
                            div.rl-measure { (measure(v, r, c)) }
                            @if x.interval.is_some() || x.sample.is_some() {
                                p.muted.small {
                                    @if let Some(i) = &x.interval { (i) }
                                    @if let Some(n) = &x.sample { @if x.interval.is_some() { ", " } "n " (n) }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "release_top_tests.rs"]
mod tests;
