//! The alerts of before the rules (#1143, D-204): an upgrade stops the
//! ones that judged, once, without a message, and leaves each one that was
//! on as a draft; facts keep alerting with no rule.

use openlens_engine::commands::alert_channels::Config;
use openlens_engine::commands::alerts::{self, Seen, Settings, track_at};
use openlens_engine::commands::rules::{Dismiss, RemoveInput};
use openlens_engine::commands::{Caller, Command, Host, jobs};
use openlens_engine::rules::{State, upgrade};
use openlens_meta::Project;
use openlens_meta::alert_channels::AlertChannel;
use openlens_meta::alert_rules::JUDGED_STOPPED;
use serde_json::json;

use super::*;
use crate::alert_rules::{ev, set, store, tick, view};
use crate::maintenance::TestHost;

/// An instance of before the rules.
fn before() -> (TestHost, Project) {
    let (h, p) = TestHost::new();
    h.meta().set_setting(JUDGED_STOPPED, "").unwrap();
    (h, p)
}

fn keys(h: &TestHost, p: &Project) -> Vec<String> {
    let mut out: Vec<String> = h
        .meta()
        .alert_rules(&p.id)
        .unwrap()
        .into_iter()
        .map(|r| r.key)
        .collect();
    out.sort();
    out
}

#[tokio::test]
async fn an_upgrade_makes_one_draft_per_alert_that_was_on_and_says_nothing() {
    let (h, p) = before();
    let m = h.meta();
    let now = Utc::now().timestamp();
    for (rule, cause) in [
        ("traffic", "no event for 40 min"),
        ("route:GET /a", "12% answered 5xx"),
        ("cert", "expires in 3 days"),
    ] {
        m.start_incident(&p.id, rule, now - 600, cause).unwrap();
    }
    let held = json!([
        ["shop has stopped", "b", "traffic", false],
        ["shop has a certificate about to expire", "b", "cert", false]
    ]);
    m.set_project_setting(&p.id, "alert_queue", &held.to_string())
        .unwrap();
    assert_eq!(upgrade::run(m, now).unwrap(), 7);
    let made = [
        "was-failing-hosts",
        "was-failing-requests",
        "was-failing-routes",
        "was-new-errors",
        "was-regressions",
        "was-slow-pages",
        "was-traffic-stopped",
    ];
    assert_eq!(keys(&h, &p), made);
    let v = view(&h, &p, "was-failing-routes").await;
    assert_eq!((v.state, v.rule.value), (State::Draft, Some(10.0)));
    assert_eq!(v.by, upgrade::AUTHOR);
    assert!(v.reason.contains("was on before the upgrade"));
    // Their incidents are closed with the reason; a fact stays open.
    let all = m.incidents(&p.id, 0).unwrap();
    for (rule, _, ended, cause, _) in &all {
        if rule == "cert" {
            assert!(ended.is_none());
        } else {
            assert_eq!(*ended, Some(now), "{rule}");
            assert!(cause.contains("closed by the upgrade"), "{cause}");
        }
    }
    let queue = m.project_setting(&p.id, "alert_queue").unwrap().unwrap();
    assert!(queue.contains("certificate") && !queue.contains("traffic"));
    // A second start does nothing, even after someone removed a draft.
    let gone = RemoveInput {
        project: p.id.clone(),
        key: "was-regressions".into(),
        reason: "not for us".into(),
        by: "owner".into(),
    };
    openlens_engine::commands::rules::Remove::run(&h, &Caller::default(), gone)
        .await
        .unwrap();
    assert_eq!(upgrade::run(m, now + 60).unwrap(), 0);
    assert_eq!(keys(&h, &p).len(), 6);
    // A start cut short before the end goes on without a duplicate.
    m.set_setting(JUDGED_STOPPED, "").unwrap();
    assert_eq!(upgrade::run(m, now + 120).unwrap(), 0);
    assert_eq!(keys(&h, &p).len(), 6);
    // A draft watches nothing.
    tick(&h, &p, Utc::now()).await;
    assert!(h.sent().is_empty(), "{:?}", h.sent());
}

#[tokio::test]
async fn an_alert_that_was_off_makes_no_draft_and_a_target_or_a_job_makes_its_own() {
    let (h, p) = before();
    let m = h.meta();
    let off = r#"{"traffic":false,"failing":false,"regressions":false,"cert":false}"#;
    m.set_project_setting(&p.id, "alerts", off).unwrap();
    let now = Utc::now().timestamp();
    openlens_engine::slo::set_target(m, &p.id, "production", Some(0.999)).unwrap();
    for slug in ["learned", "nightly"] {
        let input = jobs::CheckInInput {
            slug: slug.into(),
            expect_every: (slug == "nightly").then_some(86_400),
            ..jobs::CheckInInput::default()
        };
        jobs::record(m, &p.id, &input, now - 3600).unwrap();
        let missed = format!("job:{slug}:missed");
        m.start_incident(&p.id, &missed, now - 60, "late").unwrap();
    }
    upgrade::run(m, now).unwrap();
    assert_eq!(
        keys(&h, &p),
        ["was-budget-burning", "was-late-jobs", "was-slower-jobs"]
    );
    // Missing a declared schedule is still a fact.
    assert!(
        m.open_incident(&p.id, "job:nightly:missed")
            .unwrap()
            .is_some()
    );
    assert!(
        m.open_incident(&p.id, "job:learned:missed")
            .unwrap()
            .is_none()
    );
    // The other switches stay as they were.
    assert!(!Settings::load(m, &p.id).cert);
}

