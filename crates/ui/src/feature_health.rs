//! A feature's health on its page (#1062): the five signals behind the
//! verdict, where people struggle on it, its pages with their speed and
//! the cause of a slow one, who uses it and what changed it. The verdict
//! and every word of it come from the engine's `features.health`; this
//! file lays them out.

use maud::{Markup, html};
use openlens_engine::FeatureContext;
use openlens_engine::feature_health::{
    FRICTION_DAYS, FeatureHealth, MAX_GROUPS, NOT_READ, PageHealth, Unread,
};

/// The class of a tone, none for muted (the figure keeps the ink).
fn tone(t: &str) -> &'static str {
    match t {
        "good" => "tone-good",
        "warn" => "tone-warn",
        "bad" => "tone-bad",
        _ => "",
    }
}

/// The verdict as a tag, beside the feature's name.
pub(crate) fn tag(h: &FeatureHealth) -> Markup {
    html! { span class={ "tag tone-" (h.tone) } { (h.label) } }
}

/// The five signals, then why: the reasons, what could not be checked
/// and the windows.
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
        @if !h.reasons.is_empty() || !h.unchecked.is_empty() {
            details.why {
                summary { "Why this verdict" }
                ul {
                    @for r in &h.reasons { li { (r) } }
                    @for u in &h.unchecked { li.muted { "Not checked. " (u) } }
                }
                p.muted.small { (h.note) }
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
                .map_or_else(|| "Slow".to_owned(), |c| c.sentence.clone()),
        ),
        "not measured" => ("—".to_owned(), "", "Not measured".to_owned()),
        NOT_READ => ("—".to_owned(), "", "Could not be read right now".to_owned()),
        _ => (v, "", format!("Too few measurements ({})", p.samples)),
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
    let users = h.measures.use_.users;
    html! {
        section.pair {
            div.card.mini {
                h2 { "Who uses it" }
                @if h.unread.contains(&Unread::Roles) {
                    p.empty-line { "Its use per role could not be read right now." }
                } @else if h.roles.is_empty() {
                    p.empty-line { "No role known among its users in the last 30 days." }
                } @else {
                    table.share-bars aria-label="Share of each role's active users who used it" { tbody {
                        @for r in &h.roles {
                            @let share = r.users as f64 / r.active.max(1) as f64;
                            tr {
                                th scope="row" { (r.role) }
                                td.bar { (crate::board::bar_with(share, &format!("{:.0}%", share * 100.0))) }
                            }
                        }
                    } }
                }
            }
            div.card.mini {
                h2 { "Changes" }
                @if ctx.touched_by.is_empty() && ctx.flags.is_empty() {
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
                            @if users > 0 { " on for " (format!("{:.0}%", x.users as f64 / users as f64 * 100.0)) " of its users" }
                        }
                    }
                }
            }
        }
    }
}
