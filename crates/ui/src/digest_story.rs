//! The weekly digest as a short story (#1064): the week in a few
//! sentences, then the targets missed, where people struggled, the Web
//! Vitals that got worse, the accounts and the feedback. The
//! words come from the engine (`digest_week`); app-sent text is escaped
//! by maud.

use crate::*;
use openlens_engine::Digest;

/// The decisions waiting (#1091), before anything else; nothing when none
/// waits, or on a share link.
pub(crate) fn decisions(pid: &str, d: &Digest) -> Markup {
    html! {
        @if let Some(w) = d.decisions.as_ref().filter(|_| !shared()) {
            section.card.pad aria-labelledby="digest-decide-h" {
                h2 #digest-decide-h { (icon("task")) "Decisions waiting (" (w.waiting) ")" }
                ul { @for t in &w.titles { li { (t) } } }
                p { a.btn.primary href={ "/p/" (pid) "/actions" } { "Decide" } }
            }
        }
    }
}

/// The week in a few sentences, as one short paragraph.
pub(crate) fn story(d: &Digest) -> Markup {
    let s = openlens_engine::digest_week::story(d).join(" ");
    html! {
        section.card.pad aria-labelledby="digest-story-h" {
            h2 #digest-story-h { (icon("idea")) "The week in short" }
            p { (s) }
        }
    }
}

/// Where people struggled, the Web Vitals that got worse, the accounts
/// and the feedback; each only when it has something to say.
/// A share link gets no link to the project's pages.
pub(crate) fn parts(pid: &str, d: &Digest) -> Markup {
    let links = !shared();
    html! {
        @if !d.below_target.is_empty() {
            (crate::features::table_card(
                "Below target",
                html! {
                    h2 { (icon("alert")) "Below target" }
                    @if links { a href={ "/p/" (pid) "/rules?drafts=1#drafts" } { "Be warned the day it happens" } }
                },
                html! { th scope="col" { "Feature" } th scope="col" { "Measure" } (th_num("This week")) (th_num("Target")) (th_num("Sample")) },
                html! { @for b in &d.below_target {
                    tr {
                        th scope="row" { @if links { a href={ "/p/" (pid) "/features/" (url_enc(&b.feature)) } { (b.name) } } @else { (b.name) } }
                        td { (b.label) @if let Some(p) = &b.page { " " code { (p) } } }
                        td.num { strong { (openlens_engine::feature_health::targets::show(b.measure, b.value)) } }
                        td.num.muted { (openlens_engine::feature_health::targets::show(b.measure, b.target)) }
                        td.num.muted { (b.sample) " " (b.unit) }
                    }
                } },
                html! {},
            ))
        }
        @if !d.frictions.is_empty() {
            (crate::features::table_card(
                "Where people struggled",
                html! {
                    h2 { (icon("alert")) "Where people struggled" }
                    @if links { a href={ "/p/" (pid) "/replays" } { "Watch the recordings" } }
                },
                html! { th scope="col" { "Friction" } th scope="col" { "Page" } (th_num("Sessions")) (th_num("Week before")) },
                html! { @for f in &d.frictions {
                    tr {
                        th scope="row" {
                            (f.what)
                            @if let Some(e) = &f.element { br; span.small.muted { "on “" (e) "”" } }
                        }
                        td { @if let Some(p) = &f.page { code { (p) } } @else { span.muted { "—" } } }
                        td.num { strong { (f.sessions) } " " span.muted.small { (pct(f.share)) } }
                        td.num.muted { (f.before) }
                    }
                } },
                html! {},
            ))
        }
        @if !d.vitals.is_empty() {
            (crate::features::table_card(
                "Web Vitals that got worse",
                html! { h2 { (icon("bolt")) "Web Vitals that got worse" } },
                html! { th scope="col" { "Vital" } (th_num("Last week")) (th_num("This week")) th scope="col" { "Now" } },
                html! { @for v in &d.vitals {
                    @let tone = if v.rating == "poor" { "bad" } else { "warn" };
                    tr {
                        th scope="row" { (v.name) }
                        td.num.muted { (openlens_engine::vitals::show(&v.name, v.before)) }
                        td.num { strong { (openlens_engine::vitals::show(&v.name, v.now)) } }
                        td { span class={ "tag tone-" (tone) } { (v.rating.replace('-', " ")) } }
                    }
                } },
                html! {},
            ))
        }
        @if let Some(a) = &d.accounts {
            section.card.pad aria-labelledby="digest-acc-h" {
                h2 #digest-acc-h { (icon("users")) "Accounts" }
                p {
                    strong { (a.active) } " of " (a.listed) " had an active user in the last 30 days."
                    @if !a.falls.is_empty() { " The share of active users fell the most in:" }
                }
                @if !a.falls.is_empty() {
                    ul.plain-list { @for (n, points) in &a.falls { li { (n) " " span.muted { (points) " points" } } } }
                }
                @if links { p.small { a href={ "/p/" (pid) "/audience" } { "See every account" } } }
            }
        }
        @if let Some(f) = &d.feedback {
            section.card.pad aria-labelledby="digest-fb-h" {
                h2 #digest-fb-h { (icon("mail")) "Feedback" }
                p {
                    strong { (f.total) } " this week"
                    @if let Some(m) = f.mean { ", " (format!("{m:.1}")) " of 5 on average" }
                    ", " (f.low) " rated 1 or 2."
                    @if let Some((k, n)) = &f.top { " Most about " code { (k) } " (" (n) ")." }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openlens_engine::digest_week::{AccountsWeek, FrictionLine};
    use openlens_engine::rules::features::BelowTarget;

    fn week() -> Digest {
        Digest {
            frictions: vec![FrictionLine {
                what: "Dead clicks".into(),
                page: Some("/checkout".into()),
                element: Some("<b>Pay</b>".into()),
                sessions: 9,
                share: 0.2,
                before: 2,
            }],
            below_target: vec![BelowTarget {
                feature: "checkout".into(),
                name: "Checkout <1>".into(),
                measure: "completion",
                label: "Task completion",
                target: 0.8,
                value: 0.6,
                sample: 25,
                unit: "sessions",
                page: None,
            }],
            accounts: Some(AccountsWeek {
                listed: 3,
                active: 2,
                falls: vec![("Acme".into(), -40)],
            }),
            ..Digest::default()
        }
    }

    #[test]
    fn app_text_is_escaped_and_a_share_link_gets_no_project_link() {
        let d = week();
        let page = render(parts("p1", &d));
        assert!(!page.contains("<b>Pay"), "{page}");
        assert!(page.contains("/p/p1/audience"), "{page}");
        assert!(
            page.contains("Checkout &lt;1&gt;") && page.contains("60%") && page.contains("80%")
        );
        assert!(!render(parts("p1", &Digest::default())).contains("Below target"));
        let shared = render(render_shared(|| parts("p1", &d)));
        assert!(!shared.contains("/p/p1/"), "{shared}");
    }
}
