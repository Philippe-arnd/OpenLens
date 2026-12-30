//! The Releases page (#1368): the live release against the one before
//! ([`crate::release_top`]), then every release, one line each
//! ([`crate::releases_list`]), and the delivery metrics, folded. The deploy
//! hook is on the Install page of the settings (#1369).

use std::collections::BTreeMap;

use super::*;
use crate::release_top::TopRelease;
use openlens_engine::delivery::Delivery;
use openlens_engine::releases::{Releases, State};

/// The line of `release` on the Releases page of `project`.
pub(crate) fn link(project: &str, release: &str) -> String {
    format!("/p/{project}/releases#release-{}", url_enc(release))
}

/// [`link`], for the server: a timeline entry opens its release (#1380).
#[must_use]
pub fn release_link(project: &str, release: &str) -> String {
    link(project, release)
}

/// What the Releases page shows.
pub struct ReleasesView<'a> {
    /// `releases.list`.
    pub list: &'a Releases,
    /// The newest release is still being compared by layer (D-481).
    pub latest_late: bool,
    /// The environment asked for; none for every one.
    pub asked: Option<&'a str>,
    /// The environments to choose from.
    pub environments: &'a [String],
    /// The environment whose releases are compared.
    pub environment: &'a str,
    /// The comparison at the top.
    pub top: TopRelease<'a>,
    /// The notes of the timeline in the two periods compared, `(day, text)`;
    /// none when they could not be read.
    pub notes: Option<&'a [(String, String)]>,
    /// The decisions that wait on each release of `environment`; none when
    /// they could not be read.
    pub waiting: Option<&'a BTreeMap<String, usize>>,
    /// The name of each feature of the map, by key.
    pub names: &'a BTreeMap<String, String>,
    /// `releases.delivery`; none when it could not be read.
    pub delivery: Option<&'a Delivery>,
}

impl ReleasesView<'_> {
    /// The releases of the environment compared that had traffic, newest
    /// first: those that can be compared.
    pub(crate) fn comparable(&self) -> Vec<&str> {
        let all = self.list.releases.iter();
        all.filter(|x| x.environment == self.environment && x.events > 0)
            .map(|x| x.release.as_str())
            .collect()
    }
}

/// How many decisions wait about `release`, with the link to them; nothing
/// when none does.
pub(crate) fn waits(pid: &str, waiting: Option<&BTreeMap<String, usize>>, release: &str) -> Markup {
    let n = waiting.and_then(|w| w.get(release)).copied().unwrap_or(0);
    html! {
        @if n > 0 {
            a href={ "/p/" (url_enc(pid)) "/actions" } {
                (n) @if n == 1 { " recommendation" } @else { " recommendations" } " about " (release)
            }
        }
    }
}

/// What is live and what rolls out, in one line: "v2.4 is live, v2.5 reaches
/// 20% of people".
fn now(v: &ReleasesView<'_>) -> String {
    let of = |state: State| {
        let mut all = v.list.releases.iter();
        all.find(|x| x.environment == v.environment && x.state == state)
    };
    let live = of(State::Live).map(|x| format!("{} is live", x.release));
    let rolling =
        of(State::RollingOut).map(|x| format!("{} reaches {} of people", x.release, pct(x.share)));
    let said: Vec<String> = live.into_iter().chain(rolling).collect();
    said.join(", ")
}

/// The choice of an environment.
fn environments(page: &str, v: &ReleasesView<'_>) -> Markup {
    if v.environments.len() < 2 && v.asked.is_none() {
        return html! {};
    }
    let hrefs: Vec<String> = v
        .environments
        .iter()
        .map(|e| format!("{page}?env={}", url_enc(e)))
        .collect();
    let choice = |label, href, on| crate::rows::Choice {
        label,
        count: None,
        href,
        on,
    };
    let mut all = vec![choice("Every environment", page, v.asked.is_none())];
    for (e, href) in v.environments.iter().zip(&hrefs) {
        all.push(choice(
            e.as_str(),
            href.as_str(),
            v.asked == Some(e.as_str()),
        ));
    }
    crate::rows::choice_menu("rl-env", "Environment", &all)
}

