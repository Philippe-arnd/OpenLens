//! Goals: what is refused, stored and archived.

use super::hourly::{close_periods, guard_checks, last_pass, nothing_to_follow};
use super::*;

fn evaluated(choices: Vec<GoalChoice>, unavailable: Vec<(String, String, String)>) -> Evaluated {
    Evaluated {
        choices,
        unavailable,
        ..Evaluated::default()
    }
}

fn new_goal(kpi: &str, target: f64) -> NewGoal {
    let deadline = chrono::Utc::now().date_naive() + chrono::Duration::days(60);
    NewGoal {
        kpi: kpi.to_owned(),
        target,
        deadline: Some(deadline.format("%Y-%m-%d").to_string()),
        releases: None,
        owner: String::new(),
        guardrails: Vec::new(),
    }
}

/// #714: a project whose map declares no plans is refused a free →
/// paid conversion goal, with the reason; a feature's adoption needs a
/// feature of the map.
#[test]
fn business_goals_without_their_data_are_refused_with_the_reason() {
    let map = openlens_featuremap::parse(
        "version: 1\nfeatures:\n  - key: search\n    name: Search\n    entry: { routes: ['/search'] }\n",
    )
    .map
    .unwrap();
    assert!(map.plans.is_empty());
    let (b, w) = (crate::FullBoard::default(), goals::Weekly::default());
    let ev = evaluated(Vec::new(), unavailable(Some(&map), &b, &w));
    let err = build_goal(&ev, 0, new_goal("paid_conversion", 0.2)).unwrap_err();
    assert!(err.contains("plans:"), "{err}");
    let err = build_goal(&ev, 0, new_goal("feature_adoption:nope", 0.5)).unwrap_err();
    assert!(
        err.contains("`nope`") && err.contains("feature map"),
        "{err}"
    );
    // A feature of the map with no active user is refused for that.
    let err = build_goal(&ev, 0, new_goal("feature_adoption:search", 0.5)).unwrap_err();
    assert!(!err.contains("no feature"), "{err}");
}

/// #714: a revenue goal is set like any other, from the value now.
#[test]
fn a_revenue_goal_is_set_from_its_value_now() {
    let today = chrono::Utc::now().date_naive();
    let day = |back: i64| {
        (today - chrono::Duration::days(back))
            .format("%Y-%m-%d")
            .to_string()
    };
    let rows: Vec<(String, Option<String>, f64)> = (0..60)
        .map(|i| (day(i), Some("EUR".to_owned()), 10.0 + (60 - i) as f64))
        .collect();
    let w = goals::Weekly {
        revenue: goals::fold_revenue(&rows, None, today),
        ..goals::Weekly::default()
    };
    let b = crate::FullBoard::default();
    let (current, series) = goals::kpi_values_with(&b, &w, "revenue");
    let current = current.unwrap();
    let (label, up, share) = goals::kpi_info("revenue");
    let (_, suggested) = goals::suggest(current, &series, up, share);
    let ev = evaluated(
        vec![GoalChoice {
            kpi: "revenue".into(),
            label,
            up,
            share,
            current,
            suggested,
            ..GoalChoice::default()
        }],
        unavailable(None, &b, &w),
    );
    assert!(ev.unavailable.iter().all(|u| u.0 != "revenue"));
    let g = build_goal(&ev, 0, new_goal("revenue", current * 1.5)).unwrap();
    // Its gap: the target is above the value it was set at.
    assert!(g.up && g.target > g.baseline, "{g:?}");
    let (st, projected) = goals::status(&g, Some(current), &series, today);
    assert_eq!(st, Status::Open);
    assert!(projected.is_some(), "revenue has a weekly trend");
}

fn goal(id: &str) -> Goal {
    serde_json::from_value(json!({
        "id": id, "kpi": "bounce_rate", "target": 0.2, "up": false,
        "deadline": "2030-01-01", "owner": "", "baseline": 0.4, "created": "2026-01-01",
    }))
    .unwrap()
}

/// Two limits on one KPI share one incident: one of them would close what
/// the other opened, and nobody would be told.
#[test]
fn a_kpi_has_one_guardrail() {
    let choice = |kpi: &str, up| GoalChoice {
        kpi: kpi.into(),
        label: kpi.into(),
        up,
        share: true,
        current: 0.5,
        suggested: 0.5,
        ..GoalChoice::default()
    };
    let mut ev = evaluated(
        vec![choice("signup_rate", true), choice("bounce_rate", false)],
        Vec::new(),
    );
    let guard = |limit| NewGuardrail {
        kpi: "bounce_rate".into(),
        limit: Some(limit),
    };
    let with = |guardrails| NewGoal {
        guardrails,
        ..new_goal("signup_rate", 0.6)
    };
    assert_eq!(
        build_goal(&ev, 0, with(vec![guard(0.4)]))
            .unwrap()
            .guardrails
            .len(),
        1
    );
    let err = build_goal(&ev, 0, with(vec![guard(0.4), guard(0.6)])).unwrap_err();
    assert!(err.contains("bounce_rate"), "{err}");

    // A goal stored with both, by an earlier version, in either order.
    for limits in [[0.4, 0.6], [0.6, 0.4]] {
        let mut stored = goal("g1");
        stored.guardrails = limits
            .iter()
            .map(|limit| goals::Guardrail {
                kpi: "bounce_rate".into(),
                limit: *limit,
                up: false,
            })
            .collect();
        ev.rows = vec![GoalRow {
            goal: stored,
            label: "Sign-ups".into(),
            name: "Sign-ups".into(),
            share: true,
            current: None,
            behind: Behind::default(),
            standing: Standing::None,
            gap: None,
            projected: None,
            series: Vec::new(),
            status: String::new(),
            good: false,
            bad: false,
            days_left: 1,
            state: Status::Open,
            guards: limits
                .iter()
                .map(|limit| GuardRow {
                    label: "Bounce rate".into(),
                    share: true,
                    current: Some(0.5),
                    limit: *limit,
                    breached: 0.5 > *limit,
                })
                .collect(),
            moves: Vec::new(),
            marks: Vec::new(),
            app_outcomes: Vec::new(),
        }];
        let checks = guard_checks(&ev);
        assert_eq!(checks.len(), 1, "one check for one incident");
        assert!(checks[0].breached && checks[0].text.contains("40"));
    }
}

