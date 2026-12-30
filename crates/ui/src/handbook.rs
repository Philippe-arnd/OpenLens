//! The product handbook's page (#1081, D-174): every feature of the map by
//! area, with what it is for, its health, who owns it, the outcomes it
//! serves, its stage and expected use, the users' words, its targets, the
//! releases that touched its code and the tickets that name it. Every word
//! comes from the engine's `features.handbook`, which writes the Markdown
//! from the same facts; this file lays them out.

use crate::*;
use openlens_engine::handbook::{
    Entry, Handbook, goals_words, health_words, numbers, targets_words, use_words, waiting_words,
    without_owner_words,
};

/// `s` with its `code` spans (between backticks) as code.
fn with_code(s: &str) -> Markup {
    html! {
        @for (i, part) in s.split('`').enumerate() {
            @if i % 2 == 1 { code { (part) } } @else { (part) }
        }
    }
}

/// The handbook page; `error` says why it could not be written (no map
/// yet, or the map could not be read).
pub fn handbook_page(p: &ProjectInfo<'_>, h: Option<&Handbook>, error: Option<&str>) -> Markup {
    let markdown = format!("/p/{}/handbook.md", p.id);
    let map = format!("/p/{}/features", p.id);
    layout(
        "Handbook",
        Some(p),
        html! {
            (crate::page_parts::page_header(
                "Handbook",
                html! {
                    "The whole product in one read, written from the feature map: per feature, what it is for, its health, who owns it, what it serves, its targets, the releases that touched its code and the tickets that name it. Agents read the same with the "
                    code { "handbook" } " tool."
                },
                html! { @if h.is_some() { a.btn href=(markdown) { (icon("download")) "Markdown" } } },
            ))
            @match h {
                None => {
                    (empty_state(
                        "layers",
                        error.unwrap_or("The handbook could not be written right now."),
                        Some(("Open the feature map", map.as_str())),
                    ))
                }
                Some(h) => {
                    p.muted.small {
                        (h.features) " feature" @if h.features != 1 { "s" }
                        " · map version " (h.map_version) " · " (h.environment)
                    }
                    @if let Some(w) = without_owner_words(&h.without_owner) { p.muted.small { (w) } }
                    @for n in &h.notes { p.muted.small { (with_code(n)) } }
                    @for a in &h.areas {
                        @let name = a.name.as_deref().unwrap_or("No area");
                        section.card.wide aria-label=(name) {
                            h2 { (icon("layers")) (name) " " span.count { (a.features.len()) } }
                            @for e in &a.features { (entry(p, h, e)) }
                        }
                    }
                }
            }
        },
    )
}

