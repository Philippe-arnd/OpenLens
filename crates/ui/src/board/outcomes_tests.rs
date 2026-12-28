//! The Focus board's Outcomes tiles (#616, #613), split from `tests.rs`
//! to keep each file under 1000 lines (#307).

use super::tests::{between, full, page, project};
use super::*;
use openlens_engine::RetentionRow;

/// One tile of the outcomes (#616), found by its definition's label.
fn outcome<'a>(html: &'a str, label: &str) -> &'a str {
    between(html, r#"id="out-h""#, "</section>")
        .split(r#"<div class="kpi-slot">"#)
        .find(|t| t.contains(&format!("Definition: {label}\"")))
        .unwrap_or_else(|| panic!("no {label} tile: {html}"))
}

/// #613: on a window, Reach's headline is the window's active users, not
/// today's partial day, which comes second and says so.
#[test]
fn reach_counts_the_window_and_today_comes_second() {
    let mut b = full();
    b.users.dau = 3;
    b.users.known = 300;
    b.roles = vec![
        openlens_engine::RoleUsers {
            role: Some("member".into()),
            users: 115,
        },
        openlens_engine::RoleUsers {
            role: None,
            users: 7,
        },
    ];
    let window = b.window.as_ref().unwrap().current.users;
    assert_ne!(
        window, b.users.dau,
        "the two must differ to tell them apart"
    );
    let html = page(&b);
    let reach = outcome(&html, "Active users");
    let headline = between(reach, r#"class="kpi-value""#, "</div>");
    assert!(
        headline.ends_with(&format!(">{}", compact(window))),
        "{headline}"
    );
    assert!(
        !headline.ends_with(&format!(">{}", compact(b.users.dau))),
        "{headline}"
    );
    assert!(
        reach.contains(&format!("{} today, so far", compact(b.users.dau))),
        "{reach}"
    );
    assert!(
        reach.contains(&format!("of {} known", compact(b.users.known))),
        "{reach}"
    );
    // The role split names the roles, not the users without one.
    assert!(
        reach.contains("member: 115") && !reach.contains(": 7"),
        "{reach}"
    );
    // The v3 tile (#1059): its label, no question above it, and its
    // curve last.
    assert!(!reach.contains("Reach"), "no eyebrow: {reach}");
    assert!(reach.contains(r#"<svg class="spl""#), "{reach}");
}

/// A tile that compares with nothing shows no arrow (#616): Retention
/// says its numbers, Speed its grade against the public threshold.
#[test]
fn a_tile_without_a_comparison_shows_no_delta() {
    let mut b = full();
    let churn = openlens_engine::ChurnLine {
        window: 14,
        active_at_start: 185,
        churned_recent: 41,
        median_days: Some(19),
        ..openlens_engine::ChurnLine::default()
    };
    b.churn = Some(churn.clone());
    b.vitals = vec![openlens_engine::Vital {
        name: "LCP".into(),
        p75: 4800.0,
        rating: "poor".into(),
        samples: 121,
    }];
    let html = page(&b);
    let retention = outcome(&html, "Churn rate");
    assert!(!retention.contains(r#"class="delta "#), "{retention}");
    assert!(
        retention.contains(&pct(churn.rate().unwrap())),
        "{retention}"
    );
    assert!(
        retention.contains(&format!(
            "half are gone by day {}",
            churn.median_days.unwrap()
        )),
        "{retention}"
    );
    let speed = outcome(&html, "Largest paint p75");
    let good = openlens_engine::vitals_guide("LCP").unwrap().good;
    assert!(!speed.contains(r#"class="delta "#), "{speed}");
    assert!(
        speed.contains(&format!("good ≤ {} s", good / 1000.0)),
        "{speed}"
    );
    assert!(speed.contains(r#"class="status bad""#), "graded: {speed}");
    // With nothing measured, a tile says so instead of a zero.
    b.churn = None;
    b.vitals.clear();
    let html = page(&b);
    for label in ["Churn rate", "Largest paint p75"] {
        let tile = outcome(&html, label);
        assert!(!tile.contains(r#"class="delta "#), "{tile}");
        assert!(tile.contains("—") && !tile.contains("0.0%"), "{tile}");
    }
}

/// Revenue is a sixth tile, and only when there is revenue (#616).
#[test]
fn revenue_gets_a_tile_only_when_there_is_revenue() {
    let b = full();
    let without = page(&b);
    let r = openlens_engine::Revenue {
        totals: vec![openlens_engine::Money {
            currency: "EUR".into(),
            total: 1200.0,
            orders: 30,
            payers: 12,
            per_active_user: 8.3,
        }],
        ..openlens_engine::Revenue::default()
    };
    let with = board(&project(), &b, &Filters::default(), "h", &[], Some(&r), &[]).into_string();
    let slots = |html: &str| {
        between(html, r#"id="out-h""#, "</section>")
            .matches(r#"class="kpi-slot""#)
            .count()
    };
    assert_eq!(slots(&with), slots(&without) + 1);
    assert!(!between(&without, r#"id="out-h""#, "</section>").contains("/revenue"));
    let tile = outcome(&with, "Revenue");
    assert!(tile.contains("/p/p1/revenue?"), "{tile}");
    assert!(tile.contains(&money(1200.0, "EUR")), "{tile}");
}

/// Each outcome opens its page, the board's filters carried along.
#[test]
fn each_outcome_opens_its_page_with_the_board_filters() {
    let f = Filters {
        role: Some("admin".into()),
        ..Filters::default()
    };
    let html = board(&project(), &full(), &f, "h", &[], None, &[]).into_string();
    let tiles = between(&html, r#"id="out-h""#, "</section>");
    for path in ["/audience", "/features", "/churn", "/errors", "/pages"] {
        let href = detail_url("p1", path, &f).replace('&', "&amp;");
        assert!(
            tiles.contains(&format!(r#"href="{href}""#)),
            "{path}: {tiles}"
        );
    }
}

/// #623: the Quality tile's second line is the server side of the same
/// window, and says when there is none rather than a zero.
#[test]
fn quality_adds_the_share_of_server_requests_answered_5xx() {
    let mut b = full();
    b.server = Some(openlens_engine::board_backend::ServerLine {
        requests: 2_000,
        errors: 14,
        ..Default::default()
    });
    let html = page(&b);
    let quality = outcome(&html, "Sessions with errors");
    assert!(
        quality.contains(&format!(
            "{} of server requests answered 5xx",
            pct(14.0 / 2_000.0)
        )),
        "{quality}"
    );
    // No server stats in the window: one line says so, no number.
    b.server = Some(Default::default());
    let html = page(&b);
    let quality = outcome(&html, "Sessions with errors");
    assert!(
        quality.contains("No server request stats") && !quality.contains("answered 5xx"),
        "{quality}"
    );
}

#[test]
fn the_retention_line_draws_every_complete_cohort_once_there_are_three() {
    let row = |week: &str, w1: f64| RetentionRow {
        week: week.into(),
        users: 20,
        weeks: vec![w1, 0.1],
    };
    let mut rows = vec![
        row("2026-10-05", 0.6),
        row("2026-10-12", 0.5),
        row("2026-10-19", 0.4),
        row("2026-10-26", 0.3),
    ];
    // The newest cohort is still in its week 1: not drawn.
    rows.push(RetentionRow {
        week: "2026-11-02".into(),
        users: 9,
        weeks: vec![0.9],
    });
    let b = Board {
        retention_trend: openlens_engine::retention_trend(&rows),
        retention: rows,
        ..full()
    };
    let html = page(&b);
    let line = between(&html, r#"id="ret-h""#, "</section>");
    let bars = between(line, r#"<svg class="spark cohorts""#, "</svg>");
    assert_eq!(bars.matches("<rect").count(), 4, "{bars}");
    assert!(!bars.contains(&pct(0.9)), "{bars}");
    // Two cohorts: the line names both, no bars.
    let two = between(&page(&full()), r#"id="ret-h""#, "</section>").to_owned();
    assert!(!two.contains("spark cohorts"), "{two}");
}

/// #1118, #1147: the mood check's tile gives the net score with its range
/// and its answers whatever their number, and the difference with its own
/// range, never called good or bad; no tile when nobody was asked.
#[test]
fn how_people_feel_shows_its_range_whatever_the_number_of_answers() {
    use openlens_engine::mood_score::{Answers, MoodScore};
    let mut b = full();
    assert!(
        !page(&b).contains("How people feel"),
        "nobody asked: no tile"
    );
    b.mood = MoodScore::of(
        Answers {
            levels: [1, 2, 3],
            shown: 12,
        },
        Answers::default(),
    );
    let html = page(&b);
    let few = outcome(&html, "How people feel");
    assert!(few.contains("+33") && few.contains("6 answers"), "{few}");
    assert!(few.contains("range −"), "{few}");
    assert!(few.contains("50.0% of those asked answered"), "{few}");
    b.mood = MoodScore::of(
        Answers {
            levels: [2, 4, 24],
            shown: 40,
        },
        Answers {
            levels: [20, 6, 4],
            shown: 40,
        },
    );
    let html = page(&b);
    let told = outcome(&html, "How people feel");
    assert!(told.contains("+73") && told.contains("range +"), "{told}");
    assert!(told.contains("30 answers"), "{told}");
    assert!(
        told.contains("delta flat") && told.contains("was −53; the difference is +"),
        "{told}"
    );
    // Every answer the same: the range is still a range.
    b.mood = MoodScore::of(
        Answers {
            levels: [0, 0, 12],
            shown: 12,
        },
        Answers::default(),
    );
    let html = page(&b);
    let all = outcome(&html, "How people feel");
    assert!(all.contains("+100") && all.contains("to +100"), "{all}");
    assert!(!all.contains("range +100 to"), "{all}");
}
