//! The Releases page (#1368): the live release against the one before
//! ([`crate::release_top`]), then every release, one line each
//! ([`crate::releases_list`]), the delivery metrics, folded, and the deploy
//! hook's URL (#504, D-053), made or rotated here.

use std::collections::BTreeMap;

use super::*;
use crate::release_top::TopRelease;
use openlens_engine::delivery::Delivery;
use openlens_engine::releases::{Releases, State};

/// The deploy hook part of the Releases page.
pub struct HookView<'a> {
    /// The viewer may make or rotate the URL.
    pub admin: bool,
    /// A URL just made: shown once.
    pub new_url: Option<&'a str>,
    /// `?confirm=rotate`: the dialog rotating the URL (#681).
    pub confirm: Option<Confirm>,
}

/// What the plain form looks like.
const PLAIN: &str =
    r#"{"status": "succeeded", "release": "v1.4", "commit": "…", "environment": "production"}"#;

/// The deploy hook: its URL once made, or how to make or rotate it.
fn hook_card(p: &ProjectInfo<'_>, r: &Releases, h: &HookView<'_>) -> Markup {
    let made = r.deploy_hook.is_some() || h.new_url.is_some();
    let page = format!("/p/{}/releases", p.id);
    let post = format!("{page}/hook");
    html! {
        section.card.wide id="deploy-hook" {
            h2 { "Deploy hook" }
            // The how-to is for making it; once it runs, one line is enough.
            @if !made || h.new_url.is_some() {
                p.muted.small { "One URL to paste in the platform's deploy notifications: Coolify, Vercel, Netlify, Render, GitHub Deployments, Argo CD, Flux, or any step that posts "
                    code { (PLAIN) }
                    ". Deploys then show here with their time, before the first user arrives, and failed ones too. Add "
                    code { "?env=staging" } " when the platform does not say the environment. See "
                    a href="/agents.md" { "the wiring guide" } "." }
            }
            @if let Some(url) = h.new_url {
                p { strong { "Copy it now: it is not shown again." } }
                pre.snippet { code { (url) } }
            } @else if let Some(since) = &r.deploy_hook {
                p.small { "Set up on " (since) ". The URL is kept secret: rotate it to see a new one." }
            } @else {
                p.small.muted { "No deploy hook yet." }
            }
            @if h.admin {
                @if made {
                    // Rotating is confirmed in the same dialog as every
                    // destructive action (#681).
                    a.btn.ghost href=(crate::detail::confirm_href(&page, Confirm::Rotate)) { "Rotate the URL…" }
                } @else {
                    form.inline method="post" action=(post) {
                        button.ghost type="submit" { "Make the URL" }
                    }
                }
            }
        }
        @if h.admin && made && h.confirm == Some(Confirm::Rotate) {
            (crate::detail::word_dialog("Rotate the deploy hook URL?",
                html! { "The old URL stops working at once: every platform that posts to it must get the new one." },
                &post, Confirm::Rotate, "Rotate the URL", &page))
        }
    }
}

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
    /// The environment asked for; none for every one.
    pub asked: Option<&'a str>,
    /// The environments to choose from.
    pub environments: &'a [String],
    /// The environment whose releases are compared.
    pub environment: &'a str,
    /// The comparison at the top.
    pub top: TopRelease<'a>,
    /// The notes of the timeline in the two periods compared, `(day, text)`.
    pub notes: &'a [(String, String)],
    /// The decisions that wait on each release of `environment`; none when
    /// they could not be read.
    pub waiting: Option<&'a BTreeMap<String, usize>>,
    /// The name of each feature of the map, by key.
    pub names: &'a BTreeMap<String, String>,
    /// `releases.delivery`, when it could be computed.
    pub delivery: Option<&'a Delivery>,
    /// The deploy hook part.
    pub hook: HookView<'a>,
}

impl ReleasesView<'_> {
    /// The releases of the environment compared that had traffic, newest
    /// first: those that can be compared.
    fn comparable(&self) -> Vec<&str> {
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

/// The choice of an environment: a plain form, sent as soon as one is
/// picked.
fn environments(page: &str, v: &ReleasesView<'_>) -> Markup {
    html! {
        @if v.environments.len() > 1 || v.asked.is_some() {
            form.rl-env method="get" action=(page) data-autosubmit {
                select name="env" aria-label="Environment" {
                    option value="" selected[v.asked.is_none()] { "Every environment" }
                    @for e in v.environments { option value=(e) selected[v.asked == Some(e.as_str())] { (e) } }
                }
                button.btn type="submit" { "Show" }
            }
        }
    }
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
fn how(v: &ReleasesView<'_>) -> Markup {
    html! {
        details.card.disclose {
            summary { h2 { "How releases are compared" } (icon("chev")) }
            div.body {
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
                (empty_state("release", "No release seen yet: pass one to the SDK or let the browser SDK name builds, and deploys from the hook below show up too.", None))
            } @else {
                (crate::release_top::card(p.id, v))
                (crate::releases_list::card(p.id, v))
            }
            (how(v))
            @if let Some(d) = v.delivery {
                (crate::delivery::delivery_card(d))
            }
            (hook_card(p, r, &v.hook))
        },
    )
}

#[cfg(test)]
#[path = "releases_tests.rs"]
mod tests;
