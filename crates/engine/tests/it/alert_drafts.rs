//! Drafts of alert rules and their replay (#1141, D-202): quiet weekends
//! are named by a silence rule without hours and not by one on weekdays,
//! a new app gets no invented value, and no draft opens or sends
//! anything.

use openlens_engine::commands::rules::{
    Dismiss, DraftsInput, GetDrafts, GetReplay, RemoveInput, ReplayInput,
};
use openlens_engine::commands::{Caller, Command, Error, Host};
use openlens_engine::rules::drafts::{Drafts, propose};
use openlens_engine::rules::replay::{self, replay};
use openlens_engine::rules::{Condition, Measure, Rule, State};
use openlens_meta::Project;
use serde_json::json;

use super::*;
use crate::alert_rules::{at, ev, set, store, tick};
use crate::maintenance::TestHost;

/// Four weeks of an app used day and night, but never at the weekend:
/// two events an hour from Monday 2 March 2026 to Monday 30 March.
fn office_weeks() -> Vec<Event> {
    use chrono::Datelike;
    let start = at("2026-03-02T00:10:00Z");
    (0..28 * 48)
        .map(|i| (i, start + Duration::minutes(30 * i64::from(i))))
        .filter(|(_, t)| t.weekday().num_days_from_monday() < 5)
        .map(|(i, t)| {
            let who = format!("u{}", i % 20);
            ev(i as usize, "$pageview", &who, t, "{}")
        })
        .collect()
}

const END: &str = "2026-03-30T00:00:00Z";

fn silence() -> Rule {
    Rule {
        condition: Condition::Nothing,
        window_minutes: 480,
        ..Rule::default()
    }
}

#[tokio::test]
async fn the_replay_of_silence_names_the_weekends_until_the_rule_leaves_them_out() {
    let (h, p) = TestHost::new();
    store(&h, &office_weeks());
    let r = replay(&h, &p, &silence(), chrono_tz::UTC, at(END)).await;
    assert!(r.read, "{:?}", r.note);
    assert_eq!((r.days, r.times), (28, 4), "{:?}", r.firings);
    for f in &r.firings {
        assert!(f.when.starts_with("Sat "), "{}", f.when);
    }
    // The latest first, and it still lasts.
    assert!(r.firings[0].when.contains("28 Mar"), "{:?}", r.firings[0]);
    assert!(r.firings[0].end.is_none());
    let weekdays = Rule {
        days: ["mon", "tue", "wed", "thu", "fri"]
            .map(String::from)
            .to_vec(),
        tz: Some("UTC".into()),
        ..silence()
    };
    let r = replay(&h, &p, &weekdays, chrono_tz::UTC, at(END)).await;
    assert!(r.read);
    assert_eq!(r.times, 0, "{:?}", r.firings);
    assert!(h.sent().is_empty());
}

fn draft<'a>(d: &'a Drafts, key: &str) -> &'a openlens_engine::rules::drafts::Draft {
    d.drafts.iter().find(|x| x.key == key).unwrap()
}

