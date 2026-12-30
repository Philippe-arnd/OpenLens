//! The Focus board's findings (#1148), frictions and *Active accounts* tile
//! (#1060), split from `tests.rs` to keep each file under 1000 lines.

use super::tests::{between, compared, found, full, page, shared_page, three};
use super::*;
use openlens_engine::analysed::Analysed;
use openlens_engine::board_focus::AccountsTile;
use openlens_engine::commands::in_flight::{Measured, Stage};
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

/// The findings section of `html`.
fn said(html: &str) -> &str {
    between(html, r#"id="find-h""#, "</section>")
}

/// The author's order, words and next step; OpenLens adds none.
#[test]
fn the_findings_read_in_their_author_s_order_and_words() {
    let html = page(&full());
    let s = said(&html);
    let at = |t: &str| s.find(t).unwrap_or_else(|| panic!("{t}: {s}"));
    assert!(at("Last analysis: 27 Dec 2026, by claude") < at("Release v2: regressed"));
    assert!(at("Release v2: regressed") < at("Feature billing: painful"));
    assert!(at("Feature billing: painful") < at("Feature reports: healthy"));
    assert_eq!(s.matches(r#"class="card lead""#).count(), 1, "{s}");
    assert_eq!(s.matches(r#"class="row finding""#).count(), 2, "{s}");
    for f in three() {
        assert!(s.contains(&f.latest.said.reason), "{s}");
        let next = f.latest.said.next_step.unwrap_or_default();
        assert!(s.contains(&next), "{next}: {s}");
    }
    assert!(
        s.contains("high priority") && s.contains("by claude"),
        "{s}"
    );
    for href in ["Errors on v2", "Full comparison", "/p/p1/features/billing"] {
        assert!(s.contains(href), "{href}: {s}");
    }
    assert!(!s.contains("/tickets/new"), "no ticket button (D-166): {s}");
}

/// The measures of the newest release stand beside the finding on it, with
/// their samples; the same numbers without a finding are no finding (#1145).
#[test]
fn a_finding_on_the_newest_release_has_its_measures_beside_it() {
    let b = Board {
        latest_release: Some(found(80, "regressed")),
        ..full()
    };
    let html = page(&b);
    let lead = between(said(&html), r#"class="card lead""#, "</article>");
    assert!(
        lead.contains(r#"<div class="layers">"#) && lead.contains("n 500 → 400"),
        "{lead}"
    );
    let open = Board {
        latest_release: Some(compared(80)),
        analysed: Analysed::default(),
        ..full()
    };
    let html = page(&open);
    assert!(!said(&html).contains("v2"), "{html}");
}

/// #1148: nobody analysed it. The board says so, concludes nothing, and
/// still gives its measures.
#[test]
fn without_a_finding_the_board_keeps_its_measures_and_judges_nothing() {
    let b = Board {
        analysed: Analysed::default(),
        latest_release: Some(compared(80)),
        frictions: Some(vec![friction()]),
        ..full()
    };
    let html = page(&b);
    let s = said(&html);
    assert!(s.contains("Not analysed yet."), "{s}");
    assert!(
        !s.contains("card lead") && !s.contains("class=\"row"),
        "{s}"
    );
    for part in ["out-h", "use-h", "fric-h", "trend-h", "loop-h"] {
        assert!(html.contains(&format!("id=\"{part}\"")), "{part}");
    }
    for word in ["regressed", "Regressed", "healthy", "painful", "Next step"] {
        assert!(!html.contains(word), "{word}: {html}");
    }
    // Analysed once, and every finding closed since.
    let closed = Board {
        analysed: Analysed {
            findings: Vec::new(),
            ..full().analysed
        },
        ..full()
    };
    let html = page(&closed);
    assert!(said(&html).contains("Last analysis: 27 Dec 2026"), "{html}");
    assert!(said(&html).contains("No finding is open."), "{html}");
    // Unread is neither.
    let unread = Board {
        analysed: Analysed {
            unavailable: Some("disk".into()),
            ..Analysed::default()
        },
        ..full()
    };
    let html = page(&unread);
    let s = said(&html);
    assert!(s.contains("could not be read"), "{s}");
    assert!(
        !s.contains("Not analysed") && !s.contains("No finding"),
        "{s}"
    );
}

/// A shared board keeps what a finding concludes and when: not why, nor
/// what to do, nor who wrote it, nor an account's name.
#[test]
fn a_shared_board_keeps_only_the_conclusions_and_their_dates() {
    let mut all = three();
    all.push(crate::analysed::finding(
        openlens_engine::findings::Kind::Account,
        "Acme",
        "at_risk",
    ));
    all.push(crate::analysed::finding(
        openlens_engine::findings::Kind::Ticket,
        "Margins are wrong",
        "improved",
    ));
    let b = Board {
        latest_release: Some(found(80, "regressed")),
        analysed: Analysed::of(all, "production"),
        ..full()
    };
    let own = page(&b);
    assert!(own.contains("Account Acme: at risk"));
    assert!(own.contains("Ticket Margins are wrong: improved"));
    let shared = shared_page(&b);
    let s = said(&shared);
    assert!(s.contains("Release v2: regressed"), "{s}");
    assert!(s.contains("A ticket: improved"), "{s}");
    assert!(s.contains("Last analysis: 27 Dec 2026"), "{s}");
    assert!(!s.contains("<a "), "{s}");
    for secret in ["claude", "gives up", "hits ", "Look at", "priority", "Acme"] {
        assert!(!s.contains(secret), "{secret}: {s}");
    }
    for private in ["claude", "Acme", "Margins"] {
        assert!(!shared.contains(private), "{private}: {shared}");
    }
}

/// The frictions are counts (#1060, #1148): the element as escaped text, its
/// sessions, an example in this dashboard's player, and no advice. On a
/// share link they keep no link, no element and no page (D-281), as in a
/// shared digest.
#[test]
fn the_frictions_are_counts_with_an_example_to_watch() {
    let b = Board {
        frictions: Some(vec![friction()]),
        ..full()
    };
    let html = page(&b);
    let s = between(&html, r#"id="fric-h""#, "</section>");
    assert!(s.contains("&lt;b&gt;Continue&lt;/b&gt;"), "{s}");
    assert!(s.contains(">34<") && s.contains("▲ new"), "{s}");
    assert!(s.contains("last 14 days") && s.contains("/checkout"), "{s}");
    assert!(s.contains("href=\"/p/p1/replays/s-1?t=42000\""), "{s}");
    assert!(!html.contains("elsewhere.example"), "{html}");
    let shared = shared_page(&b);
    let s = between(&shared, r#"id="fric-h""#, "</section>");
    assert!(s.contains("nothing happened") && s.contains(">34<"), "{s}");
    assert!(!shared.contains("Continue"), "{shared}");
    assert!(
        !s.contains("/checkout") && !s.contains("before first page view"),
        "{s}"
    );
    assert!(!shared.contains("/replays/s-1"), "{shared}");
    // None read: no section, and nothing said about it.
    assert!(!page(&full()).contains("fric-h"));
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

/// On a share link a ticket in flight keeps its number and what the finding
/// on it concludes: not its title (D-333), nor why, nor who wrote it (D-212).
/// An account is counted, never named, as in a shared digest.
#[test]
fn a_shared_board_names_no_ticket_and_no_account() {
    let mut b = full();
    b.in_flight.tickets = vec![Measured {
        title: "Checkout stalls".into(),
        issue: (7, "https://github.com/o/r/issues/7".into()),
        stage: Stage::Measured {
            release: "v2".into(),
            word: "improved".into(),
            evidence: "Fewer people give up".into(),
            by: "by Ana Doe, 27 Dec 2026".into(),
        },
    }];
    b.accounts = Some(AccountsTile {
        active: 25,
        listed: 28,
        falls: vec![("Globex".into(), -0.5)],
        truncated: false,
    });
    let html = page(&b);
    let shared = shared_page(&b);
    for private in [
        "Checkout stalls",
        "Fewer people give up",
        "Ana Doe",
        "Globex",
    ] {
        assert!(html.contains(private), "{private}: {html}");
        assert!(!shared.contains(private), "{private}: {shared}");
    }
    assert!(shared.contains("Ticket #7") && shared.contains(">improved<"));
    let t = tile(&shared, "Active accounts").unwrap_or_else(|| panic!("{shared}"));
    assert!(t.contains("of 28") && !t.contains("none lost"), "{t}");
}
