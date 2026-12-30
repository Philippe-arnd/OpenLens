//! Next actions (#715, D-114, #1091): the few decisions that wait for a
//! person, each with its evidence, what the agent proposes and three plain
//! forms: approve, ask for more, dismiss. What was already decided is
//! below, collapsed. OpenLens files no ticket (D-166): the agent files the
//! issue and records its link.

use crate::*;
use openlens_engine::commands::actions::{Action, Decision, Inbox, State};

/// The tag tone of a state.
fn tone(s: State) -> &'static str {
    match s {
        State::New => "info",
        State::Proposed | State::NeedsEvidence => "warn",
        State::Approved | State::Shipped => "good",
        State::Learned => "accent",
        State::Dismissed => "muted",
    }
}

/// What the person reads, sent back with their decision (D-325).
fn seen(a: &Action) -> Markup {
    html! { input type="hidden" name="seen" value=(a.mark); }
}

/// A link's label: the page it opens.
fn label(link: &str) -> &str {
    let path = link.split(['?', '#']).next().unwrap_or(link);
    if path.contains("/features/") {
        return "Feature";
    }
    match path.rsplit('/').next().unwrap_or("") {
        "errors" => "Errors",
        "goals" => "Goals",
        "map" => "Feature map",
        "features" => "Features",
        "releases" => "Releases",
        "replays" => "Replays",
        "tickets" => "Tickets",
        _ => "Home",
    }
}

fn row(a: &Action, pid: &str, admin: bool) -> Markup {
    let base = format!("/p/{pid}/actions/{}", a.id);
    html! {
        tr {
            th scope="row" {
                (a.finding.title)
                @for e in &a.finding.evidence { br; span.muted.small { (e) } }
                @if !a.finding.app_outcomes.is_empty() {
                    br; span.small { "Serves " @for (i, o) in a.finding.app_outcomes.iter().enumerate() { @if i > 0 { ", " } strong { (o.name) } } }
                }
                @if let Some((day, note)) = &a.proposed {
                    br; span.small { "Proposed by an agent on " (day) @if !note.is_empty() { ": " (note) } }
                }
                @if let Some(q) = &a.asked {
                    br; span.small { "You asked on " (q.day) ": " (q.note) ". It comes back above once your agent answers." }
                }
                @if let Some(md) = &a.draft {
                    details { summary.small { "Drafted ticket" } pre.mono.small { (md) } }
                }
                br;
                span.small {
                    @for (i, l) in a.finding.links.iter().enumerate() {
                        @if i > 0 { " · " }
                        a href=(l) { (label(l)) }
                    }
                    @if let Some(u) = a.ticket.as_ref().and_then(|t| t.url.as_ref()) {
                        " · " a href=(u) rel="noopener noreferrer" { "Issue" }
                    }
                }
                @if a.state == State::Approved && a.ticket.is_none() {
                    br; span.muted.small { "Ask your agent to file it; it will appear here." }
                }
            }
            td { span.tag.tone-info { (a.finding.kind) } }
            td {
                span class={ "tag tone-" (tone(a.state)) } { (a.state.label()) }
                @if let Some(rel) = a.ticket.as_ref().and_then(|t| t.shipped_in.as_ref()) { br; span.muted.small { "in " a href=(crate::releases::link(pid, rel)) { code { (rel) } } } }
                @if let Some((w, _)) = a.ticket.as_ref().and_then(|t| t.outcome.as_ref()) { br; span.muted.small { (openlens_engine::findings::words(w)) } }
            }
            td { @match a.finding.priority { Some(p) => (p.word()), None => span.muted { "—" } } }
            @if admin {
                td.small {
                    @if a.state == State::NeedsEvidence {
                        form method="post" action={ (base) "/approve" } {
                            (seen(a))
                            (crate::product_memory::expect_fields())
                            button.btn.primary type="submit" { "Approve" }
                        }
                    }
                    form method="post" action={ (base) "/dismiss" } {
                        (seen(a))
                        label.sr-only for={ "why-" (a.id) } { "Why dismiss it" }
                        input id={ "why-" (a.id) } type="text" name="reason" required maxlength="500" placeholder="Why (hidden 30 days)";
                        button.btn type="submit" { "Dismiss" }
                    }
                }
            }
        }
    }
}

