//! What left the board (#620): each block is gone and the page that
//! holds it is one click away. Split from `tests.rs` to keep each file
//! under 1000 lines (#307).

use super::features_tests::used;
use super::tests::{compared, full, project};
use super::*;

/// Each block the board shed (#620): what marked it on the board.
const GONE: [(&str, &str); 7] = [
    ("Web Vitals", r#"id="wv-h""#),
    ("release table", "v2 compared with v1"),
    ("revenue", r#"id="rev-h""#),
    ("role gaps", r#"id="gaps-h""#),
    ("funnels", r#"id="fun-h""#),
    ("flag cohorts", r#"id="flags-h""#),
    ("paths to value", "Paths to value"),
];

/// A board with every source of the blocks it shed (#620).
fn with_everything() -> Board {
    let step = |event: &str, users, conversion| openlens_engine::FunnelStep {
        event: event.into(),
        users,
        conversion,
        median_secs: 30.0,
    };
    Board {
        role_gaps: vec![("Admin ".into(), 3)],
        roles: vec![openlens_engine::RoleUsers {
            role: Some("member".into()),
            users: 9,
        }],
        vitals: vec![openlens_engine::Vital {
            name: "LCP".into(),
            p75: 4800.0,
            rating: "poor".into(),
            samples: 121,
        }],
        funnels: vec![openlens_engine::Funnel {
            feature: "export".into(),
            steps: vec![step("export_open", 10, 1.0), step("export_done", 4, 0.4)],
        }],
        journeys: vec![openlens_engine::Journey {
            success: "export_done".into(),
            feature: "export".into(),
            path: vec!["home".into(), "search".into()],
            users: 5,
            share: 0.5,
        }],
        flag_cohorts: vec![openlens_engine::FlagCohort {
            flag: "new-nav".into(),
            with: openlens_engine::CohortStats::default(),
            without: openlens_engine::CohortStats::default(),
            p_errors: None,
            p_tasks: None,
            p_value: None,
        }],
        features: vec![used("export", 10, 4)],
        latest_release: Some(compared(8)),
        setup: Some((2, 3)),
        ..full()
    }
}

#[test]
fn the_shed_blocks_are_gone_and_each_page_that_holds_one_is_a_click_away() {
    let b = with_everything();
    let revenue = openlens_engine::Revenue {
        totals: vec![openlens_engine::Money {
            currency: "EUR".into(),
            total: 1234.0,
            payers: 7,
            per_active_user: 8.5,
            ..openlens_engine::Money::default()
        }],
        ..openlens_engine::Revenue::default()
    };
    let html = board(
        &project(),
        &b,
        &Filters::default(),
        "h",
        &[],
        Some(&revenue),
        &[],
    )
    .into_string();
    for (what, mark) in GONE {
        assert!(!html.contains(mark), "{what} left the board: {html}");
    }
    assert!(!html.contains("Who uses the app"), "{html}");
    assert!(!html.contains("new-nav</code> ") && !html.contains("Raw role"));
    // Where each went, one click away: Speed → Pages (Web Vitals);
    // the release cell → Releases; Paths to success → Feature flow; a
    // feature's row → its page (funnel, journeys); In flight → Flags;
    // the Setup cell and "Feature map" → the map (role gaps, the matrix);
    // the Income tile → Revenue; Break down → users per role.
    for href in [
        "/p/p1/pages?",
        "/p/p1/releases?",
        "/p/p1/flows?to=success",
        "/p/p1/features/export",
        "/p/p1/flags",
        "/p/p1/settings",
        "/p/p1/features?",
        "/p/p1/revenue?",
        "/p/p1/breakdown?by=role",
    ] {
        assert!(html.contains(&format!("href=\"{href}")), "{href}: {html}");
    }
}

/// A feature's insight card says how much feedback it got this week and
/// links to it (#718); a card without feedback, or a role's, says nothing.
#[test]
fn feature_cards_link_the_week_feedback() {
    let card = |kind: &'static str, subject: &str| openlens_engine::Insight {
        kind,
        title: format!("{kind} on {subject}"),
        evidence: "evidence".into(),
        next_step: "next".into(),
        score: 1.0,
        subject: subject.into(),
        figure: None,
        app_outcomes: Vec::new(),
        sessions: Vec::new(),
    };
    let quiet = Board {
        insights: vec![card("friction", "export"), card("stick_driver", "search")],
        ..full()
    };
    assert!(!super::tests::page(&quiet).contains("feedback this week"));
    let heard = Board {
        insights: vec![
            card("friction", "export"),
            card("stick_driver", "search"),
            card("role_blind_spot", "search"),
        ],
        feedback_week: vec![("search".into(), 3)],
        ..full()
    };
    let html = super::tests::page(&heard);
    assert_eq!(html.matches("3 feedback this week").count(), 1, "{html}");
    assert!(html.contains("/p/p1/features/search?"), "{html}");
}