/// The dialog that compares two releases: a GET form, so that the address of
/// a comparison can be shared.
fn compare_two(page: &str, v: &ReleasesView<'_>) -> Markup {
    let all = v.comparable();
    let (this, before) = match v.top {
        TopRelease::Compared(r) => {
            let before = r.baseline.as_ref().and_then(|b| b.release.as_deref());
            (Some(r.release.as_str()), before)
        }
        _ => (None, None),
    };
    // The two compared now, else the two newest.
    let list = |name: &str, label: &str, chosen: Option<&str>, at: usize| {
        html! {
            label.field { (label)
                select name=(name) {
                    @for (i, r) in all.iter().enumerate() {
                        option value=(r) selected[chosen.map_or(i == at, |c| c == *r)] { (r) }
                    }
                }
            }
        }
    };
    html! {
        @if all.len() > 1 {
            button.btn type="button" popovertarget="compare-two" { "Compare two" }
            dialog.action-dialog id="compare-two" popover aria-labelledby="compare-two-h" {
                h2 #compare-two-h { (icon("release")) "Compare two releases" }
                div.dialog-x {
                    button.btn.ghost type="button" popovertarget="compare-two" popovertargetaction="hide" aria-label="Close" { (icon("close")) }
                }
                form method="get" action=(page) {
                    input type="hidden" name="env" value=(v.environment);
                    (list("release", "Release", this, 0))
                    (list("with", "Against", before, 1))
                    div.form-foot {
                        button.btn.primary type="submit" { "Compare" }
                        button.btn.ghost type="button" popovertarget="compare-two" popovertargetaction="hide" { "Cancel" }
                    }
                }
            }
        }
    }
}

/// How the states, the numbers and the notes of a release are made.
fn how(v: &ReleasesView<'_>, hook: &str) -> Markup {
    html! {
        section {
            h3 { "How releases are compared" }
            div.stack {
                p.muted.small { "A release's share is its part of the environment's distinct visitors per day, logged in or not, without the team (unless nobody else came, as in staging). Users are the people its numbers count. "
                    strong { "Live" } ": at least 95 % on the latest day. "
                    strong { "Rolling out" } ": below that, not overtaken. "
                    strong { "Replaced" } ": a newer release took the majority. "
                    strong { "Rolled back" } ": it had the majority, then an older release took it back. "
                    strong { "Failed" } " and " strong { "Deploying" } ": a deploy the hook reported, with no traffic. "
                    "With deploy records, the release of the latest succeeded deploy is " strong { "live" } " and every release before it " strong { "replaced" } ", with traffic or not: an old release still seen is open tabs, shown in its share. "
                    "Time in staging runs from the build's first event in staging to its first in production. " }
                p.muted.small { strong { "Numbers" } ": each measure gives its value before and now, the range the difference lies in 95 times in 100, however often you look, and both samples: a wide range says how little a few sessions tell. A change is clear when its range leaves out zero. "
                    strong { "Finding" } ": OpenLens writes no verdict. You or your agent read the numbers and record a conclusion, shown with its author and date; until then a release is not analysed yet. Users are compared with the release before it in the same environment." }
                p.muted.small { strong { "Release notes" } ": " (crate::release_notes::HOW) }
                @if !v.list.releases.is_empty() { p.small { a href=(hook) { "What makes a release" } } }
                @if let Some(why) = &v.list.notes.unavailable { p.small { "Release notes are not available: " (why) } }
            }
        }
    }
}

/// The Releases page.
#[must_use]
pub fn releases(p: &ProjectInfo<'_>, v: &ReleasesView<'_>) -> Markup {
    let r = v.list;
    let page = format!("/p/{}/releases", url_enc(p.id));
    let hook = format!("/p/{}/settings/install#deploy-hook", url_enc(p.id));
    layout(
        "Releases",
        Some(p),
        html! {
            (crate::page_head::page_head(&crate::page_head::PageHead {
                title: "Releases",
                about: Some(html! { "A release is the version your app sends. OpenLens compares each one with the one before." }),
                line: html! { (now(v)) },
                actions: html! { (environments(&page, v)) (compare_two(&page, v)) },
            }))
            @if r.releases.is_empty() {
                (empty_state("release", "No release seen yet: pass one to the SDK or let the browser SDK name builds. With the deploy hook, your deploys show up here too.", Some(("Set up the deploy hook", &hook))))
            } @else {
                (crate::release_top::card(p.id, v))
                (crate::releases_list::card(p.id, v))
            }
            (crate::page_parts::more_fold(
                "how often you deliver, how releases are compared",
                v.delivery.is_none(),
                html! {
                    @match v.delivery {
                        Some(d) => (crate::delivery::delivery_card(d)),
                        None => section { h3 { "Delivery" } p.muted { "Could not be read now. Reload to try again." } },
                    }
                    (how(v, &hook))
                },
            ))
        },
    )
}

#[cfg(test)]
#[path = "releases_tests.rs"]
mod tests;