/// What the agent brings to the decision: its plan, the options with what
/// each costs, what it advises and expects, and what the change would
/// touch. Its words are data: maud escapes them.
fn case(d: &Decision) -> Markup {
    let a = &d.action;
    html! {
        @if let Some(q) = &a.case.answers { p.small { "You asked: " q { (q) } } }
        @match &a.proposed {
            Some((day, note)) => p { "Proposed by an agent on " (day) @if note.is_empty() { "." } @else { ": " (note) } },
            None => p.muted { "No recommendation yet: ask for more, and your agent makes the case." },
        }
        @if !a.case.options.is_empty() {
            p { strong { "Options" } }
            ul { @for o in &a.case.options {
                li { (o.what) @if !o.cost.is_empty() { span.muted { " Cost: " (o.cost) } } }
            } }
        }
        @if let Some(r) = &a.case.recommendation { p { strong { "Recommended: " } (r) } }
        @if !d.predictions.is_empty() {
            ul { @for x in &d.predictions { li.small { (x.line()) } } }
        }
        @if let Some(t) = &a.case.touches {
            p.small { (t.summary)
                @if !t.features.is_empty() {
                    " Features: " @for (i, (name, users)) in t.features.iter().enumerate() { @if i > 0 { ", " } (name) " (" (users) " people)" } "."
                }
            }
            @if !t.guardrails.is_empty() {
                details { summary.small { "What to watch once it ships" } ul.small { @for g in &t.guardrails { li { (g) } } } }
            }
        }
        @if let Some(md) = &a.draft {
            details { summary.small { "Drafted ticket" } pre.mono.small { (md) } }
        }
    }
}

/// The three ways to close a decision, as plain forms.
fn decide(a: &Action, pid: &str) -> Markup {
    let base = format!("/p/{pid}/actions/{}", a.id);
    html! {
        form method="post" action={ (base) "/approve" } {
            (seen(a))
            (crate::product_memory::expect_fields())
            button.btn.primary type="submit" { "Approve" }
        }
        form.inline method="post" action={ (base) "/ask" } {
            (seen(a))
            label { "What do you need to decide?"
                input type="text" name="note" required maxlength="500" placeholder="A cheaper test, more evidence…";
            }
            button.btn type="submit" { "Ask for more" }
        }
        form.inline method="post" action={ (base) "/dismiss" } {
            (seen(a))
            label { "Why not?"
                input type="text" name="reason" required maxlength="500" placeholder="Kept, and hidden for 30 days";
            }
            button.btn type="submit" { "Dismiss" }
        }
    }
}

fn decision(d: &Decision, pid: &str, admin: bool) -> Markup {
    let a = &d.action;
    html! {
        section.card.wide aria-labelledby={ "decide-" (a.id) } {
            h3 id={ "decide-" (a.id) } { (a.finding.title) }
            p { span.tag.tone-info { (a.finding.kind) } " " span class={ "tag tone-" (tone(a.state)) } { (a.state.label()) } }
            @if !a.current { p.muted.small { "No longer among the findings: this is how it was last seen." } }
            ul { @for e in &a.finding.evidence { li.small { (e) } } }
            @if !a.finding.app_outcomes.is_empty() {
                p.small { "Serves " @for (i, o) in a.finding.app_outcomes.iter().enumerate() { @if i > 0 { ", " } strong { (o.name) } } }
            }
            (case(d))
            p.small { @for (i, l) in a.finding.links.iter().enumerate() { @if i > 0 { " · " } a href=(l) { (label(l)) } } }
            @if admin { (decide(a, pid)) }
        }
    }
}

