//! The findings (#1148), on Next actions since #1317.

use super::tests::{between, compared, found, full, three};
use super::*;
use openlens_engine::analysed::Analysed;

/// The section, as Next actions shows it.
fn page(b: &Board) -> String {
    findings_section("p1", &Filters::default(), b).into_string()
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

/// #1148: nobody analysed it. It says so and concludes nothing.
#[test]
fn without_a_finding_nothing_is_judged() {
    let b = Board {
        analysed: Analysed::default(),
        latest_release: Some(compared(80)),
        ..full()
    };
    let html = page(&b);
    let s = said(&html);
    assert!(s.contains("Not analysed yet."), "{s}");
    assert!(
        !s.contains("card lead") && !s.contains("class=\"row"),
        "{s}"
    );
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

/// Without an account a reader gets what a finding concludes and when: not why, nor
/// what to do, nor who wrote it, nor an account's name.
#[test]
fn a_shared_page_keeps_only_the_conclusions_and_their_dates() {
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
    let mut b = b;
    b.share_findings();
    let shared = render_shared(|| findings_section("p1", &Filters::default(), &b)).into_string();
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
