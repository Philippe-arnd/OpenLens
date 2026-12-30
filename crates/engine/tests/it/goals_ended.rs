//! Changing a goal (D-380), and what stays of one whose time is over
//! (D-381): its last value, and a next action when it was missed.

use openlens_engine::commands::actions::{self, DismissInput, NextInput};
use openlens_engine::commands::goals::{
    ChangeGoal, ChangeGoalInput, GoalChange, hourly, measured, snapshot,
};
use openlens_engine::commands::{Caller, Command, Error, Host};
use openlens_engine::goals::{Ended, Goal};
use openlens_meta::Project;

use super::goals_hourly::{goal, set, shop};
use super::next_actions::Shop;
use super::*;

fn stored(h: &impl Host, p: &Project) -> Vec<Goal> {
    let json = h.meta().project_setting(&p.id, "goals").unwrap().unwrap();
    serde_json::from_str(&json).unwrap()
}

fn day(ahead: i64) -> String {
    (Utc::now() + Duration::days(ahead))
        .format("%Y-%m-%d")
        .to_string()
}

fn change(p: &Project, goal: &str, change: GoalChange) -> ChangeGoalInput {
    ChangeGoalInput {
        project: p.id.clone(),
        goal: goal.into(),
        change,
    }
}

#[tokio::test]
async fn the_next_pass_reads_the_target_that_changed() {
    let (host, p) = shop();
    let mut g = goal("bounce_rate", Vec::new());
    g.deadline = day(30);
    set(&host, &p, std::slice::from_ref(&g));
    hourly(&host, &p).await.unwrap();
    assert_eq!(measured(host.meta(), &p.id).unwrap().0[0].2, "open");
    let to = GoalChange {
        target: Some(1.0),
        ..GoalChange::default()
    };
    let me = Caller::default();
    let c = ChangeGoal::run(&host, &me, change(&p, &g.id, to.clone()))
        .await
        .unwrap();
    assert_eq!(c.said, "bounce_rate: target -1 → 1");
    assert_eq!(stored(&host, &p), [Goal { target: 1.0, ..g }]);
    hourly(&host, &p).await.unwrap();
    assert_eq!(measured(host.meta(), &p.id).unwrap().0[0].2, "reached");

    let nothing = change(&p, "bounce_rate", GoalChange::default());
    let r = ChangeGoal::run(&host, &me, nothing).await;
    assert!(matches!(r, Err(Error::Invalid(_))));
    let r = ChangeGoal::run(&host, &me, change(&p, "none", to)).await;
    assert!(matches!(r, Err(Error::Invalid(_))));
}

#[tokio::test]
async fn a_goal_past_its_date_keeps_the_value_of_that_day() {
    let (host, p) = shop();
    let mut yesterday = goal("bounce_rate", Vec::new());
    yesterday.deadline = day(-1);
    let mut long_ago = goal("error_rate", Vec::new());
    long_ago.deadline = day(-10);
    set(&host, &p, &[yesterday, long_ago, goal("dau", Vec::new())]);
    hourly(&host, &p).await.unwrap();

    let first = stored(&host, &p);
    let e = first[0].ended.clone().unwrap();
    assert_eq!(e.day, day(-1));
    assert!(e.value.is_some() && e.reached == Some(false), "{e:?}");
    let e = first[1].ended.as_ref().unwrap();
    assert_eq!(e.day, day(-10));
    assert_eq!((e.value, e.reached), (None, None), "its day was not read");
    assert!(first[2].open());
    let (rows, _) = measured(host.meta(), &p.id).unwrap();
    assert_eq!(
        rows.len(),
        1,
        "only the one that runs is measured: {rows:?}"
    );
    // The missed one is said until somebody decides.
    let (_, lines) = snapshot(host.meta(), &p.id).unwrap();
    assert!(lines.iter().any(|(_, st)| st == "missed"), "{lines:?}");

    // More visits come in, and the ended ones do not move.
    let mut late = mk(
        &E {
            user: "late",
            role: "member",
            session: "late-1",
            event: "$pageview",
            mins_ago: 1,
            feature: None,
            release: "v2",
            props: "{}",
        },
        0,
    );
    late.project.clone_from(&p.id);
    let (mut w, _) = Writer::open(host.data_dir(), FlushPolicy::default()).unwrap();
    w.append(&[late]).unwrap();
    w.flush().unwrap();
    hourly(&host, &p).await.unwrap();
    assert_eq!(stored(&host, &p), first);

    let to = GoalChange {
        target: Some(1.0),
        ..GoalChange::default()
    };
    let r = ChangeGoal::run(&host, &Caller::default(), change(&p, "bounce_rate", to)).await;
    assert!(matches!(r, Err(Error::Invalid(_))), "its time is over");
}

/// The next action on a goal that nobody decided on.
async fn waiting(h: &Shop, p: &Project) -> Option<actions::Action> {
    let input = NextInput {
        project: p.id.clone(),
        state: None,
    };
    let next = actions::Next::run(h, &Caller::default(), input).await;
    let all = next.unwrap().actions;
    all.into_iter().find(|a| a.finding.kind == "goal")
}

#[tokio::test]
async fn a_missed_goal_is_a_next_action_until_it_is_decided() {
    let (h, p) = Shop::new();
    let mut g = goal("bounce_rate", Vec::new());
    g.deadline = day(-3);
    g.ended = Some(Ended {
        day: day(-3),
        value: Some(0.6),
        reached: Some(false),
        ..Ended::default()
    });
    let json = serde_json::to_string(&[g]).unwrap();
    h.meta().set_project_setting(&p.id, "goals", &json).unwrap();
    let me = Caller::default();
    let a = waiting(&h, &p).await.expect("missed, and nobody decided");
    assert!(a.finding.evidence[0].contains("on its last day"), "{a:?}");
    // Its value beside the one it started from, then its target (#1321).
    let [value, target] = a.finding.numbers.as_slice() else {
        panic!("a value and a target: {a:?}");
    };
    assert_eq!(value.number.value, 0.6);
    assert!(value.number.before.is_some() && value.tag.is_some());
    assert!(target.number.label.starts_with("Target by "), "{target:?}");
    let input = DismissInput {
        project: p.id.clone(),
        id: a.id.clone(),
        reason: "We chose another goal.".into(),
        seen: None,
    };
    actions::Dismiss::run(&h, &me, input).await.unwrap();
    assert!(waiting(&h, &p).await.is_none(), "it does not wait any more");
    // Not even once the 30 days of the dismissal are over.
    let read = h.meta().project_setting(&p.id, "actions").unwrap().unwrap();
    let mut kept: serde_json::Value = serde_json::from_str(&read).unwrap();
    kept[0]["dismissed"]["until"] = serde_json::json!(day(-60));
    h.meta()
        .set_project_setting(&p.id, "actions", &kept.to_string())
        .unwrap();
    assert!(waiting(&h, &p).await.is_none(), "it left for good");
}
