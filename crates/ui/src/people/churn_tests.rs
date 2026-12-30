//! The Churn page's tests (#1352).

use super::*;
use openlens_engine::ChurnReport;
use openlens_engine::candidates::Candidate;
use openlens_engine::churn::{ChurnDay, Daily, State};
use openlens_engine::goals::{GoalStanding, Standing};
use openlens_engine::ranges::Range;

fn page(c: &ChurnReport, x: &ChurnExtras) -> String {
    let p = ProjectInfo {
        id: "d",
        name: "D",
        key: "k",
    };
    churn(&p, &Board::default(), &Filters::default(), c, x).into_string()
}

/// The drawing of a curve, between its card and the next one.
fn curve(html: &str) -> &str {
    let at = html.find("id=\"churn-curve\"").unwrap();
    &html[at..at + html[at..].find("</section>").unwrap()]
}

fn day(day: &str, left: i64) -> ChurnDay {
    ChurnDay {
        day: day.into(),
        active_at_start: 281,
        churned: left,
        churn_rate: Some(left as f64 / 281.0),
        churn_rate_range: Range::of(left, 281),
    }
}

/// 18 of 281 left on the last day; of those who arrived, 5 did.
fn report() -> ChurnReport {
    ChurnReport {
        window: 14,
        active_at_start: 300,
        churned_recent: 21,
        leave_week: vec![(0, 2), (1, 1), (6, 1), (12, 1)],
        daily: Some(Daily {
            state: State::Counted,
            days: vec![day("2026-12-27", 16), day("2026-12-28", 18)],
            before: vec![day("2026-11-29", 12), day("2026-11-30", 11)],
            ..Daily::default()
        }),
        ..ChurnReport::default()
    }
}

/// The people who left and those who arrived lately and left are two totals.
#[test]
fn when_they_leave_has_its_own_total() {
    let html = page(&report(), &ChurnExtras::default());
    assert!(
        html.contains("<strong>18</strong> of 281 people left"),
        "{html}"
    );
    assert!(
        html.contains("<strong>2 of 5</strong> left in their first week"),
        "{html}"
    );
    assert!(
        html.contains("for the 5 people who arrived in the last 90 days and left"),
        "{html}"
    );
    // Week 5 and after are one bar.
    assert!(
        html.contains("Later: in week 5 or after") && !html.contains("Week 5"),
        "{html}"
    );
    assert!(html.contains("<strong>Later</strong>: 2"), "{html}");
}

#[test]
fn the_curve_has_the_tone_of_its_goal_and_is_blue_without_one() {
    let html = page(&report(), &ChurnExtras::default());
    assert!(curve(&html).contains("tone-use"), "{html}");
    let goal = GoalStanding {
        kpi: "churn".into(),
        label: "Churn".into(),
        goal: "g1".into(),
        value: 0.064,
        range: Range::of(18, 281),
        target: 0.08,
        higher_is_better: false,
        deadline: "2027-06-30".into(),
        standing: Standing::Close,
    };
    let x = ChurnExtras {
        goal: Some(goal),
        ..ChurnExtras::default()
    };
    let html = page(&report(), &x);
    let curve = curve(&html);
    assert!(
        curve.contains("tone-close") && curve.contains("Too close to call"),
        "{curve}"
    );
    assert!(
        curve.contains("Goal: 8.0% or less") || curve.contains("Goal: 8% or less"),
        "{curve}"
    );
}

#[test]
fn a_goal_that_cannot_be_read_is_not_no_goal() {
    let said = "The goal on churn could not be read now";
    assert!(!page(&report(), &ChurnExtras::default()).contains(said));
    let x = ChurnExtras {
        goal_unread: true,
        ..ChurnExtras::default()
    };
    let html = page(&report(), &x);
    assert!(html.contains(said) && curve(&html).contains("tone-use"));
}

#[test]
fn no_curve_is_drawn_when_nobody_left_or_when_it_is_too_early() {
    let of = |daily| {
        let c = ChurnReport {
            window: 14,
            daily: Some(daily),
            ..ChurnReport::default()
        };
        page(&c, &ChurnExtras::default())
    };
    let nobody = of(Daily {
        state: State::Counted,
        days: vec![day("2026-12-27", 0), day("2026-12-28", 0)],
        ..Daily::default()
    });
    assert!(nobody.contains("Nobody left in these 2 days"), "{nobody}");
    assert!(
        nobody.contains("Nobody who arrived in the last 90 days has left"),
        "{nobody}"
    );
    let young = of(Daily {
        state: State::TooYoung,
        first_day: Some("2027-01-12".into()),
        ..Daily::default()
    });
    assert!(
        young.contains("The first number comes on 12 Jan 2027"),
        "{young}"
    );
    let waits = of(Daily::default());
    assert!(
        waits.contains("Reload the page in a few minutes"),
        "{waits}"
    );
}

/// A difference has a colour only when its range leaves out zero, and the
/// others say it in words.
#[test]
fn a_comparison_is_coloured_only_when_it_is_clear() {
    let of = |subject: &str, left: i64, stayed: i64| {
        Candidate::shares(
            "place",
            subject,
            "Last seen there",
            ("churned", left, 100),
            ("stayed", stayed, 100),
        )
        .unwrap()
    };
    let c = ChurnReport {
        comparisons: vec![of("reports", 60, 10), of("search", 11, 10)],
        compared: 9,
        ..ChurnReport::default()
    };
    let html = page(&c, &ChurnExtras::default());
    let at = html.find("id=\"diff-h\"").unwrap();
    let card = &html[at..at + html[at..].find("</section>").unwrap()];
    let (clear, close) = card.split_once("Last seen on search").unwrap();
    assert!(
        clear.contains("cmp-row tone-lost") && !clear.contains("Too close to call"),
        "{card}"
    );
    assert!(
        close.contains("Too close to call") && !close.contains("tone-lost"),
        "{card}"
    );
    assert!(
        card.contains("not causes") && card.contains("9 were compared"),
        "{card}"
    );
    assert!(html.contains("2 of 9 compared"), "{html}");
}