#[tokio::test]
async fn drafts_take_their_values_from_the_history_and_would_not_have_fired() {
    let (h, p) = TestHost::new();
    let mut evs = office_weeks();
    // One day, two people out of twenty met the same error.
    for (i, who) in ["u1", "u2"].iter().enumerate() {
        let t = at("2026-03-18T10:00:00Z");
        evs.push(ev(90_000 + i, "$error", who, t, r#"{"message":"boom"}"#));
    }
    store(&h, &evs);
    let d = propose(&h, &p, None, chrono_tz::UTC, at(END)).await;
    assert!(d.complete);
    assert_eq!(d.history_days, 28);
    let s = draft(&d, "silence");
    assert_eq!(s.rule.days, ["mon", "tue", "wed", "thu", "fri"]);
    assert_eq!(s.rule.state, State::Draft);
    assert!(s.rule.window_minutes <= 60, "{}", s.words);
    assert!(s.evidence.contains("Mon to Fri"), "{}", s.evidence);
    let e = draft(&d, "errors");
    assert_eq!(e.rule.value, Some(10.0), "{}", e.evidence);
    let n = draft(&d, "new-errors");
    assert_eq!(n.rule.value, Some(2.0), "{}", n.evidence);
    for x in &d.drafts {
        assert!(x.replay.read, "{}: {:?}", x.key, x.replay.note);
        assert_eq!(x.replay.times, 0, "{}: {:?}", x.key, x.replay.firings);
    }
}

fn map() -> openlens_featuremap::FeatureMap {
    openlens_featuremap::parse(
        "features:\n  - key: checkout\n    name: Checkout\n    entry: { routes: ['/checkout'] }\n    \
         success: order_paid\n    server: ['POST /api/orders']\n",
    )
    .map
    .unwrap()
}

#[tokio::test]
async fn a_new_app_gets_templates_and_no_value_and_no_draft_sends() {
    let (h, p) = TestHost::new();
    h.set_map(map());
    let now = Utc::now();
    store(
        &h,
        &[ev(1, "$pageview", "u1", now - Duration::hours(5), "{}")],
    );
    let d = propose(&h, &p, None, chrono_tz::UTC, now).await;
    assert_eq!(d.history_days, 0);
    let keys: Vec<&str> = d.drafts.iter().map(|x| x.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "silence",
            "errors",
            "new-errors",
            "route-post-api-orders",
            "success-checkout"
        ]
    );
    for x in &d.drafts {
        assert_eq!(x.rule.value, None, "{}", x.key);
        assert_ne!(x.rule.condition, Condition::Nothing, "{}", x.key);
        assert!(!x.replay.read, "{}", x.key);
        // Stored as they are, they stay drafts.
        let mut fields = serde_json::to_value(&x.rule).unwrap();
        fields["state"] = json!("active");
        let on = set(&h, &p, &x.key, fields.clone()).await;
        assert!(matches!(on, Err(Error::Invalid(m)) if m.contains("value")));
        fields["state"] = json!("draft");
        set(&h, &p, &x.key, fields).await.unwrap();
    }
    // One with a value that would fire at once, as a draft.
    let loud = json!({"state": "draft", "measure": "events", "condition": "below", "value": 1000});
    set(&h, &p, "loud", loud).await.unwrap();
    tick(&h, &p, now).await;
    assert!(h.sent().is_empty());
    assert!(h.meta().incidents(&p.id, 0).unwrap().is_empty());
}

async fn drafts(h: &TestHost, p: &Project, dismissed: bool) -> Drafts {
    let input = DraftsInput {
        project: p.id.clone(),
        dismissed,
        tz: None,
    };
    GetDrafts::run(h, &Caller::default(), input).await.unwrap()
}

#[tokio::test]
async fn a_dismissed_draft_stays_dismissed_until_it_is_asked_for() {
    let (h, p) = TestHost::new();
    let has = |d: &Drafts| d.drafts.iter().any(|x| x.key == "errors");
    assert!(has(&drafts(&h, &p, false).await));
    let input = RemoveInput {
        project: p.id.clone(),
        key: "errors".into(),
        reason: "not useful here".into(),
        by: "owner".into(),
    };
    let v = Dismiss::run(&h, &Caller::default(), input).await.unwrap();
    assert_eq!(v.state, State::Dismissed);
    assert!(!has(&drafts(&h, &p, false).await));
    let all = drafts(&h, &p, true).await;
    assert!(has(&all));
    let one = draft(&all, "errors");
    assert!(one.stored);
    assert_eq!(one.evidence, "not useful here");
    // A rule that runs is not a draft.
    set(&h, &p, "live", json!({"condition": "nothing"}))
        .await
        .unwrap();
    let input = RemoveInput {
        project: p.id.clone(),
        key: "live".into(),
        reason: "x".into(),
        ..RemoveInput::default()
    };
    let r = Dismiss::run(&h, &Caller::default(), input).await;
    assert!(matches!(r, Err(Error::Invalid(_))));
}

#[tokio::test]
async fn a_value_is_tried_on_the_history_which_is_bounded() {
    let (h, p) = TestHost::new();
    let now = Utc::now();
    let mut evs = vec![ev(0, "$pageview", "old", now - Duration::days(60), "{}")];
    for d in 0..40 {
        for i in 0..=(d % 4) {
            let t = now - Duration::hours(i64::from(d) * 24 + 5);
            let who = format!("u{i}");
            evs.push(ev(
                1000 + d as usize * 10 + i as usize,
                "$pageview",
                &who,
                t,
                "{}",
            ));
        }
    }
    store(&h, &evs);
    set(
        &h,
        &p,
        "people",
        json!({"measure": "active_users", "window_minutes": 1440, "value": 100}),
    )
    .await
    .unwrap();
    let tried = async |value: f64| {
        let input = ReplayInput {
            project: p.id.clone(),
            key: Some("people".into()),
            fields: json!({ "value": value }).as_object().cloned().unwrap(),
            tz: None,
        };
        GetReplay::run(&h, &Caller::default(), input).await.unwrap()
    };
    let none = tried(100.0).await;
    assert_eq!(none.replay.times, 0, "{:?}", none.replay);
    assert_eq!(none.replay.days, replay::DAYS, "never older than that");
    assert_eq!(none.replay.checked, 28);
    let some = tried(3.0).await;
    assert_eq!(some.replay.times, 7, "one day in four: {:?}", some.replay);
    assert!(some.text.contains("7 times over the last 28 days"));
    // Trying a value changes nothing.
    let stored = h.meta().alert_rules(&p.id).unwrap();
    assert!(stored[0].json.contains("100"));
    // The shortest window over four weeks stays within one read.
    let r = replay(
        &h,
        &p,
        &Rule {
            measure: Measure::Events,
            value: Some(0.0),
            window_minutes: 5,
            ..Rule::default()
        },
        chrono_tz::UTC,
        now,
    )
    .await;
    assert!(r.read, "{:?}", r.note);
    assert!(r.firings.len() <= replay::MAX_LISTED);
    assert_eq!(r.times, 28);
}

/// Targets that cannot be read are not none: the budget is still proposed,
/// and the draft says that nothing watches it now (#1277).
#[tokio::test]
async fn unreadable_targets_do_not_drop_the_budget_draft() {
    let (h, p) = TestHost::new();
    store(&h, &office_weeks());
    let budget = async || {
        let d = propose(&h, &p, Some("error-budget"), chrono_tz::UTC, at(END)).await;
        d.drafts.into_iter().next()
    };
    assert!(budget().await.is_none(), "no target, no draft");
    h.meta()
        .set_project_setting(&p.id, "uptime_targets", "{\"cut")
        .unwrap();
    let d = budget().await.unwrap();
    assert_eq!(d.evidence, openlens_engine::slo::TARGETS_UNREAD);
}

/// A draft left out because something could not be read is said.
#[tokio::test]
async fn drafts_are_not_complete_when_something_could_not_be_read() {
    let (mut h, p) = TestHost::new();
    store(&h, &office_weeks());
    let all = propose(&h, &p, None, chrono_tz::UTC, at(END)).await;
    assert!(all.complete && all.drafts.iter().any(|d| d.key == "errors"));
    // The hosts the app calls.
    h.fail_queries(&["$client_stats"]);
    assert!(
        !propose(&h, &p, None, chrono_tz::UTC, at(END))
            .await
            .complete
    );
    // The history of one draft.
    h.fail_queries(&["THEN session_id END) AS v"]);
    let some = propose(&h, &p, None, chrono_tz::UTC, at(END)).await;
    assert!(!some.complete);
    assert!(some.drafts.iter().all(|d| d.key != "errors"));
    assert!(some.drafts.iter().any(|d| d.key == "silence"));
}

/// A feature map that cannot be read may hold drafts.
#[tokio::test]
async fn drafts_are_not_complete_without_the_map() {
    let (h, p) = TestHost::new();
    store(&h, &office_weeks());
    h.lose_map();
    assert!(
        !propose(&h, &p, None, chrono_tz::UTC, at(END))
            .await
            .complete
    );
}
