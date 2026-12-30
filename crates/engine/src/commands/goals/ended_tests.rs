//! How a goal ends (D-381), and how one changes (D-380).

use serde_json::json;

use super::super::store::{OBJECTIVES, read, stored};
use super::super::{GoalChange, NewGuardrail, change};
use super::*;
use crate::goals::{Guardrail, Objective, Spread};

fn date(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

/// A goal of 20% bounces or fewer, whose last day is 10 December.
fn goal(id: &str) -> Goal {
    serde_json::from_value(json!({
        "id": id, "kpi": "bounce_rate", "target": 0.2, "up": false,
        "deadline": "2026-12-10", "owner": "", "baseline": 0.4, "created": "2026-10-01",
    }))
    .unwrap()
}

const EXACT: Behind = Behind {
    spread: Spread::Exact,
    n: Some(50),
};

/// Its row on `today`, with this value.
fn row(id: &str, value: Option<f64>, today: NaiveDate) -> GoalRow {
    goal_row(goal(id), today, &|_| (value, Vec::new()), &|_| EXACT)
}

fn evaluated(rows: Vec<GoalRow>) -> Evaluated {
    Evaluated {
        rows,
        past: Vec::new(),
        choices: Vec::new(),
        objectives: Vec::new(),
        unavailable: Vec::new(),
        unread: None,
        release_days: Vec::new(),
    }
}

/// The last pass was on `day` and left this value.
fn left(day: &str, value: f64) -> Before {
    Before {
        day: day.into(),
        values: BTreeMap::from([("g1".to_owned(), value)]),
        behind: BTreeMap::from([("g1".to_owned(), EXACT)]),
    }
}

#[test]
fn it_ends_the_day_after_its_last_day_with_the_value_just_read() {
    let last = date("2026-12-10");
    let on = |today, value, before: &Before| how(&row("g1", value, today), last, today, before);
    let before = left("2026-12-10", 0.5);
    assert_eq!(on(last, Some(0.1), &before), None, "its last day runs");
    let next = date("2026-12-11");
    let e = on(next, Some(0.2), &before).unwrap();
    assert_eq!((e.day.as_str(), e.value), ("2026-12-10", Some(0.2)));
    assert_eq!(e.reached, Some(true), "at the target");
    assert_eq!(e.behind, EXACT);
    // Not read just now: the one that its last day left.
    let e = on(next, None, &before).unwrap();
    assert_eq!((e.value, e.reached), (Some(0.5), Some(false)));
    // Nothing yet: the next pass tries again.
    assert_eq!(on(next, None, &left("2026-12-09", 0.5)), None);
}

#[test]
fn no_value_of_another_day_is_taken_for_the_one_of_its_last_day() {
    let (last, later) = (date("2026-12-10"), date("2026-12-28"));
    let r = row("g1", Some(0.1), later);
    let e = how(&r, last, later, &left("2026-12-10", 0.5)).unwrap();
    assert_eq!(e.value, Some(0.5), "the server was off since");
    let e = how(&r, last, later, &left("2026-12-27", 0.5)).unwrap();
    assert_eq!((e.day.as_str(), e.value), ("2026-12-10", None));
    assert_eq!(e.reached, None);
    assert_eq!(e.status(), Status::NotMeasured);
}

#[test]
fn an_end_is_stored_once_and_the_objective_still_finds_the_goal() {
    let meta = Meta::in_memory().unwrap();
    let p = meta.create_project("shop", None).unwrap().id;
    let today = date("2026-12-11");
    edit(&meta, &p, GOALS, |all| {
        all.extend([goal("g1"), goal("g2")]);
        Ok(())
    })
    .unwrap();
    let mut ev = evaluated(vec![
        row("g1", Some(0.5), today),
        row("g2", Some(0.1), today),
    ]);
    // Someone moves the target of the second one meanwhile.
    edit(&meta, &p, GOALS, |all: &mut Vec<Goal>| {
        all[1].target = 0.05;
        Ok(())
    })
    .unwrap();
    let ends = |ev: &Evaluated| -> Vec<(Goal, Ended)> {
        let last = date("2026-12-10");
        let one = |r: &GoalRow| how(r, last, today, &Before::default()).unwrap();
        ev.rows.iter().map(|r| (r.goal.clone(), one(r))).collect()
    };
    let how = ends(&ev);
    store(&meta, &p, &mut ev, how, today).unwrap();
    assert_eq!(ev.rows.len(), 1, "the changed one runs until the next pass");
    assert_eq!(ev.past[0].goal.id, "g1");
    assert!(ev.past[0].bad && ev.past[0].current == Some(0.5));
    let kept = stored(&meta, &p).unwrap();
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0].ended.as_ref().unwrap().value, Some(0.5));
    assert!(kept[1].open());

    let o = Objective {
        id: "o1".into(),
        title: "Fewer bounces".into(),
        goals: vec!["g1".into()],
        start: "2026-10-01".into(),
        end: "2099-12-31".into(),
        archived: None,
    };
    let rows = super::super::objective_rows(vec![o], &ev.rows, &ev.past);
    assert!(rows[0].bad, "it was missed");
    assert_eq!(rows[0].results.len(), 1);
    assert!(read::<Objective>(&meta, &p, OBJECTIVES).unwrap().is_empty());
}

