//! A feature's health on its page (#1062): its signals, each with
//! its sample, its quality targets (#1078), where people struggle on it, its
//! pages with their speed and the cause of a slow one, who uses it and
//! what changed it. No verdict (#1147): every word comes from the
//! engine's `features.health`; this file lays them out.

use maud::{Markup, html};
use openlens_engine::FeatureContext;
use openlens_engine::feature_health::{
    DAYS, FRICTION_DAYS, FeatureHealth, MAX_GROUPS, NOT_READ, PageHealth, TargetCheck, Unread,
    targets,
};

use crate::pct;

/// The class of a tone, none for muted (the figure keeps the ink).
fn tone(t: &str) -> &'static str {
    match t {
        "good" => "tone-good",
        "warn" => "tone-warn",
        "bad" => "tone-bad",
        _ => "",
    }
}

/// How it does against its targets, as a tag beside its name: how many it
/// misses, or that it meets them all. Nothing without a target, nor when
/// one could not be checked: the tiles and the list say it.
pub(crate) fn target_tag(checks: &[TargetCheck]) -> Markup {
    let of = |state: &str| checks.iter().filter(|c| c.state == state).count();
    let (missed, met) = (of(targets::MISSED), of(targets::MET));
    html! {
        @if missed > 0 {
            " " span.tag.tone-bad { (missed) @if missed == 1 { " target missed" } @else { " targets missed" } }
        } @else if met > 0 && met == checks.len() {
            " " span.tag.tone-good { @if met == 1 { "Target met" } @else { "Targets met" } }
        }
    }
}

/// [`target_tag`] of a feature's health.
pub(crate) fn tag(h: &FeatureHealth) -> Markup {
    target_tag(&h.targets)
}

/// The five signals, with how people feel on its pages when they asked
/// (#1120), then the same in sentences: the missed targets, what was
/// measured, what could not be checked and the windows.
pub(crate) fn signals(h: &FeatureHealth) -> Markup {
    html! {
        section.signals aria-label="Feature health signals" {
            @for s in &h.signals {
                div class={ "card signal " (tone(s.tone)) } {
                    span.lbl { (s.label) }
                    strong.num { (s.value) }
                    span.chg { (s.change) }
                    span.lbl.det { (s.detail) }
                }
            }
        }
        @if !h.missed.is_empty() || !h.facts.is_empty() || !h.unchecked.is_empty() {
            details.why {
                summary { "What was measured" }
                ul {
                    @for r in h.missed.iter().chain(&h.facts) { li { (r) } }
                    @for u in &h.unchecked { li.muted { "Not checked. " (u) } }
                }
                p.muted.small { (h.note) }
            }
        }
    }
}

/// One target's row: its value in its state's tone, the state with the
/// target, and the sample behind it.
fn target_row(c: &TargetCheck) -> (String, &'static str, String, String) {
    let value = c.value.map_or_else(
        || "—".to_owned(),
        |v| targets::show_beside(c.measure, v, c.target),
    );
    let target = targets::show_target(c.measure, c.target);
    let (tone, state) = match c.state {
        targets::MET => ("tone-good", format!("met, its target is {target}")),
        targets::MISSED => ("tone-bad", format!("missed, its target is {target}")),
        _ => (
            "",
            c.why.as_ref().map_or_else(
                || format!("not checked, its target is {target}"),
                |w| format!("not checked ({target}): {w}"),
            ),
        ),
    };
    let on = match (c.measure, c.page.as_deref()) {
        (_, Some(p)) => format!("{p}, {} measurements", c.sample),
        ("rating", _) => format!("{} ratings", c.sample),
        _ => format!("{} sessions", c.sample),
    };
    (value, tone, format!("{}: {state}", c.label), on)
}