/// The page (#1091, D-236): the decisions waiting, a few at a time, then
/// what was already decided, collapsed, then where the standing orders are
/// ([`orders_line`]).
pub fn next_actions(p: &ProjectInfo<'_>, v: &Inbox, admin: bool, orders: &Markup) -> Markup {
    let cols: Vec<crate::tables::Col<'_>> = [
        crate::tables::Col::Shown("Action"),
        crate::tables::Col::Shown("From"),
        crate::tables::Col::Signal("State"),
        crate::tables::Col::Shown("Priority"),
    ]
    .into_iter()
    .chain(admin.then_some(crate::tables::Col::Shown("Decide")))
    .collect();
    let waiting = v.waiting.len() + v.more;
    layout(
        "Next actions",
        Some(p),
        html! {
            div.heading { div {
                h1 { "Next actions" }
                p.muted { "The decisions that wait for you, a few at a time, what an agent proposes first. Approving files nothing: your agent files the issue with its own tools and records its link, and OpenLens follows it to the release that ships it, and measures its effect when the agent asks." }
                p.muted.small { (crate::analysed::last(v.last_analysis.as_ref(), v.unavailable.iter().any(|u| u.starts_with("findings:")))) "." }
            } }
            @if !v.unavailable.is_empty() {
                p.muted.small { "Not read now, so missing from the list: " (v.unavailable.join("; ")) }
            }
            @if v.waiting.is_empty() {
                section.card.empty aria-labelledby="no-actions" {
                    (crate::tables::empty_art())
                    div {
                        h2 #no-actions { "Nothing to decide" }
                        p { "No finding waits for a decision right now"
                            @if v.dismissed > 0 { " (" (v.dismissed) " dismissed for now)" } ". That does not say that all is well: only that nobody asks you anything." }
                        div.actions {
                            a.btn.primary href={ "/p/" (p.id) } { "Open Home" }
                            a.btn href={ "/p/" (p.id) "/tickets" } { "Tickets" }
                        }
                    }
                }
            } @else {
                h2 #waiting { "Decisions waiting (" (waiting) ")" }
                @for d in &v.waiting { (decision(d, p.id, admin)) }
                @if v.more > 0 { p.muted { (v.more) " more: they show here as you decide." } }
                @if v.dismissed > 0 { p.muted.small { (v.dismissed) " dismissed for now." } }
            }
            @if !v.decided.is_empty() {
                details {
                    summary { "Already decided (" (v.decided.len() + v.decided_more) ")" }
                    (crate::tables::TableCard {
                        label: "Already decided",
                        head: html! {},
                        cols: &cols,
                        body: html! { @for a in &v.decided { (row(a, p.id, admin)) } },
                        foot: html! {
                            @if v.decided_more > 0 { p.muted.small { (v.decided_more) " more after the first " (v.decided.len()) "." } }
                        },
                    }
                    .render())
                }
            }
            (orders)
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The list of the features and their map are two pages, each with its
    /// own name; one feature is neither.
    #[test]
    fn a_link_has_the_name_of_the_page_it_opens() {
        for (link, name) in [
            ("/p/p1/features?env=staging", "Features"),
            ("/p/p1/map#finding-dead-export", "Feature map"),
            ("/p/p1/features/export", "Feature"),
        ] {
            assert_eq!(label(link), name, "{link}");
        }
    }

    fn waiting(id: &str, title: &str) -> Decision {
        let action = serde_json::json!({
            "id": id, "since": "2026-12-01",
            "finding": {"kind": "error", "subject": "x", "title": title, "evidence": ["9 users"],
                "links": ["/p/p1/errors"], "priority": "high"},
        });
        let t: openlens_engine::commands::actions::Tracked =
            serde_json::from_value(action).unwrap();
        Decision {
            action: Action {
                id: t.id,
                state: State::New,
                mark: "0a1b2c".into(),
                finding: t.finding,
                current: true,
                proposed: None,
                proposed_title: None,
                work: None,
                expected: None,
                removes: None,
                case: openlens_engine::commands::actions::Case {
                    recommendation: Some("<b>Ship</b> it".into()),
                    ..Default::default()
                },
                asked: None,
                draft: None,
                ticket: None,
                dismissed: None,
                last_decision: None,
                unkept: None,
            },
            predictions: Vec::new(),
        }
    }

    #[test]
    fn a_decision_closes_with_three_plain_forms_and_the_rest_is_counted() {
        let p = ProjectInfo {
            id: "p1",
            name: "App",
            key: "",
        };
        let v = Inbox {
            waiting: vec![waiting("a1", "Fix the cart")],
            more: 3,
            ..Inbox::default()
        };
        let page = render(next_actions(&p, &v, true, &html! {}));
        for way in ["approve", "ask", "dismiss"] {
            assert!(
                page.contains(&format!("action=\"/p/p1/actions/a1/{way}\"")),
                "{way}"
            );
        }
        let marks = page.matches(r#"name="seen" value="0a1b2c""#).count();
        assert_eq!(marks, 3, "each form says what was read: {page}");
        assert!(page.contains("Decisions waiting (4)") && page.contains("3 more"));
        assert!(!page.contains("<b>Ship"), "an agent's words are escaped");
        assert!(page.contains("Not analysed yet"), "{page}");
        let reader = render(next_actions(&p, &v, false, &html! {}));
        assert!(!reader.contains("/actions/a1/"), "a viewer decides nothing");
    }
}
