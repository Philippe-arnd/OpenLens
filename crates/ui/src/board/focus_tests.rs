//! The friction cards and the *Active accounts* tile of the Focus board
//! (#1060), split from `tests.rs` to keep each file under 1000 lines.

use super::tests::{between, full, page};
use super::*;
use openlens_engine::board_focus::AccountsTile;
use openlens_engine::frictions::{Before, Example, Group};
use openlens_engine::session_digest::Kind;

/// A dead click on "<b>Continue</b>" in 34 of 90 recorded sessions of
/// /checkout, new against the days before.
fn friction() -> Group {
    Group {
        kind: Kind::DeadClick,
        page: Some("/checkout".into()),
        page_note: None,
        element: Some("<b>Continue</b>".into()),
        feature: None,
        feature_from: None,
        sessions: 34,
        users: 30,
        moments: 40,
        page_sessions: 90,
        share: 0.38,
        before: Before {
            sessions: 0,
            share: Some(0.0),
            page_sessions: 90,
        },
        difference: Some(0.2),
        interval: Some((0.1, 0.3)),
        p: Some(0.001),
        examples: vec![Example {
            session: "s-1".into(),
            at: "0:42".into(),
            link: "https://elsewhere.example/p/p1/replays/s-1?t=42000".into(),
        }],
    }
}

/// A friction that outscores every insight leads, quoting the element as
/// escaped text and linking to this dashboard's player; the insights
/// follow in the ranked list. On a share link it keeps no link.
#[test]
fn a_friction_that_outscores_the_insights_leads_with_an_example_to_watch() {
    let mut b = full();
    // No release verdict leads: the top card does.
    b.latest_release = None;
    b.frictions = Some(vec![friction()]);
    let html = page(&b);
    let lead = between(&html, r#"class="card lead""#, "</article>");
    assert!(
        lead.contains("“&lt;b&gt;Continue&lt;/b&gt;” does nothing on /checkout"),
        "{lead}"
    );
    assert!(lead.contains("Friction"), "{lead}");
    assert!(
        lead.contains("href=\"/p/p1/replays/s-1?t=42000\""),
        "{lead}"
    );
    assert!(!html.contains("elsewhere.example"), "{html}");
    // Every insight is still listed, after it.
    let ranked = between(&html, r#"class="card ranked""#, "</ol>");
    assert_eq!(
        ranked.matches(r#"<li class="row">"#).count(),
        b.insights.len(),
        "{ranked}"
    );
    let shared = render_shared(|| {
        board(
            &super::tests::project(),
            &b,
            &Filters::default(),
            "h",
            &[],
            None,
            &[],
        )
    })
    .into_string();
    assert!(shared.contains("does nothing on /checkout"), "{shared}");
    assert!(!shared.contains("/replays/s-1"), "{shared}");
}

/// A friction below the insights takes a row of the ranked list with its
/// sessions and how they moved, over the last 14 days.
#[test]
fn a_smaller_friction_is_a_ranked_row_with_its_sessions() {
    let mut b = full();
    b.latest_release = None;
    for c in &mut b.insights {
        c.score = 100.0;
    }
    b.frictions = Some(vec![friction()]);
    let html = page(&b);
    let lead = between(&html, r#"class="card lead""#, "</article>");
    assert!(!lead.contains("does nothing"), "{lead}");
    let ranked = between(&html, r#"class="card ranked""#, "</ol>");
    assert!(ranked.contains("does nothing on /checkout"), "{ranked}");
    assert!(ranked.contains("34</strong> sessions, new"), "{ranked}");
    assert!(ranked.contains("last 14 days"), "{ranked}");
}

/// The tile of the outcomes whose definition is `label`.
fn tile<'a>(html: &'a str, label: &str) -> Option<&'a str> {
    between(html, r#"id="out-h""#, "</section>")
        .split(r#"<div class="kpi-slot">"#)
        .find(|t| t.contains(&format!("Definition: {label}\"")))
}

/// When the app sends accounts, *Active accounts* takes the churn rate's
/// place: how many of the listed accounts, and the two largest falls;
/// without accounts, the churn rate stays.
#[test]
fn active_accounts_take_the_churn_rates_place_and_name_the_falls() {
    let mut b = full();
    assert!(tile(&page(&b), "Churn rate").is_some());
    b.accounts = Some(AccountsTile {
        active: 25,
        listed: 28,
        falls: vec![("Acme".into(), -0.5), ("Globex".into(), -0.12)],
        truncated: false,
    });
    let html = page(&b);
    assert!(tile(&html, "Churn rate").is_none(), "{html}");
    let t = tile(&html, "Active accounts").unwrap_or_else(|| panic!("{html}"));
    assert!(t.contains("25") && t.contains("of 28"), "{t}");
    assert!(t.contains("Acme ↓ 50 pts, Globex ↓ 12 pts"), "{t}");
    assert!(t.contains("/audience"), "{t}");
    // A number, never called a risk nor coloured (#1147).
    assert!(!t.contains("at-risk") && !t.contains("at risk"), "{t}");
    b.accounts = Some(AccountsTile {
        active: 28,
        listed: 28,
        falls: Vec::new(),
        truncated: false,
    });
    let none = page(&b);
    let t = tile(&none, "Active accounts").unwrap_or_else(|| panic!("{none}"));
    assert!(t.contains("none lost active users"), "{t}");
}
