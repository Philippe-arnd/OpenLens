//! The product handbook's page (#1081, D-174; #1443): a card per area, a line
//! per feature with what it is for, who uses it, who finishes it and who owns
//! it; it opens in place on the rest of what OpenLens knows. Every word comes
//! from the engine's `features.handbook`, which writes the Markdown from the
//! same facts; this file lays them out.

use crate::draw::{Tone, thin_bar};
use crate::*;
use openlens_engine::handbook::{
    Entry, Handbook, Owner, TicketLine, goals_words, health_words, numbers, targets_words,
    use_words, waiting_words, without_owner_words,
};

/// The block that holds the Markdown.
const TEXT: &str = "handbook-text";

/// `s` with its `code` spans (between backticks) as code.
fn with_code(s: &str) -> Markup {
    html! {
        @for (i, part) in s.split('`').enumerate() {
            @if i % 2 == 1 { code { (part) } } @else { (part) }
        }
    }
}

/// The parts of a list, with `between` them.
fn joined(all: impl IntoIterator<Item = Markup>, between: &str) -> Markup {
    html! { @for (i, x) in all.into_iter().enumerate() { @if i > 0 { (between) } (x) } }
}

/// The handbook page; `error` says why it could not be written (no map
/// yet, or the map could not be read).
pub fn handbook_page(p: &ProjectInfo<'_>, h: Option<&Handbook>, error: Option<&str>) -> Markup {
    let map = format!("/p/{}/map", p.id);
    let head = PageHead {
        title: "Handbook",
        about: Some(html! {
            "The whole product in one read, written from the feature map. A line opens on what OpenLens knows of the feature. Agents read the same text with the "
            code { "handbook" } " tool."
            @if let Some(h) = h {
                " It is written from map version " (h.map_version) "."
                @for n in &h.asides { " " (with_code(n)) }
            }
        }),
        line: html! {
            @if let Some(h) = h {
                (h.features) " feature" @if h.features != 1 { "s" }
                ", " (h.environment) "."
                @if let Some(w) = without_owner_words(&h.without_owner) { " " (w) }
            }
        },
        actions: html! {
            @if h.is_some() {
                (copy_button::button_as(TEXT, "Copy for your agent"))
                (copy_button::print_button())
                (page_parts::more_menu("handbook-more", "More actions", html! {
                    a href={ "/p/" (p.id) "/handbook.md" } { (icon("download")) "Markdown" }
                }))
            }
        },
    };
    layout(
        "Handbook",
        Some(p),
        html! {
            (page_head(&head))
            @match h {
                None => {
                    (empty_state(
                        "layers",
                        error.unwrap_or("The handbook could not be written right now."),
                        Some(("Open the feature map", map.as_str())),
                    ))
                }
                Some(h) => {
                    @for n in h.notes.iter().filter(|n| !h.asides.contains(n)) { p.muted.small { (with_code(n)) } }
                    div.handbook {
                        @for a in &h.areas {
                            @let name = a.name.as_deref().unwrap_or("No area");
                            section.card.pad aria-label=(name) {
                                h2 { (name) }
                                div.hb-top aria-hidden="true" { span { "Feature" } span { "Used by" } span { "Finished" } span { "Owner" } span {} }
                                @for e in &a.features { (entry(p, h, e)) }
                            }
                        }
                    }
                    details.card.disclose.no-print {
                        summary {
                            h2 { "The text for your agent" }
                            span.muted.small { "The same facts, in Markdown" }
                            (icon("chev"))
                        }
                        div.body { pre.snippet id=(TEXT) aria-label="The handbook in Markdown" { code { (h.markdown) } } }
                    }
                    (copy_button::script())
                }
            }
        },
    )
}

/// The two numbers of a line: who uses the feature, and who finishes it.
fn two_numbers(h: &Handbook, e: &Entry) -> Markup {
    let Some(u) = &e.usage else {
        let why = match h.health_read_at {
            None => "Being read",
            Some(_) => "Could not be read",
        };
        return html! { span.hb-unread.muted.small { (why) } };
    };
    html! {
        span.hb-use {
            span.sr-only { "Used by " }
            @match u.share {
                Some(share) => { strong.num { (pct(share)) } (thin_bar(share, Tone::Use)) },
                None => span.muted { "—" },
            }
        }
        span.hb-done {
            @match (u.finished_users, u.finished) {
                (None, _) => span.muted.small { "No success event" },
                (_, Some(share)) => { span.sr-only { "Finished by " } (feature_line::ring(share)) },
                (_, None) => { span.sr-only { "Finished by " } span.muted { "—" } },
            }
        }
    }
}

