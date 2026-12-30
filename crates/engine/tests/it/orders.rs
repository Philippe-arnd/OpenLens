//! Standing orders (#1090, D-234): an order switches a flag off on the
//! first pass after its rule fires, once, written down and announced;
//! never when it ended, was stopped, is used up, or when its condition
//! was not read. No token switches one on, and an undo gives back exactly
//! what the run took.

use chrono::DateTime;
use openlens_engine::commands::orders::{
    self, Reaction, Revoke, RevokeInput, Set, SetInput, State, Undo, UndoInput, pass,
};
use openlens_engine::commands::{Caller, Command, Host, approvals, flags, mood};
use openlens_engine::rules;
use openlens_meta::Project;
use serde_json::json;

use super::*;
use crate::alert_rules::set as set_rule;
use crate::maintenance::TestHost;

fn admin() -> Caller {
    Caller {
        admin: true,
        session: true,
        ..Caller::default()
    }
}

fn flag(h: &TestHost, p: &Project, key: &str, enabled: bool) {
    let f = serde_json::from_value(json!({
        "key": key, "enabled": enabled, "rollout": 50, "accounts": ["acme"]
    }))
    .unwrap();
    flags::save(h.meta(), &p.id, &f, None).unwrap();
}

fn is_on(h: &TestHost, p: &Project, key: &str) -> bool {
    flags::load(h.meta(), &p.id)
        .into_iter()
        .find(|f| f.key == key)
        .unwrap()
        .enabled
}

fn input(p: &Project, target: &str) -> SetInput {
    SetInput {
        project: p.id.clone(),
        rule: "silence".into(),
        reaction: Reaction::FlagOff,
        target: target.into(),
        days: 30,
        max_runs: 1,
        ..SetInput::default()
    }
}

/// A project with a rule that fires on silence and a flag that is on.
async fn shop() -> (TestHost, Project) {
    let (h, p) = TestHost::new();
    set_rule(&h, &p, "silence", json!({"condition": "nothing"}))
        .await
        .unwrap();
    flag(&h, &p, "editor", true);
    (h, p)
}

/// The rules, then the orders, as the server runs them at `t`. How many
/// orders acted.
async fn tick(h: &TestHost, p: &Project, t: DateTime<Utc>) -> usize {
    let seen = format!("{} 0", t.timestamp());
    h.meta()
        .set_project_setting(&p.id, "alert_rules_pass", &seen)
        .unwrap();
    rules::pass::run(h, p, t, None, true).await;
    pass::run(h, p, t).await
}

fn runs_audited(h: &TestHost) -> usize {
    let log = h.meta().audit_log(100).unwrap();
    log.iter().filter(|e| e.3 == "orders.run").count()
}

#[tokio::test]
async fn an_order_turns_the_flag_off_once_with_an_audit_entry_and_a_message() {
    let (h, p) = shop().await;
    let o = Set::run(&h, &admin(), input(&p, "editor")).await.unwrap();
    assert_eq!(o.state, State::On);
    assert!(
        o.words.contains("turn the flag `editor` off"),
        "{}",
        o.words
    );
    let t = Utc::now() + Duration::minutes(1);
    assert_eq!(tick(&h, &p, t).await, 1);
    assert!(!is_on(&h, &p, "editor"));
    assert_eq!(runs_audited(&h), 1);
    let said: Vec<_> = h
        .sent()
        .into_iter()
        .filter(|m| m.0.contains("OpenLens turned the flag `editor` off"))
        .collect();
    assert_eq!(said.len(), 1);
    assert!(said[0].1.contains("`silence` fired") && said[0].1.contains("/rules#orders"));
    // Someone switches it back on while the rule still fires: not again.
    flag(&h, &p, "editor", true);
    assert_eq!(tick(&h, &p, t + Duration::minutes(5)).await, 0);
    assert!(is_on(&h, &p, "editor"));
    assert_eq!(runs_audited(&h), 1);
    let v = orders::list(h.meta(), &p.id, t.timestamp()).unwrap();
    assert_eq!((v[0].state, v[0].runs.len()), (State::UsedUp, 1));
    assert!(!v[0].runs[0].can_undo, "someone changed the flag since");
}

