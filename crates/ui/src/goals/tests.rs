//! The Goals page: its lines, its words, what opens.

use openlens_engine::commands::goals::{Best, GuardRow};
use openlens_engine::goals::{Archived, Behind, Ended, Goal, Objective, Spread, Status};
use openlens_engine::ranges::Range;

use super::*;

const PROJECT: ProjectInfo<'static> = ProjectInfo {
    id: "d",
    name: "D",
    key: "k",
};

/// A goal of 8% or less on churn, by the last day of 2099.
pub(super) fn row(current: Option<f64>, spread: Spread) -> GoalRow {
    GoalRow {
        goal: Goal {
            id: "g1".into(),
            kpi: "churn".into(),
            target: 0.08,
            up: false,
            deadline: "2099-12-31".into(),
            owner: "Ana".into(),
            baseline: 0.12,
            created: "2026-11-01".into(),
            guardrails: Vec::new(),
            releases: None,
            releases_from: None,
            ended: None,
        },
        label: "Churn".into(),
        name: "Churn".into(),
        share: true,
        current,
        behind: Behind { spread, n: None },
        standing: openlens_engine::goals::standing(current, spread, 0.08, false),
        gap: current.map(|c| 0.08 - c),
        projected: Some(0.07),
        series: vec![
            ("2026-12-01".into(), 0.1),
            ("2026-12-08".into(), 0.09),
            ("2026-12-15".into(), 0.085),
        ],
        status: Status::Open.label().into(),
        good: false,
        bad: false,
        days_left: 30,
        state: Status::Open,
        guards: Vec::new(),
        moves: Vec::new(),
        marks: Vec::new(),
        app_outcomes: Vec::new(),
    }
}

pub(super) fn range(low: f64, high: f64) -> Spread {
    Spread::Range(Range { low, high })
}

pub(super) fn choice(kpi: &str, name: &str) -> GoalChoice {
    GoalChoice {
        kpi: kpi.into(),
        label: name.into(),
        name: name.into(),
        up: true,
        share: true,
        current: 0.71,
        suggested: 0.781,
        best: Some(Best {
            value: 0.84,
            day: "2026-12-01".into(),
            release: Some("v2.3".into()),
        }),
        ..GoalChoice::default()
    }
}

pub(super) fn page(ev: &Evaluated, admin: bool) -> String {
    page_with(ev, admin, None)
}

pub(super) fn page_with(ev: &Evaluated, admin: bool, form: Option<&GoalForm>) -> String {
    let viewer = RowActions {
        me: Some(("u1", admin)),
        pending: None,
    };
    goals(&PROJECT, ev, "2027-03-31", form, viewer).into_string()
}

pub(super) fn with(rows: Vec<GoalRow>) -> Evaluated {
    let mut ev = Evaluated::default();
    ev.rows = rows;
    ev
}

/// What a closed line shows: from its id to the end of its summary.
fn line<'a>(html: &'a str, id: &str) -> &'a str {
    let rest = &html[html.find(&format!("id=\"{id}\"")).unwrap()..];
    &rest[..rest.find("</summary>").unwrap()]
}

#[test]
fn each_reading_has_its_words_and_its_colour() {
    for (current, spread, words, tone) in [
        (
            0.05,
            range(0.04, 0.06),
            "Better than the goal",
            "tone-better",
        ),
        (0.064, range(0.04, 0.09), "Too close to call", "tone-close"),
        (0.11, range(0.1, 0.12), "Worse than the goal", "tone-worse"),
    ] {
        let html = page(&with(vec![row(Some(current), spread)]), true);
        let l = line(&html, "goal-g1");
        assert!(l.contains(words) && l.contains(tone), "{l}");
        assert!(l.contains("8% or less") && !l.contains("gl-quiet"), "{l}");
    }
}

/// Nothing is said of a value whose range is not known, and no colour says
/// it either.
#[test]
fn a_measure_without_a_range_has_no_colour() {
    let html = page(&with(vec![row(Some(0.05), Spread::Unknown)]), true);
    let l = line(&html, "goal-g1");
    assert!(l.contains("no range for this measure"), "{l}");
    assert!(l.contains("gl-quiet"), "{l}");
    for tone in ["tone-better", "tone-close", "tone-worse"] {
        assert!(!l.contains(tone), "{l}");
    }
}

#[test]
fn each_status_is_said_and_so_is_a_value_that_could_not_be_read() {
    for (state, said) in [
        (Status::Reached, "Reached, until 31 December 2099"),
        (Status::Missed, "Missed, until 31 December 2099"),
        (Status::Open, "Open, until 31 December 2099"),
        (Status::NotMeasured, "Not measured, until 31 December 2099"),
    ] {
        let mut r = row(None, Spread::Unknown);
        r.status = state.label().into();
        r.state = state;
        let mut ev = with(vec![r]);
        let html = page(&ev, true);
        let l = line(&html, "goal-g1");
        assert!(l.contains(said) && l.contains(">not measured<"), "{l}");
        ev.unread = Some("too slow".into());
        let html = page(&ev, true);
        assert!(line(&html, "goal-g1").contains("could not be read now"));
    }
}