/// A list that cannot be read is not an empty one: nothing replaces it.
#[test]
fn unreadable_goals_are_refused_and_kept() {
    let meta = Meta::in_memory().unwrap();
    let p = meta.create_project("shop", None).unwrap().id;
    let push = || {
        edit(&meta, &p, GOALS, |all| {
            all.push(goal("g1"));
            Ok(())
        })
    };
    push().unwrap();
    push().unwrap();
    assert_eq!(
        stored(&meta, &p).unwrap().len(),
        2,
        "added to the list as it is"
    );
    meta.set_project_setting(&p, GOALS, "[{").unwrap();
    assert!(matches!(push(), Err(Error::Storage(_))));
    assert!(read::<Goal>(&meta, &p, GOALS).is_err());
    assert_eq!(
        meta.project_setting(&p, GOALS).unwrap().as_deref(),
        Some("[{")
    );
}

/// The numbers stored by the version before are still read, without a range.
#[test]
fn a_snapshot_without_ranges_still_loads() {
    let meta = Meta::in_memory().unwrap();
    let p = meta.create_project("shop", None).unwrap().id;
    let before = r#"{"day":"2026-12-01","missed":[],"goals":[],"rows":[["g1",0.3,"open"]],"suggestion":null}"#;
    meta.set_project_setting(&p, "goals_snapshot", before)
        .unwrap();
    assert_eq!(measured(&meta, &p).unwrap().0.len(), 1);
    assert!(ranges(&meta, &p).unwrap().is_empty());
}

/// Without a goal, one pass a day is enough for the target that the home page suggests.
#[test]
fn a_project_without_goals_is_measured_once_a_day() {
    let meta = Meta::in_memory().unwrap();
    let p = meta.create_project("shop", None).unwrap().id;
    let idle = || nothing_to_follow(&meta, &p);
    assert!(!idle(), "no pass yet");
    close_periods(&meta, &p, &evaluated(Vec::new(), Vec::new()));
    assert!(!idle(), "no value to suggest a target from yet");
    let choice = GoalChoice {
        kpi: "bounce_rate".into(),
        label: "Bounce rate".into(),
        up: false,
        share: true,
        current: 0.4,
        suggested: 0.3,
        ..GoalChoice::default()
    };
    close_periods(&meta, &p, &evaluated(vec![choice], Vec::new()));
    assert!(idle());

    let mut last = last_pass(&meta, &p).unwrap();
    last["day"] = json!("2020-01-01");
    meta.set_project_setting(&p, "goals_snapshot", &last.to_string())
        .unwrap();
    assert!(!idle(), "another day");
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    last["day"] = json!(today);
    meta.set_project_setting(&p, "goals_snapshot", &last.to_string())
        .unwrap();
    assert!(idle());
    edit(&meta, &p, GOALS, |all| {
        all.push(goal("g1"));
        Ok(())
    })
    .unwrap();
    assert!(!idle(), "a goal is measured every hour");
}

/// The archive is final: an hour without the weekly values archives
/// nothing, and the next one does.
#[test]
fn an_objective_is_not_archived_on_values_that_could_not_be_read() {
    let meta = Meta::in_memory().unwrap();
    let p = meta.create_project("shop", None).unwrap().id;
    let past = Objective {
        id: "o1".into(),
        title: "Fewer bounces".into(),
        goals: vec!["g1".into()],
        start: "2020-01-01".into(),
        end: "2020-03-31".into(),
        archived: None,
    };
    edit(&meta, &p, OBJECTIVES, |all| {
        all.push(past);
        Ok(())
    })
    .unwrap();
    let is_archived = || {
        read::<Objective>(&meta, &p, OBJECTIVES).unwrap()[0]
            .archived
            .is_some()
    };
    let mut ev = evaluated(Vec::new(), Vec::new());
    ev.unread = Some("too slow".into());
    close_periods(&meta, &p, &ev);
    assert!(!is_archived());
    ev.unread = None;
    close_periods(&meta, &p, &ev);
    assert!(is_archived());
}