/// Its quality targets (#1078, D-173), each met, missed or not checked;
/// then the targets its last days support, stricter than its own today,
/// for the agent to write into the map once a person accepts them. The
/// map is edited in `openlens.features.yaml` or by the agent, not here.
pub(crate) fn targets(h: &FeatureHealth) -> Markup {
    let drafts = h.target_drafts.entries();
    if h.targets.is_empty() && drafts.is_empty() {
        return html! {};
    }
    html! {
        section aria-labelledby="its-targets-h" {
            div.sec-head { h2 #its-targets-h { "Its targets" } span.lbl { "From the feature map, last " (DAYS) " days" } }
            @if h.targets.is_empty() {
                p.empty-line { "No target in the feature map: nothing says how it should do." }
            } @else {
                ul.card.struggle.its-pages role="list" {
                    @for c in &h.targets {
                        @let (v, t, state, on) = target_row(c);
                        li {
                            code { (c.measure) }
                            span class={ "sp " (t) } { (v) }
                            span.lbl.why { (state) }
                            span.lbl { (on) }
                        }
                    }
                }
            }
            @if !drafts.is_empty() {
                p.small {
                    "Its last " (DAYS) " days support these targets: "
                    @for (i, (k, v)) in drafts.iter().enumerate() {
                        @if i > 0 { " · " }
                        code { (k) ": " (v) }
                    }
                    ". Your agent writes the ones you accept into the feature map."
                }
            }
        }
    }
}

/// Where people struggle on it.
pub(crate) fn struggle(pid: &str, h: &FeatureHealth) -> Markup {
    let found = h.frictions_note.as_ref().map(|_| {
        (
            h.frictions.as_slice(),
            h.measures.struggle.map_or(0, |s| s.0),
        )
    });
    crate::struggle::section(
        pid,
        FRICTION_DAYS,
        found,
        MAX_GROUPS,
        &format!("No recorded session used it in the last {FRICTION_DAYS} days."),
    )
}

/// A page's speed: its p75 in its rating's tone, and why.
fn speed(p: &PageHealth) -> (String, &'static str, String) {
    let v = p.p75.map_or_else(
        || "—".to_owned(),
        |v| openlens_engine::vitals::show("LCP", v),
    );
    match p.rating {
        "good" => (v, "tone-good", "Fine".to_owned()),
        "needs-improvement" | "poor" => (
            v,
            if p.rating == "poor" {
                "tone-bad"
            } else {
                "tone-warn"
            },
            p.cause
                .as_ref()
                .map_or_else(|| "Slow".to_owned(), slow_in_numbers),
        ),
        "not measured" => ("—".to_owned(), "", "Not measured".to_owned()),
        NOT_READ => ("—".to_owned(), "", "Could not be read right now".to_owned()),
        _ => (v, "", String::new()),
    }
}

/// Why a page is slow, with the share of that part and its sample.
fn slow_in_numbers(c: &openlens_engine::feature_health::SlowCause) -> String {
    match c.share {
        Some(share) if c.samples > 0 => format!(
            "{} ({} of the load in {} slow {})",
            c.sentence,
            pct(share),
            c.samples,
            if c.samples == 1 {
                "measurement"
            } else {
                "measurements"
            }
        ),
        _ => c.sentence.clone(),
    }
}

/// What happened on a page: its friction and error groups.
fn found(p: &PageHealth) -> String {
    let plural = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    match (p.frictions, p.errors) {
        (0, 0) => "—".to_owned(),
        (f, 0) => plural(f, "friction"),
        (0, e) => plural(e, "error"),
        (f, e) => format!("{}, {}", plural(f, "friction"), plural(e, "error")),
    }
}

/// Its pages: path, speed, why, frictions.
pub(crate) fn pages(h: &FeatureHealth) -> Markup {
    html! {
        section aria-labelledby="its-pages-h" {
            div.sec-head { h2 #its-pages-h { "Its pages" } span.lbl { "Speed: main content shown, p75, last 30 days" } }
            @if h.pages.is_empty() && h.unread.contains(&Unread::Pages) {
                p.empty-line { "Its pages could not be read right now. Reload the page in a moment." }
            } @else if h.pages.is_empty() {
                p.empty-line { "No page seen in the last 30 days." }
            } @else {
                ul.card.struggle.its-pages role="list" {
                    @for p in &h.pages {
                        @let (v, t, why) = speed(p);
                        li {
                            code { (p.path) }
                            span class={ "sp " (t) } { (v) }
                            span.lbl.why { (why) }
                            span.lbl { (found(p)) }
                        }
                    }
                }
            }
        }
    }
}

/// Who uses it (per role, of the role's active users) and what changed
/// it (the releases that touched its code, the flags on while it was
/// used).
pub(crate) fn people_and_changes(pid: &str, h: &FeatureHealth, ctx: &FeatureContext) -> Markup {
    html! {
        section.pair {
            div.card.mini {
                h2 { "Who uses it" }
                @if h.unread.contains(&Unread::Roles) {
                    p.empty-line { "Its use per role could not be read right now." }
                } @else if h.roles.is_empty() {
                    p.empty-line { "No role known among its users in the last 30 days." }
                } @else {
                    table.share-bars aria-label="Share of each role's active people who used it" { tbody {
                        @for r in &h.roles {
                            @let share = r.share.unwrap_or(0.0);
                            tr {
                                th scope="row" { (r.role) }
                                td.bar { (crate::board::bar_with(share, &pct(share))) }
                            }
                        }
                    } }
                }
            }
            div.card.mini {
                h2 { "Changes" }
                @if let Some(x) = crate::feature_page::unread(ctx, "flags") { (x) }
                @else if ctx.touched_by.is_empty() && ctx.flags.is_empty() {
                    p.empty-line { "No release known to have touched its code, and no flag on while it was used, in the last 30 days." }
                } @else {
                    p.lbl {
                        @if !ctx.touched_by.is_empty() {
                            "Touched by "
                            @for (i, (r, _)) in ctx.touched_by.iter().take(3).enumerate() {
                                @if i > 0 { ", " }
                                code { (r) }
                            }
                        }
                        @for (i, x) in ctx.flags.iter().take(2).enumerate() {
                            @if i > 0 || !ctx.touched_by.is_empty() { " · " }
                            "flag "
                            a href={ "/p/" (pid) "/flags-edit?key=" (crate::url_enc(&x.flag)) } { code { (x.flag) } }
                            @if let Some(share) = x.share { " on for " (pct(share)) " of its users" }
                        }
                    }
                }
            }
        }
    }
}