#[test]
fn an_open_line_holds_all_that_is_behind_a_goal() {
    let mut r = row(Some(0.1), range(0.09, 0.11));
    r.guards = vec![GuardRow {
        label: "Bounce rate".into(),
        share: true,
        current: Some(0.5),
        limit: 0.4,
        breached: true,
    }];
    r.moves = vec![openlens_engine::goals::Move {
        release: "v2.4".into(),
        day: "2026-12-08".into(),
        delta: -0.01,
        good: true,
    }];
    let html = page(&with(vec![r]), true);
    for said in [
        "50% of the way from 12%",
        "at the deadline, if the trend goes on",
        "What moved it",
        "v2.4",
        "guardrail breached",
        "limit 40%",
        "in 30 days",
        "Ana",
        "Show as a table",
        "Goal: 8% or less",
        "confirm=remove",
    ] {
        assert!(html.contains(said), "{said}: {html}");
    }
    assert!(!html.contains("style="), "{html}");
}

#[test]
fn the_heading_counts_the_goals_until_the_last_one() {
    let mut second = row(Some(0.1), Spread::Unknown);
    second.goal.id = "g2".into();
    second.goal.deadline = "2098-03-31".into();
    let html = page(&with(vec![row(None, Spread::Unknown), second]), true);
    assert!(html.contains("2 goals, until 31 December 2099"), "{html}");
}

/// The measures of Home and three features first, the others one click away,
/// and none that has a goal already.
#[test]
fn the_measures_without_a_goal_come_with_a_suggestion() {
    let mut ev = with(vec![row(Some(0.05), Spread::Unknown)]);
    ev.choices = vec![
        choice("churn", "Churn"),
        choice("performance", "Performance"),
        choice("success:a", "A, finished"),
        choice("success:b", "B, finished"),
        choice("success:c", "C, finished"),
        choice("success:d", "D, finished"),
        choice("bounce_rate", "Bounce rate"),
    ];
    ev.unavailable = vec![("revenue".into(), "Revenue".into(), "it has no event".into())];
    let html = page(&ev, true);
    let free = &html[html.find("id=\"free-h\"").unwrap()..];
    let (first, rest) = free.split_once("All measures").unwrap();
    assert!(!first.contains("Churn"), "{first}");
    for said in ["Performance", "A, finished", "C, finished", "78.1% or more"] {
        assert!(first.contains(said), "{said}: {first}");
    }
    assert!(!first.contains("D, finished") && !first.contains("Bounce rate"));
    assert!(rest.contains("D, finished") && rest.contains("Bounce rate"));
    assert!(rest.contains("it has no event"), "{rest}");
    // Someone who only reads has the numbers, and nothing to set.
    let html = page(&ev, false);
    assert!(html.contains("78.1% or more") && !html.contains(">Set a goal"));
    assert!(!html.contains("it has no event"), "{html}");
}

#[test]
fn a_count_is_suggested_whole() {
    let mut people = choice("active_people", "Active people");
    (people.share, people.behind.spread) = (false, Spread::Exact);
    (people.current, people.suggested) = (48.0, 52.8);
    let mut ev = Evaluated::default();
    ev.choices = vec![people];
    let html = page(&ev, true);
    assert!(
        html.contains(">48<") && html.contains("53 or more"),
        "{html}"
    );
}

#[test]
fn the_goals_that_ended_are_below_with_their_last_value() {
    let mut old = row(Some(0.07), range(0.06, 0.075));
    old.goal.id = "g0".into();
    old.goal.ended = Some(Ended {
        day: "2025-12-31".into(),
        value: Some(0.07),
        behind: old.behind,
        reached: Some(true),
    });
    (old.good, old.status) = (true, "reached".into());
    let mut ev = with(vec![row(None, Spread::Unknown)]);
    ev.past = vec![old];
    let html = page(&ev, true);
    assert!(
        html.contains("Past goals</h2>") && html.contains(">1, 1 reached<"),
        "{html}"
    );
    let l = line(&html, "goal-g0");
    assert!(l.contains("Reached on 31 December 2025"), "{l}");
    assert!(l.contains("Better than the goal"), "{l}");
    assert!(html.contains("The value is the one of that day."), "{html}");
}

/// The links that other pages hold land on something that sets one.
#[test]
fn the_anchors_of_the_board_and_of_the_palette_are_there() {
    let mut ev = with(vec![row(Some(0.05), Spread::Unknown)]);
    ev.choices = vec![choice("performance", "Performance")];
    let html = page(&ev, true);
    assert!(html.contains("id=\"set-goal-h\""), "{html}");
    assert!(html.contains("id=\"set-objective\""), "{html}");
}