#[test]
fn the_oldest_ended_goal_leaves_first_and_one_that_runs_stays() {
    let ended = |i: usize| Goal {
        ended: Some(Ended {
            day: format!("2026-{:02}-{:02}", 1 + i / 28, 1 + i % 28),
            ..Ended::default()
        }),
        ..goal(&format!("e{i}"))
    };
    let mut all: Vec<Goal> = (0..=KEPT).rev().map(ended).collect();
    all.push(goal("runs"));
    keep_latest(&mut all);
    assert_eq!(all.len(), KEPT + 1);
    assert!(all.iter().any(|g| g.id == "runs"));
    assert!(all.iter().all(|g| g.id != "e0"), "the oldest one left");
}

#[test]
fn a_changed_goal_is_the_same_goal() {
    let today = date("2026-12-01");
    let mut was = goal("g1");
    was.guardrails = vec![Guardrail {
        kpi: "error_rate".into(),
        limit: 0.05,
        up: false,
    }];
    let to = |c: GoalChange, seen: &[String]| change::changed(&was, c, None, seen, today);
    let given = GoalChange {
        target: Some(0.1),
        deadline: Some("2027-01-31".into()),
        ..GoalChange::default()
    };
    let now = to(given, &[]).unwrap();
    let expected = Goal {
        target: 0.1,
        deadline: "2027-01-31".into(),
        ..was.clone()
    };
    assert_eq!(now, expected, "nothing else moves");

    // A number of releases is counted from the day it is given.
    let seen: Vec<String> = ["2026-11-01", "2026-11-11", "2026-11-21"]
        .map(str::to_owned)
        .to_vec();
    let given = GoalChange {
        releases: Some(2),
        ..GoalChange::default()
    };
    let now = to(given, &seen).unwrap();
    assert_eq!(now.releases, Some(2));
    assert_eq!(now.releases_from.as_deref(), Some("2026-12-01"));
    assert_eq!(now.created, was.created);

    let none = GoalChange {
        guardrails: Some(Vec::<NewGuardrail>::new()),
        ..GoalChange::default()
    };
    assert!(to(none, &[]).unwrap().guardrails.is_empty());
    let refused = [
        GoalChange {
            target: Some(1.5),
            ..GoalChange::default()
        },
        GoalChange {
            deadline: Some("2026-11-30".into()),
            ..GoalChange::default()
        },
        GoalChange {
            releases: Some(3),
            ..GoalChange::default()
        },
    ];
    for c in refused {
        assert!(to(c.clone(), &[]).is_err(), "{c:?}");
    }
    let other = serde_json::from_value::<GoalChange>(json!({"kpi": "dau"}));
    assert!(other.is_err(), "another KPI is another goal");
}