#[tokio::test]
async fn an_order_with_several_runs_acts_once_per_incident() {
    let (h, p) = shop().await;
    let i = SetInput {
        max_runs: 3,
        ..input(&p, "editor")
    };
    Set::run(&h, &admin(), i).await.unwrap();
    let t = Utc::now() + Duration::minutes(1);
    assert_eq!(tick(&h, &p, t).await, 1);
    flag(&h, &p, "editor", true);
    let later = t + Duration::minutes(5);
    assert_eq!(tick(&h, &p, later).await, 0, "the same incident");
}

#[tokio::test]
async fn ended_stopped_or_late_orders_never_run() {
    let (h, p) = shop().await;
    Set::run(&h, &admin(), input(&p, "editor")).await.unwrap();
    assert_eq!(tick(&h, &p, Utc::now() + Duration::days(31)).await, 0);

    let (h2, p2) = shop().await;
    let o2 = Set::run(&h2, &admin(), input(&p2, "editor")).await.unwrap();
    let stop = RevokeInput {
        project: p2.id.clone(),
        id: o2.id,
    };
    let v = Revoke::run(&h2, &admin(), stop.clone()).await.unwrap();
    assert_eq!(v.state, State::Stopped);
    assert!(Revoke::run(&h2, &admin(), stop).await.is_err());
    assert_eq!(tick(&h2, &p2, Utc::now() + Duration::minutes(1)).await, 0);

    // The rule fired before the order was allowed: the next time only.
    let (h3, p3) = shop().await;
    rules::pass::run(&h3, &p3, Utc::now() - Duration::minutes(10), None, true).await;
    Set::run(&h3, &admin(), input(&p3, "editor")).await.unwrap();
    assert_eq!(tick(&h3, &p3, Utc::now() + Duration::minutes(1)).await, 0);

    for (h, p) in [(&h, &p), (&h2, &p2), (&h3, &p3)] {
        assert!(is_on(h, p, "editor"));
        assert_eq!(runs_audited(h), 0);
    }
}