#[tokio::test]
async fn a_new_instance_or_project_gets_no_draft() {
    let (h, p) = TestHost::new();
    assert_eq!(upgrade::run(h.meta(), 1).unwrap(), 0);
    assert!(keys(&h, &p).is_empty());
    h.meta().set_setting(JUDGED_STOPPED, "").unwrap();
    upgrade::run(h.meta(), 1).unwrap();
    let new = h.meta().create_project("new", None).unwrap();
    assert_eq!(upgrade::run(h.meta(), 2).unwrap(), 0);
    assert!(keys(&h, &new).is_empty());
}

#[tokio::test]
async fn a_channel_that_took_a_stopped_alert_takes_the_rules() {
    let (h, p) = before();
    let m = h.meta();
    let add = |label: &str, rules: &str| {
        m.add_alert_channel(&AlertChannel {
            id: 0,
            project: p.id.clone(),
            kind: "ntfy".into(),
            target: format!("topic-{label}"),
            label: label.into(),
            created_at: 1,
            config: format!(r#"{{"routing":{{"rules":{rules}}}}}"#),
        })
        .unwrap()
    };
    let ops = add("ops", r#"["down","failing","traffic"]"#);
    let only_down = add("down", r#"["down"]"#);
    let every = add("every", "[]");
    upgrade::run(m, 1).unwrap();
    let rules = |id| {
        let c = m.alert_channel(id).unwrap().unwrap();
        Config::parse(&c.config).routing.rules
    };
    assert_eq!(rules(ops), ["down", "rules"]);
    assert_eq!(rules(only_down), ["down"]);
    assert!(rules(every).is_empty(), "it takes everything, as before");
}

#[tokio::test]
async fn the_drafts_to_review_go_as_each_one_is_decided_on() {
    let (h, p) = before();
    upgrade::run(h.meta(), Utc::now().timestamp()).unwrap();
    assert_eq!(upgrade::to_review(h.meta(), &p.id), 7);
    assert_eq!(alerts::status(h.meta(), &p.id).stopped_alerts, 7);
    set(&h, &p, "was-new-errors", json!({"state": "active"}))
        .await
        .unwrap();
    let no = RemoveInput {
        project: p.id.clone(),
        key: "was-slow-pages".into(),
        reason: "an internal tool".into(),
        by: "owner".into(),
    };
    Dismiss::run(&h, &Caller::default(), no).await.unwrap();
    assert_eq!(upgrade::to_review(h.meta(), &p.id), 5);
    // The one accepted works at once, with its former value.
    let now = Utc::now();
    let evs: Vec<Event> = ["u1", "u2"]
        .iter()
        .enumerate()
        .map(|(i, who)| {
            let t = now - Duration::minutes(5);
            ev(i, "$error", who, t, r#"{"message":"boom"}"#)
        })
        .collect();
    store(&h, &evs);
    tick(&h, &p, now).await;
    assert_eq!(h.sent().len(), 1, "{:?}", h.sent());
}

#[tokio::test]
async fn a_silent_app_with_no_rule_is_up_and_says_nothing_while_down_still_alerts() {
    let (h, p) = TestHost::new();
    let m = h.meta();
    let now = Utc::now();
    m.set_project_setting(&p.id, "app_url", "https://shop.example")
        .unwrap();
    m.record_check(&p.id, now.timestamp(), true, Some(200), Some(12), None)
        .unwrap();
    let last = now - Duration::hours(30);
    store(&h, &[ev(1, "$pageview", "u1", last, "{}")]);
    tick(&h, &p, now).await;
    let st = alerts::status_now(&h, &p.id).await;
    assert_eq!(st.state, "up");
    assert_eq!(st.last_event, Some(last.timestamp()));
    assert!(st.open.is_empty() && h.sent().is_empty());
    // The probe's answer is a fact.
    let down = Seen {
        rule: "down",
        failing: true,
        cause: "HTTP 503",
        wait: 0,
    };
    for k in 0..2 {
        track_at(&h, &p.id, &p.name, &down, now.timestamp() + 60 * k).await;
    }
    assert_eq!(h.sent().len(), 1, "{:?}", h.sent());
    assert_eq!(alerts::status(m, &p.id).state, "down");
}