/// One feature: its name linking to its page with its missed targets, what it is
/// for, then its facts.
fn entry(p: &ProjectInfo<'_>, h: &Handbook, e: &Entry) -> Markup {
    let page = format!("/p/{}/features/{}", p.id, url_enc(&e.key));
    let targets = targets_words(e);
    html! {
        h3 id={ "f-" (e.key) } {
            a href=(page) { (e.name) }
            @if let Some(x) = &e.health { (crate::feature_health::target_tag(&x.targets)) }
        }
        @if let Some(purpose) = &e.purpose { p { (purpose) } }
        dl.facts {
            dt { "Health" } dd { (health_words(h, e)) }
            @if let Some(x) = &e.health { dt { "Numbers" } dd { (numbers(x).join(" · ")) } }
            dt { "Used by" } dd { (use_words(h, e)) }
            @if let Some(n) = &e.finding { dt { "Finding" } dd { (n.line()) } }
            @if let Some(w) = waiting_words(e) { dt { "To decide" } dd { (w) } }
            @if let Some(g) = goals_words(e) { dt { "Goals" } dd { (g) } }
            @if let Some(o) = &e.owner {
                dt { "Owner" }
                dd {
                    (o.written)
                    @match (&o.member, o.not_routed) {
                        (Some(m), _) => { " (" (m) ")" }
                        (None, Some(why)) => { span.muted { " (not routed: " (why) ")" } }
                        (None, None) => {}
                    }
                    @if let Some(n) = e.owner_news { span.muted { ", " (n) } }
                }
            }
            @if !e.outcomes.is_empty() {
                dt { "Serves" }
                dd { @for (i, o) in e.outcomes.iter().enumerate() { @if i > 0 { "; " } (o.name) } }
            }
            dt { "Stage" }
            dd { (e.stage) @if let Some(c) = &e.cadence { " · expected use " (c) } }
            @if !e.says.is_empty() {
                dt { "Users call it" }
                dd { @for (i, w) in e.says.iter().enumerate() { @if i > 0 { ", " } "“" (w) "”" } }
            }
            @if !e.routes.is_empty() {
                dt { "Pages" }
                dd { @for (i, r) in e.routes.iter().enumerate() { @if i > 0 { ", " } code { (r) } } }
            }
            @if let Some(ok) = &e.success { dt { "Success" } dd { code { (ok) } } }
            @if !targets.is_empty() { dt { "Targets" } dd { (targets.join(" · ")) } }
            @if !e.releases.is_empty() {
                dt { "Releases that touched its code" }
                dd {
                    @for (i, (r, n)) in e.releases.iter().enumerate() {
                        @if i > 0 { ", " }
                        code { (r) }
                        " (" (n) " file" @if *n != 1 { "s" } ")"
                    }
                }
            }
            @if !e.tickets.is_empty() {
                dt { "Tickets" }
                dd {
                    @for (i, t) in e.tickets.iter().enumerate() {
                        @if i > 0 { " · " }
                        // Recorded links are GitHub https addresses
                        // (`tickets.record`); anything else stays text.
                        @match t.url.as_deref().filter(|u| u.starts_with("https://")) {
                            Some(u) => { a href=(u) rel="noopener noreferrer" { "“" (t.title) "”" } }
                            None => { "“" (t.title) "”" }
                        }
                        " (" (t.state) @if let Some(l) = &t.learned { ", " (l) } ")"
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openlens_engine::handbook::{Sources, build};

    #[test]
    fn every_feature_is_on_the_page_with_its_facts_and_the_markdown_link() {
        let p = ProjectInfo {
            id: "p1",
            name: "P",
            key: "k",
        };
        let map = openlens_featuremap::parse(
            "features:
  - key: checkout
    name: Checkout
    area: Buying
    owner: product
    purpose: Pay for the cart
    success: paid
    entry: { routes: ['/pay'] }
    cadence: weekly
    says: [pay]
    targets: { completion: 0.8 }
  - key: settings
    name: Settings
",
        )
        .map
        .expect("a valid map");
        let history = openlens_engine::inforce::History::default();
        let waiting = std::collections::BTreeMap::from([("checkout".to_owned(), 2)]);
        let h = build(&Sources {
            project: "p1",
            environment: "production",
            map: &map,
            version: 2,
            health: None,
            goals: None,
            waiting: Some(&waiting),
            tickets: &[],
            findings: &Ok(std::collections::BTreeMap::new()),
            history: &history,
            users: &[],
            digest_to: &[],
        });
        let html = handbook_page(&p, Some(&h), None).into_string();
        for part in [
            "href=\"/p/p1/handbook.md\"",
            "href=\"/p/p1/features/checkout\"",
            "href=\"/p/p1/features/settings\"",
            "Buying",
            "No area",
            "Pay for the cart",
            "Being read.",
            "not routed: no team member has this email or display name",
            "weekly",
            "“pay”",
            "completion 80% (not read yet)",
            "<code>owner</code>",
            "<code>/pay</code>",
            "2 recommendations wait for a decision",
            "The goals could not be read now.",
            "Without an owner: Settings.",
            "<dt>Used by</dt>",
        ] {
            assert!(html.contains(part), "{part} missing:\n{html}");
        }

        // The Markdown is written from the same facts.
        for part in [
            "/pay",
            "2 recommendations wait for a decision",
            "The goals could not be read now.",
            "Without an owner: Settings.",
            "Used by",
        ] {
            assert!(h.markdown.contains(part), "{part} missing:\n{}", h.markdown);
        }

        // No map: why, and the way to the feature map.
        let html = handbook_page(&p, None, Some("No feature map yet.")).into_string();
        assert!(html.contains("No feature map yet."), "{html}");
        assert!(html.contains("href=\"/p/p1/features\""), "{html}");
        assert!(!html.contains("handbook.md"), "{html}");
    }
}