#[tokio::test]
async fn a_condition_that_was_not_read_runs_nothing() {
    let (h, p) = shop().await;
    Set::run(&h, &admin(), input(&p, "editor")).await.unwrap();
    let t = Utc::now() + Duration::minutes(1);
    // The rule fires and its incident is open, but the pass of the orders
    // finds another check than its own.
    rules::pass::run(&h, &p, t, None, true).await;
    let later = t + Duration::minutes(5);
    assert_eq!(pass::run(&h, &p, later).await, 0, "a check of another pass");
    for check in [
        format!(r#"{{"at":{},"outcome":"not_read"}}"#, later.timestamp()),
        format!(r#"{{"at":{},"outcome":"small_sample"}}"#, later.timestamp()),
        "not json".to_owned(),
    ] {
        h.meta()
            .record_rule_checks(&p.id, &[("silence".to_owned(), check.clone())])
            .unwrap();
        assert_eq!(pass::run(&h, &p, later).await, 0, "{check}");
    }
    assert!(is_on(&h, &p, "editor"));
}

#[tokio::test]
async fn a_rule_changed_since_blocks_the_order() {
    let (h, p) = shop().await;
    Set::run(&h, &admin(), input(&p, "editor")).await.unwrap();
    set_rule(&h, &p, "silence", json!({"window_minutes": 5}))
        .await
        .unwrap();
    let t = Utc::now() + Duration::minutes(1);
    assert_eq!(tick(&h, &p, t).await, 0);
    let v = orders::list(h.meta(), &p.id, t.timestamp()).unwrap();
    assert_eq!(v[0].state, State::Blocked);
    assert!(v[0].why.as_ref().unwrap().contains("changed"));
    assert!(is_on(&h, &p, "editor"));
}

#[tokio::test]
async fn undo_gives_the_flag_back_as_it_was_and_stops_the_order() {
    let (h, p) = shop().await;
    let i = SetInput {
        max_runs: 5,
        ..input(&p, "editor")
    };
    Set::run(&h, &admin(), i).await.unwrap();
    let before = flags::load(h.meta(), &p.id);
    let t = Utc::now() + Duration::minutes(1);
    tick(&h, &p, t).await;
    let run = orders::list(h.meta(), &p.id, t.timestamp()).unwrap()[0].runs[0].clone();
    assert!(run.can_undo);
    let undo = UndoInput {
        project: p.id.clone(),
        run: run.id,
    };
    assert!(
        Undo::run(&h, &Caller::default(), undo.clone())
            .await
            .is_err()
    );
    let v = Undo::run(&h, &admin(), undo.clone()).await.unwrap();
    assert_eq!(v.state, State::Stopped);
    assert!(v.runs[0].undone_at.is_some());
    assert_eq!(flags::load(h.meta(), &p.id), before);
    assert!(Undo::run(&h, &admin(), undo).await.is_err(), "once");
}

#[tokio::test]
async fn the_mood_check_is_paused_too() {
    let (h, p) = shop().await;
    let on = mood::SetInput {
        project: p.id.clone(),
        on: true,
    };
    mood::Set::run(&h, &admin(), on).await.unwrap();
    let i = SetInput {
        reaction: Reaction::MoodPause,
        ..input(&p, "")
    };
    Set::run(&h, &admin(), i).await.unwrap();
    assert_eq!(tick(&h, &p, Utc::now() + Duration::minutes(1)).await, 1);
    assert!(!mood::is_on(h.meta(), &p.id));
}

#[tokio::test]
async fn no_token_switches_an_order_on_even_through_an_approval() {
    let (h, p) = shop().await;
    // The automation token: an admin of every project, without a session.
    let token = Caller {
        admin: true,
        user: Some("owner".into()),
        ..Caller::default()
    };
    assert!(Set::run(&h, &token, input(&p, "editor")).await.is_err());
    let file = approvals::RequestInput {
        project: p.id.clone(),
        command: "orders.set".into(),
        input: json!({"rule": "silence", "reaction": "flag_off", "target": "editor", "days": 7}),
        why: "the editor broke twice".into(),
        requested_by: "agent".into(),
    };
    let filed = approvals::File::run(&h, &token, file).await.unwrap();
    assert!(filed.request.description.contains("at most once"));
    let decide = approvals::DecideInput {
        project: p.id.clone(),
        id: filed.request.id,
        decision: approvals::Decision::Approve,
    };
    assert!(
        approvals::Decide::run(&h, &token, decide.clone())
            .await
            .is_err()
    );
    let now = Utc::now().timestamp();
    assert!(orders::list(h.meta(), &p.id, now).unwrap().is_empty());
    // The request still waits: a person signed in approves it.
    approvals::Decide::run(&h, &admin(), decide).await.unwrap();
    assert_eq!(orders::list(h.meta(), &p.id, now).unwrap().len(), 1);
}

#[tokio::test]
async fn an_order_is_bounded() {
    let (h, p) = shop().await;
    let base = input(&p, "editor");
    for (wrong, word) in [
        (
            SetInput {
                days: 91,
                ..base.clone()
            },
            "days",
        ),
        (
            SetInput {
                days: 0,
                ..base.clone()
            },
            "days",
        ),
        (
            SetInput {
                max_runs: 6,
                ..base.clone()
            },
            "max_runs",
        ),
        (
            SetInput {
                rule: "nope".into(),
                ..base.clone()
            },
            "alert rule",
        ),
        (
            SetInput {
                target: "nope".into(),
                ..base.clone()
            },
            "no flag",
        ),
        (
            SetInput {
                rule_seen: "old".into(),
                ..base.clone()
            },
            "changed",
        ),
    ] {
        let e = Set::run(&h, &admin(), wrong).await.unwrap_err();
        assert!(e.to_string().contains(word), "{e}");
    }
    for n in 0..orders::MAX_ACTIVE {
        let key = format!("f{n}");
        flag(&h, &p, &key, true);
        Set::run(&h, &admin(), input(&p, &key)).await.unwrap();
    }
    let e = Set::run(&h, &admin(), base).await.unwrap_err();
    assert!(e.to_string().contains("at most 20"), "{e}");
}