/// One feature: a line that opens on its facts, closed at first.
fn entry(p: &ProjectInfo<'_>, h: &Handbook, e: &Entry) -> Markup {
    let page = format!("/p/{}/features/{}", p.id, url_enc(&e.key));
    let targets = targets_words(e);
    let owner = e.owner.as_ref().map(Owner::words);
    let fact = |name: &str, said: Option<Markup>| {
        html! { @if let Some(said) = said { div { dt { (name) } dd { (said) } } } }
    };
    let words = |s: String| html! { (s) };
    html! {
        details.hb-line id={ "f-" (e.key) } {
            summary {
                span.hb-name {
                    h3 { (e.name) }
                    @if let Some(x) = &e.health { (feature_health::target_tag(&x.targets)) }
                    @if let Some(purpose) = &e.purpose { span.muted.small { (purpose) } }
                }
                (two_numbers(h, e))
                span.hb-owner.small {
                    @match &e.owner {
                        Some(o) => span.muted { (o.member.as_deref().unwrap_or("Not routed")) },
                        None => strong { "No owner" },
                    }
                }
                (icon("chev"))
            }
            div.ll-more {
                dl.ll-facts {
                    (fact("Users call it", (!e.says.is_empty()).then(|| joined(e.says.iter().map(|w| html! { "“" (w) "”" }), ", "))))
                    (fact("Pages", (!e.routes.is_empty()).then(|| joined(e.routes.iter().map(|r| html! { code { (r) } }), ", "))))
                    (fact("Goals", goals_words(e).map(words)))
                    (fact("Changed by", (!e.releases.is_empty()).then(|| joined(e.releases.iter().map(|(r, n)| html! {
                        code { (r) } " (" (n) " file" @if *n != 1 { "s" } ")"
                    }), ", "))))
                    (fact("To decide", waiting_words(e).map(|w| html! {
                        @if e.waiting.is_some() { a href={ "/p/" (p.id) "/actions" } { (w) } } @else { (w) }
                    })))
                    (fact("Owner", Some(html! {
                        (owner.as_deref().unwrap_or("Nobody yet"))
                        @if let Some(n) = e.owner_news { span.muted { ", " (n) } }
                    })))
                    (fact("Used by", Some(words(use_words(h, e)))))
                    (fact("Health", Some(words(health_words(h, e)))))
                    (fact("Numbers", e.health.as_ref().map(|x| words(numbers(x).join(" · ")))))
                    (fact("Finding", e.finding.as_ref().map(|n| words(n.line()))))
                    (fact("Serves", (!e.outcomes.is_empty()).then(|| joined(e.outcomes.iter().map(|o| html! { (o.name) }), "; "))))
                    (fact("Stage", Some(html! { (e.stage) @if let Some(c) = &e.cadence { " · expected use " (c) } })))
                    (fact("Success", e.success.as_ref().map(|ok| html! { code { (ok) } })))
                    (fact("Targets", (!targets.is_empty()).then(|| words(targets.join(" · ")))))
                    (fact("Tickets", (!e.tickets.is_empty()).then(|| joined(e.tickets.iter().map(ticket), " · "))))
                }
                div.ll-actions { a.btn href=(page) { "Open " (e.name) } }
            }
        }
    }
}