/// The goals do not depend on the objectives.
#[test]
fn the_goals_show_when_the_objectives_cannot_be_read() {
    let mut ev = with(vec![row(Some(0.05), Spread::Unknown)]);
    ev.objectives_unread = Some("the stored list cannot be read".into());
    let html = page(&ev, true);
    assert!(html.contains("The objectives cannot be read"), "{html}");
    assert!(html.contains(UNREADABLE_HOW), "{html}");
    assert!(html.contains("id=\"goal-g1\""), "{html}");
}

fn objective(id: &str, archived: Option<Archived>, results: Vec<KeyResult>) -> ObjectiveRow {
    ObjectiveRow {
        objective: Objective {
            id: id.into(),
            title: "Calmer pages".into(),
            goals: Vec::new(),
            start: "2025-01-01".into(),
            end: "2025-03-31".into(),
            archived,
        },
        status: "open".into(),
        good: false,
        bad: false,
        results,
    }
}

/// Each key result is a goal line of its own; an ended one says so and
/// keeps its last value.
#[test]
fn an_objective_shows_its_key_results_as_goal_lines() {
    let result = |name: &str, current: f64, ended: Option<&str>| KeyResult {
        name: name.into(),
        share: true,
        up: false,
        current: Some(current),
        target: 0.08,
        behind: Behind {
            spread: range(current - 0.01, current + 0.01),
            n: None,
        },
        standing: openlens_engine::goals::standing(
            Some(current),
            range(current - 0.01, current + 0.01),
            0.08,
            false,
        ),
        status: "open".into(),
        ended: ended.map(str::to_owned),
    };
    let mut ev = with(vec![row(Some(0.05), Spread::Unknown)]);
    ev.objectives = vec![objective(
        "o1",
        None,
        vec![
            result("Churn", 0.05, None),
            result("Checkout, left", 0.12, Some("2025-02-28")),
        ],
    )];
    let html = page(&ev, true);
    let o = &html[html.find("class=\"objective\"").unwrap()..];
    let o = &o[..o.find("</section>").unwrap()];
    assert_eq!(o.matches("goal-kr").count(), 2, "{o}");
    assert!(o.contains("Until 31 March 2025"), "{o}");
    let ended = &o[o.find("Checkout, left").unwrap()..];
    assert!(ended.contains("Ended on 28 February 2025"), "{ended}");
    assert!(ended.contains("12%") && ended.contains("Worse than the goal"));
    assert!(o.contains("confirm=remove&amp;item=o1"), "{o}");
}

/// A past objective keeps its final values as numbers: a share is written
/// as one, a duration is not.
#[test]
fn a_past_objective_writes_its_shares_in_percent() {
    let results = ["bounce_rate", "avg_secs"].map(|kpi| {
        let label = openlens_engine::goals::kpi_info(kpi).0;
        (kpi.to_owned(), label, Some(0.25), 0.5, true)
    });
    let mut ev = Evaluated::default();
    let archived = Archived {
        at: "2025-04-01".into(),
        achieved: true,
        results: results.to_vec(),
    };
    ev.objectives = vec![objective("o1", Some(archived), Vec::new())];
    let html = page(&ev, false);
    assert!(
        html.contains("Past objectives</h2>") && html.contains(">1, 1 achieved<"),
        "{html}"
    );
    let line = |kpi: &str| {
        let label = openlens_engine::goals::kpi_info(kpi).0;
        let rest = &html[html.find(&format!("{label}: ")).unwrap()..];
        rest[..rest.find('✓').unwrap()].to_owned()
    };
    let share = line("bounce_rate");
    assert!(share.contains("25%") && share.contains("50%"), "{share}");
    assert!(!line("avg_secs").contains('%'), "{html}");
}

/// The widths of the progress bars of a page, in order.
fn bar_widths(html: &str) -> Vec<f64> {
    html.split("<rect class=\"bar\" width=\"")
        .skip(1)
        .map(|s| s[..s.find('"').unwrap()].parse::<f64>().unwrap())
        .collect()
}

#[test]
fn goal_progress_bars_grow_with_progress_and_stay_inside_their_track() {
    // Behind the baseline, on the way, nearer, at the target, past it.
    let rows: Vec<GoalRow> = [0.15, 0.11, 0.1, 0.08, 0.05]
        .into_iter()
        .map(|v| row(Some(v), Spread::Unknown))
        .collect();
    let n = rows.len();
    let html = page(&with(rows), false);
    let widths = bar_widths(&html);
    assert_eq!(widths.len(), n, "one bar per goal: {html}");
    let track = html.matches("<rect class=\"track\" width=\"100\"").count();
    assert_eq!(track, n, "each bar has its track");
    assert!(widths.is_sorted(), "{widths:?}");
    assert!(widths[2] > widths[1] && widths[0] < widths[3], "{widths:?}");
    let inside = |w: &f64| (0.0..=100.0).contains(w);
    assert!(widths.iter().all(inside), "{widths:?}");
}
