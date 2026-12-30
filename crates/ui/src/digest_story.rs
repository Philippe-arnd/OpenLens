//! The weekly digest as a short story (#1064): the week in a few
//! sentences, what was concluded (#1148), then the targets missed, the
//! frictions, the Web Vitals, the accounts and the feedback. The words come
//! from the engine (`digest_week`) and the findings' authors; app-sent text
//! is escaped by maud.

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

/// The findings of the week and when the app was last analysed (#1148,
/// D-212): always there, since no finding says nothing about the app.
pub(crate) fn findings(d: &Digest) -> Markup {
    use crate::analysed::{Beside, cards, last, none};
    let unread = d.findings_unavailable.is_some();
    let open = d.findings.len() + d.older_findings;
    html! {
        section.focus aria-labelledby="digest-find-h" {
            h2.eyebrow #digest-find-h { "Findings of the week" @if !d.findings.is_empty() { " " span.count { (d.findings.len()) } } }
            p.muted.small {
                (last(d.last_analysis.as_ref(), unread)) "."
                (openlens_engine::older_findings(d.older_findings))
                @if open == 0 && !unread { " " (none(d.last_analysis.is_some())) }
            }
            (cards(&d.findings, |_| Beside::default()))
        }
    }
}

/// The targets missed, the frictions, the Web Vitals, the accounts and the
/// feedback; each only when it has something to say.
/// A share link gets no link to the project's pages, and names no page of
/// the app (D-281).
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
                        td { (b.label) @if let Some(p) = b.page.as_ref().filter(|_| links) { " " code { (p) } } }
                        td.num { strong { (openlens_engine::feature_health::targets::show_beside(b.measure, b.value, b.target)) } }
                        td.num.muted { (openlens_engine::feature_health::targets::show_target(b.measure, b.target)) }
                        td.num.muted { (b.sample) " " (b.unit) }
                    }
                } },
                html! {},
            ))
        }
        @if !d.frictions.is_empty() {
            (crate::features::table_card(
                "Frictions in the recorded sessions",
                html! {
                    h2 { (icon("alert")) "Frictions in the recorded sessions" }
                    @if links { a href={ "/p/" (pid) "/replays" } { "Watch the recordings" } }
                },
                html! { th scope="col" { "Friction" } @if links { th scope="col" { "Page" } } (th_num("Sessions")) (th_num("Week before")) },
                html! { @for f in &d.frictions {
                    tr {
                        th scope="row" {
                            (f.what)
                            @if let Some(e) = &f.element { br; span.small.muted { "on “" (e) "”" } }
                        }
                        @if links { td { @if let Some(p) = &f.page { code { (p) } } @else { span.muted { "—" } } } }
                        td.num { strong { (f.sessions) } " " span.muted.small { (pct(f.share)) } }
                        td.num.muted { (f.before) }
                    }
                } },
                html! {},
            ))
        }
        @if !d.vitals.is_empty() {
            (crate::features::table_card(
                "Web Vitals",
                html! { h2 { (icon("bolt")) "Web Vitals (p75)" } },
                html! { th scope="col" { "Vital" } (th_num("Last week")) (th_num("This week")) (th_num("Sample")) th scope="col" { "Rating" } },
                html! { @for v in &d.vitals {
                    tr {
                        th scope="row" { (v.name) }
                        td.num.muted { @match v.before { Some(b) => (openlens_engine::vitals::show(&v.name, b)), None => "—" } }
                        td.num { strong { (openlens_engine::vitals::show(&v.name, v.now)) } }
                        td.num.muted { (v.samples) }
                        td { (status(&v.rating)) }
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
                @if links { p.small { a href={ "/p/" (pid) "/accounts" } { "See every account" } } }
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
                page: Some("/checkout/pay".into()),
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
        assert!(page.contains("/p/p1/accounts"), "{page}");
        assert!(
            page.contains("Checkout &lt;1&gt;") && page.contains("60%") && page.contains("80%")
        );
        assert!(!render(parts("p1", &Digest::default())).contains("Below target"));
        assert!(page.contains("/checkout/pay") && page.contains(">Page<"));
        let shared = render(render_shared(|| parts("p1", &d)));
        assert!(!shared.contains("/p/p1/"), "{shared}");
        // Nor a page of the app, nor an empty column for it (D-281).
        assert!(shared.contains("Dead clicks"), "{shared}");
        assert!(
            !shared.contains("/checkout") && !shared.contains(">Page<"),
            "{shared}"
        );
    }

    #[test]
    fn the_week_says_when_it_was_analysed_and_counts_the_older_findings() {
        let quiet = render(findings(&Digest::default()));
        assert!(quiet.contains("Not analysed yet"), "{quiet}");
        let d = Digest {
            findings: vec![crate::analysed::finding(
                openlens_engine::findings::Kind::Feature,
                "export",
                "painful",
            )],
            older_findings: 2,
            ..Digest::default()
        };
        let html = render(findings(&d));
        assert!(html.contains("Feature export: painful"), "{html}");
        assert!(html.contains("2 older findings are still open"), "{html}");
        let unread = render(findings(&Digest {
            findings_unavailable: Some("disk".into()),
            ..Digest::default()
        }));
        assert!(
            unread.contains("could not be read") && !unread.contains("Not analysed"),
            "{unread}"
        );
    }
}