/// A ticket that names the feature. Recorded links are GitHub https
/// addresses (`tickets.record`); anything else stays text.
fn ticket(t: &TicketLine) -> Markup {
    html! {
        @match t.url.as_deref().filter(|u| u.starts_with("https://")) {
            Some(u) => { a href=(u) rel="noopener noreferrer" { "“" (t.title) "”" } }
            None => { "“" (t.title) "”" }
        }
        " (" (t.state) @if let Some(l) = &t.learned { ", " (l) } ")"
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
            "Nobody yet",
        ] {
            assert!(html.contains(part), "{part} missing:\n{html}");
        }

        // Every line is closed, keeps its address, and says that its
        // numbers are on their way.
        assert_eq!(html.matches("<details class=\"hb-line\"").count(), 2);
        assert!(html.contains("<details class=\"hb-line\" id=\"f-checkout\">"));
        assert_eq!(html.matches(">Being read</span>").count(), 2, "{html}");
        // The text to copy is the Markdown, whole; the script shows the two
        // buttons.
        let from = html.find("id=\"handbook-text\"").expect("the block");
        let block = &html[from..from + html[from..].find("</pre>").expect("its end")];
        let text = block.split_once("<code>").map(|(_, t)| t);
        let text = text.and_then(|t| t.strip_suffix("</code>")).expect("code");
        assert_eq!(text, html! { (h.markdown) }.into_string());
        for button in [
            r#"class="btn ghost copy" type="button" hidden aria-controls="handbook-text""#,
            r#"class="btn print" type="button" hidden"#,
        ] {
            assert!(html.contains(button), "{button}");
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
        assert!(html.contains("href=\"/p/p1/map\""), "{html}");
        assert!(!html.contains("handbook.md"), "{html}");
    }
    /// Every fact of a feature is on the page once it is read, and an email
    /// address the map writes never is.
    #[test]
    fn a_line_opens_on_every_fact_and_shows_no_address() {
        use openlens_engine::feature_health::{TargetCheck, targets};
        use openlens_engine::handbook::{HealthBrief, Read, Used, Uses};
        let p = ProjectInfo {
            id: "p1",
            name: "P",
            key: "k",
        };
        let address = format!("ana{}example.com", char::from(64));
        let map = format!(
            "outcomes:
  - key: sales
    name: More sales
    measure: success:checkout
features:
  - key: checkout
    name: Checkout
    owner: {address}
    success: paid
    stage: beta
    serves: [sales]
    cadence: weekly
    targets: {{ completion: 0.8 }}
  - key: export
    name: Export
"
        );
        let map = openlens_featuremap::parse(&map).map.expect("a valid map");
        let brief = HealthBrief {
            summary: "Three quarters of the people use it.".into(),
            users: 74,
            active: 100,
            completion: Some((60, 80)),
            feedback: Some((4, Some(4.5))),
            targets: vec![TargetCheck {
                measure: "completion",
                target: 0.8,
                value: Some(0.75),
                state: targets::MISSED,
                why: None,
                label: "Sessions that finish it",
                sample: 80,
                interval: None,
                page: None,
            }],
        };
        let used = Used {
            users: 74,
            share: Some(0.74),
            finished_users: Some(65),
            finished: Some(0.88),
        };
        let read = Read {
            at: chrono::Utc::now(),
            version: 1,
            features: [("checkout".to_owned(), brief)].into(),
            uses: Some(Uses {
                period: None,
                features: [("checkout".to_owned(), used)].into(),
            }),
        };
        let finding = openlens_engine::analysed::Noted {
            id: 1,
            conclusion: "painful".into(),
            reason: "One in three gives up.".into(),
            priority: None,
            next_step: None,
            by: "by agent, 27 Dec 2026".into(),
        };
        let findings = Ok([("checkout".to_owned(), finding)].into());
        let tickets = [serde_json::from_value(serde_json::json!({
            "fp": "1", "kind": "insight", "subject": "checkout",
            "title": "Make paying faster", "created": "2026-12-01",
        }))
        .expect("a ticket")];
        let history = openlens_engine::inforce::History::default();
        let h = build(&Sources {
            project: "p1",
            environment: "production",
            map: &map,
            version: 1,
            health: Some(&read),
            goals: Some(&[]),
            waiting: None,
            tickets: &tickets,
            findings: &findings,
            history: &history,
            users: &[],
            digest_to: &[],
        });
        let html = handbook_page(&p, Some(&h), None).into_string();
        for part in [
            "1 target missed",
            "74%",
            "88%",
            "Three quarters of the people use it.",
            "finished 75% (60 of 80 sessions)",
            "beta · expected use weekly",
            "<code>paid</code>",
            "completion 80% (missed)",
            "<dd>More sales</dd>",
            "One in three gives up.",
            "“Make paying faster” (open)",
            "An email address in the map (not routed: no team member",
            // The feature whose numbers are missing says so, in place.
            ">Could not be read</span>",
        ] {
            assert!(html.contains(part), "{part} missing:\n{html}");
        }
        assert!(!html.contains(&address), "{html}");
    }

    /// Printed, the page is its text: no menu, no button, every line open,
    /// and a feature stays on one sheet when it fits.
    #[test]
    fn the_print_style_opens_the_lines_and_drops_the_shell() {
        let css = include_str!("../assets/css/v4_handbook.css");
        let print = css.split_once("@media print").expect("a print style").1;
        for has in [
            "break-inside: avoid",
            "::details-content",
            ".btn",
            "color-scheme: light",
        ] {
            assert!(print.contains(has), "{has}");
        }
        assert!(crate::COPY_JS.contains("beforeprint"));
    }
}
