//! Alert rules (#1139, D-201): silence on the rule's own hours, a pause
//! that ends by itself, the history and its undo, samples under the
//! minimum, and what is read from the events, routes and hosts.

use chrono::DateTime;
use openlens_engine::commands::rules::{
    self, GetHistory, HistoryInput, ListInput, Pause, PauseInput, Remove, RemoveInput, Restore,
    RestoreInput, Set, SetInput,
};
use openlens_engine::commands::{Caller, Command, Error, Host};
use openlens_engine::rules::pass::{self, Outcome};
use openlens_engine::rules::{Condition, MAX_RULES, Rule, State};
use openlens_meta::Project;
use openlens_meta::alert_rules::NewChange;
use serde_json::json;

use super::*;
use crate::maintenance::TestHost;

pub(crate) fn at(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

/// One event of the project `shop`.
pub(crate) fn ev(n: usize, name: &str, who: &str, t: DateTime<Utc>, props: &str) -> Event {
    Event {
        uuid: format!("rule-{n}-{name}"),
        project: "shop".into(),
        event: name.into(),
        distinct_id: who.into(),
        session_id: Some(format!("s-{who}")),
        timestamp: t,
        received_at: t,
        url: None,
        path: Some("/".into()),
        feature: None,
        role: None,
        account: None,
        plan: None,
        environment: "production".into(),
        release: None,
        flags: None,
        properties: props.into(),
    }
}

pub(crate) fn store(h: &TestHost, evs: &[Event]) {
    let (mut w, _) = Writer::open(h.data_dir(), FlushPolicy::default()).unwrap();
    w.append(evs).unwrap();
    w.flush().unwrap();
}

pub(crate) async fn set(
    h: &TestHost,
    p: &Project,
    key: &str,
    fields: serde_json::Value,
) -> Result<rules::RuleView, Error> {
    let input = SetInput {
        project: p.id.clone(),
        key: key.into(),
        fields: fields.as_object().cloned().unwrap(),
        reason: "asked by the owner".into(),
        by: "agent".into(),
    };
    Set::run(h, &Caller::default(), input).await
}

/// One pass at `t`, OpenLens having run until then.
pub(crate) async fn tick(h: &TestHost, p: &Project, t: DateTime<Utc>) {
    let seen = format!("{} 0", t.timestamp());
    h.meta()
        .set_project_setting(&p.id, "alert_rules_pass", &seen)
        .unwrap();
    pass::run(h, p, t, None, true).await;
}

/// What a rule says of `evs` at `now`, on a host of its own.
pub(crate) async fn check_of(
    evs: Vec<Event>,
    fields: serde_json::Value,
    now: DateTime<Utc>,
) -> pass::Check {
    let (h, p) = TestHost::new();
    let evs: Vec<Event> = evs
        .into_iter()
        .map(|e| Event {
            project: "shop".into(),
            ..e
        })
        .collect();
    store(&h, &evs);
    set(&h, &p, "tested", fields).await.unwrap();
    tick(&h, &p, now).await;
    view(&h, &p, "tested").await.check.unwrap()
}

pub(crate) async fn view(h: &TestHost, p: &Project, key: &str) -> rules::RuleView {
    let input = ListInput {
        project: p.id.clone(),
    };
    let all = rules::List::run(h, &Caller::default(), input)
        .await
        .unwrap()
        .rules;
    all.into_iter().find(|r| r.key == key).unwrap()
}

fn office() -> serde_json::Value {
    json!({"measure": "events", "condition": "nothing", "window_minutes": 120,
        "days": ["mon", "tue", "wed", "thu", "fri"], "from_hour": 8, "to_hour": 19,
        "tz": "Europe/Paris"})
}

#[tokio::test]
async fn silence_opens_on_a_weekday_and_not_at_the_weekend() {
    let (h, p) = TestHost::new();
    set(&h, &p, "silence", office()).await.unwrap();
    // Friday 27 March 2026, 18:55 in Paris; the clocks change on Sunday.
    store(
        &h,
        &[ev(1, "$pageview", "u1", at("2026-03-27T17:55:00Z"), "{}")],
    );
    let open = || h.meta().open_incident(&p.id, "rule:silence").unwrap();
    for t in [
        "2026-03-28T10:00:00Z", // Saturday
        "2026-03-29T12:00:00Z", // Sunday
        "2026-03-30T05:30:00Z", // Monday, 7:30
        "2026-03-30T07:50:00Z", // Monday, 9:50: 1 h 55 of silence
    ] {
        tick(&h, &p, at(t)).await;
        assert!(open().is_none(), "{t}");
    }
    assert!(h.sent().is_empty());
    tick(&h, &p, at("2026-03-30T08:00:00Z")).await;
    assert!(open().is_some(), "two hours watched, from 8 to 10");
    let sent = h.sent();
    assert_eq!(sent.len(), 1, "announced at once, there is no wait");
    assert!(
        sent[0].0.contains("No event for 2 h, Mon to Fri, 8 to 19"),
        "{:?}",
        sent[0]
    );
    // Told once: no hourly reminder.
    tick(&h, &p, at("2026-03-30T11:00:00Z")).await;
    assert_eq!(h.sent().len(), 1);
    // An event at night, out of its hours, ends it.
    store(
        &h,
        &[ev(2, "$pageview", "u1", at("2026-03-30T20:00:00Z"), "{}")],
    );
    tick(&h, &p, at("2026-03-30T20:05:00Z")).await;
    assert!(open().is_none());
    assert_eq!(h.sent().len(), 2, "one message at the end");
}

#[tokio::test]
async fn a_paused_rule_sends_nothing_and_resumes_at_the_end() {
    let (h, p) = TestHost::new();
    set(&h, &p, "silence", json!({"condition": "nothing"}))
        .await
        .unwrap();
    let now = Utc::now();
    let input = PauseInput {
        project: p.id.clone(),
        key: "silence".into(),
        minutes: Some(60),
        reason: "migration".into(),
        by: "agent".into(),
        ..PauseInput::default()
    };
    let v = Pause::run(&h, &Caller::default(), input).await.unwrap();
    assert_eq!(v.state, State::Paused);
    tick(&h, &p, now + Duration::minutes(30)).await;
    assert!(h.sent().is_empty());
    assert!(view(&h, &p, "silence").await.check.is_none());
    tick(&h, &p, now + Duration::minutes(62)).await;
    assert_eq!(h.sent().len(), 1);
}

/// A pause that is over is still stored: making the rule urgent then does
/// not close its incident, which would be announced again.
#[tokio::test]
async fn a_change_after_a_pause_keeps_the_incident_open() {
    let (h, p) = TestHost::new();
    let now = Utc::now();
    let paused = Rule {
        state: State::Paused,
        condition: Condition::Nothing,
        paused_until: Some((now - Duration::minutes(5)).timestamp()),
        ..Rule::default()
    };
    let json = serde_json::to_string(&paused).unwrap();
    let new = NewChange {
        at: now.timestamp() - 3600,
        author: "agent",
        action: "pause",
        reason: "migration",
        before: None,
        after: Some(&json),
    };
    assert!(h.meta().change_alert_rule(&p.id, "silence", &new).unwrap());
    tick(&h, &p, now).await;
    assert_eq!(h.sent().len(), 1);
    set(&h, &p, "silence", json!({"urgent": true}))
        .await
        .unwrap();
    let open = h.meta().open_incident(&p.id, "rule:silence").unwrap();
    assert!(open.is_some());
    tick(&h, &p, now + Duration::minutes(5)).await;
    assert_eq!(h.sent().len(), 1, "{:?}", h.sent());
}

#[tokio::test]
async fn pausing_and_removing_close_the_incident_without_a_message() {
    let (h, p) = TestHost::new();
    set(&h, &p, "silence", json!({"condition": "nothing"}))
        .await
        .unwrap();
    let now = Utc::now();
    tick(&h, &p, now).await;
    assert_eq!(h.sent().len(), 1);
    let input = PauseInput {
        project: p.id.clone(),
        key: "silence".into(),
        reason: "known".into(),
        ..PauseInput::default()
    };
    Pause::run(&h, &Caller::default(), input).await.unwrap();
    assert!(
        h.meta()
            .open_incident(&p.id, "rule:silence")
            .unwrap()
            .is_none()
    );
    let cause = &h.meta().incidents(&p.id, 0).unwrap()[0].3;
    assert!(cause.contains("the rule was paused"), "{cause}");
    assert_eq!(h.sent().len(), 1, "no message says it is back");
}

#[tokio::test]
async fn a_change_keeps_who_when_why_and_the_value_before() {
    let (h, p) = TestHost::new();
    let caller = Caller::default();
    set(
        &h,
        &p,
        "errors",
        json!({"measure": "error_sessions", "value": 5, "min_sample": 50}),
    )
    .await
    .unwrap();
    let v = set(&h, &p, "errors", json!({"value": 8})).await.unwrap();
    assert_eq!((v.rule.value, v.rule.min_sample), (Some(8.0), 50));
    assert_eq!(
        (v.by.as_str(), v.reason.as_str()),
        ("agent", "asked by the owner")
    );
    let history = |key: Option<&str>| HistoryInput {
        project: p.id.clone(),
        key: key.map(Into::into),
    };
    let c = GetHistory::run(&h, &caller, history(Some("errors")))
        .await
        .unwrap();
    assert_eq!(c.len(), 2);
    assert_eq!(
        (c[0].action.as_str(), c[1].action.as_str()),
        ("change", "create")
    );
    assert_eq!(c[0].moved.len(), 1);
    assert_eq!(c[0].moved[0].field, "value");
    assert_eq!(c[0].moved[0].before, json!(5.0));
    assert!(c[0].at > 0);
    let undo = |change: Option<i64>| RestoreInput {
        project: p.id.clone(),
        key: "errors".into(),
        change,
        by: "owner".into(),
        ..RestoreInput::default()
    };
    let back = Restore::run(&h, &caller, undo(None))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(back.rule.value, Some(5.0));
    assert_eq!(back.by, "owner");
    // A removal is undone too, and undoing the creation removes it.
    let input = RemoveInput {
        project: p.id.clone(),
        key: "errors".into(),
        reason: "noise".into(),
        by: "agent".into(),
    };
    Remove::run(&h, &caller, input).await.unwrap();
    assert!(h.meta().alert_rules(&p.id).unwrap().is_empty());
    let back = Restore::run(&h, &caller, undo(None))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(back.rule.value, Some(5.0));
    assert!(
        Restore::run(&h, &caller, undo(Some(c[1].id)))
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn a_change_without_a_reason_or_over_the_cap_is_refused() {
    let (h, p) = TestHost::new();
    let input = SetInput {
        project: p.id.clone(),
        key: "silence".into(),
        fields: json!({"condition": "nothing"})
            .as_object()
            .cloned()
            .unwrap(),
        ..SetInput::default()
    };
    let r = Set::run(&h, &Caller::default(), input).await;
    assert!(matches!(r, Err(Error::Invalid(m)) if m.contains("reason")));
    for i in 0..MAX_RULES {
        set(&h, &p, &format!("r{i}"), json!({"condition": "nothing"}))
            .await
            .unwrap();
    }
    let r = set(&h, &p, "one-more", json!({"condition": "nothing"})).await;
    assert!(matches!(r, Err(Error::Invalid(m)) if m.contains("at most")));
    // A rule there is can still change.
    set(&h, &p, "r0", json!({"window_minutes": 30}))
        .await
        .unwrap();
}

#[tokio::test]
async fn the_figures_come_from_production_and_say_when_the_sample_is_small() {
    let (h, p) = TestHost::new();
    let now = Utc::now();
    let t = now - Duration::minutes(20);
    let mut evs = Vec::new();
    for i in 0..10 {
        let who = format!("u{i}");
        evs.push(ev(i, "$pageview", &who, t, "{}"));
        if i < 4 {
            evs.push(ev(
                i,
                "$error",
                &who,
                t,
                r#"{"$message":"boom","$source":"/app.js:1:2"}"#,
            ));
        }
        if i < 3 {
            evs.push(ev(
                i,
                "$vital",
                &who,
                t,
                r#"{"$name":"LCP","$value":4000,"$rating":"poor"}"#,
            ));
        }
    }
    let mut other = ev(99, "$error", "x", t, r#"{"message":"boom"}"#);
    other.environment = "staging".into();
    evs.push(other);
    store(&h, &evs);
    for (key, fields) in [
        (
            "sessions",
            json!({"measure": "error_sessions", "value": 30}),
        ),
        (
            "too-few",
            json!({"measure": "error_sessions", "value": 30, "min_sample": 50}),
        ),
        ("people", json!({"measure": "failed_requests", "value": 3})),
        ("quiet", json!({"measure": "failed_requests", "value": 4})),
        (
            "users",
            json!({"measure": "active_users", "condition": "below", "value": 11}),
        ),
        (
            "lcp",
            json!({"measure": "web_vital", "subject": "lcp", "value": 2500}),
        ),
        ("new", json!({"measure": "new_error", "value": 2})),
        (
            "checkout",
            json!({"measure": "success_event", "subject": "checkout", "condition": "nothing"}),
        ),
    ] {
        set(&h, &p, key, fields).await.unwrap();
    }
    tick(&h, &p, now).await;
    let outcome = async |key: &str| view(&h, &p, key).await.check.unwrap().outcome;
    let c = view(&h, &p, "sessions").await.check.unwrap();
    assert_eq!(
        (c.outcome, c.value, c.sample),
        (Outcome::Firing, Some(40.0), 10)
    );
    assert_eq!(outcome("too-few").await, Outcome::SmallSample);
    assert!(!view(&h, &p, "too-few").await.firing);
    assert_eq!(outcome("people").await, Outcome::Firing);
    assert_eq!(outcome("quiet").await, Outcome::Ok);
    assert_eq!(outcome("users").await, Outcome::Firing);
    assert_eq!(outcome("lcp").await, Outcome::Firing);
    assert_eq!(outcome("new").await, Outcome::Firing);
    assert_eq!(outcome("checkout").await, Outcome::NoData, "not in the map");
    let news = || {
        h.sent()
            .iter()
            .filter(|s| s.0.contains("a new error"))
            .count()
    };
    assert_eq!(news(), 1);
    tick(&h, &p, now + Duration::minutes(5)).await;
    assert_eq!(news(), 1, "a new error is told once");
}

/// Many new errors at once: a few messages, one of them with the count of
/// the others, and none of them told again.
#[tokio::test]
async fn many_new_errors_at_once_make_a_few_messages() {
    let (h, p) = TestHost::new();
    let now = Utc::now();
    let t = now - Duration::minutes(20);
    let groups = 12;
    let mut evs = Vec::new();
    for g in 0..groups {
        for u in 0..3 {
            let props = format!(
                r#"{{"$message":"boom {}","$source":"/app.js:1:2"}}"#,
                "x".repeat(g + 1)
            );
            evs.push(ev(g * 10 + u, "$error", &format!("u{u}"), t, &props));
        }
    }
    store(&h, &evs);
    set(&h, &p, "new", json!({"measure": "new_error", "value": 2}))
        .await
        .unwrap();
    tick(&h, &p, now).await;
    let sent = h.sent();
    let alone = sent.iter().filter(|s| s.0.contains("a new error")).count();
    assert!(alone > 0 && alone < groups, "{sent:?}");
    assert_eq!(sent.len(), alone + 1);
    let rest = format!("and {} more new errors", groups - alone);
    assert!(sent[alone].0.contains(&rest), "{sent:?}");
    tick(&h, &p, now + Duration::minutes(5)).await;
    assert_eq!(h.sent().len(), alone + 1, "none is told again");
}

#[tokio::test]
async fn routes_and_hosts_are_read_from_their_statistics() {
    let (h, p) = TestHost::new();
    let now = Utc::now();
    let mut evs = Vec::new();
    let mut n = 0;
    let mut point = |name: &str, target: (&str, &str), status: i64, count: i64| {
        n += 1;
        let mut buckets = vec![0; openlens_engine::routes::BUCKETS];
        buckets[3] = count;
        let mut props = json!({"http.request.method": "GET", "http.response.status_code": status,
            "count": count, "sum": 1.0, "min": 0.03, "max": 0.05, "bucket_counts": buckets});
        props[target.0] = target.1.into();
        let mut e = ev(
            n,
            name,
            "$server",
            now - Duration::minutes(30),
            &props.to_string(),
        );
        e.session_id = None;
        evs.push(e);
    };
    point("$request_stats", ("http.route", "/orders"), 200, 80);
    point("$request_stats", ("http.route", "/orders"), 500, 20);
    point("$request_stats", ("http.route", "/health"), 200, 500);
    point(
        "$client_stats",
        ("server.address", "api.pay.example"),
        503,
        9,
    );
    point(
        "$client_stats",
        ("server.address", "api.pay.example"),
        200,
        1,
    );
    store(&h, &evs);
    for (key, fields) in [
        (
            "orders",
            json!({"measure": "route_5xx", "subject": "GET /orders", "value": 10}),
        ),
        (
            "any",
            json!({"measure": "route_5xx", "value": 10, "min_sample": 50}),
        ),
        (
            "gone",
            json!({"measure": "route_requests", "subject": "GET /gone", "condition": "nothing"}),
        ),
        (
            "alive",
            json!({"measure": "route_requests", "subject": "GET /health", "condition": "nothing"}),
        ),
        (
            "pay",
            json!({"measure": "dependency_failures", "value": 50}),
        ),
    ] {
        set(&h, &p, key, fields).await.unwrap();
    }
    tick(&h, &p, now).await;
    let mut got = Vec::new();
    for key in ["orders", "any", "gone", "alive", "pay"] {
        let c = view(&h, &p, key).await.check.unwrap();
        got.push((key, c.outcome, c.value));
    }
    assert_eq!(
        got,
        [
            ("orders", Outcome::Firing, Some(20.0)),
            ("any", Outcome::Firing, Some(20.0)),
            ("gone", Outcome::Firing, Some(0.0)),
            ("alive", Outcome::Ok, Some(500.0)),
            ("pay", Outcome::Firing, Some(90.0)),
        ]
    );
    // A silence is measured from the last statistics of the route.
    let alive = view(&h, &p, "alive").await.gauge.unwrap();
    assert!(alive.value_at < alive.limit_at, "{alive:?}");
    let gone = view(&h, &p, "gone").await.gauge.unwrap();
    assert!(gone.value_at > gone.limit_at, "{gone:?}");
    let any = view(&h, &p, "any").await.check.unwrap();
    assert!(any.text.contains("GET /orders"), "{}", any.text);
}

#[tokio::test]
async fn openlens_stopped_is_not_silence() {
    let (h, p) = TestHost::new();
    set(&h, &p, "silence", json!({"condition": "nothing"}))
        .await
        .unwrap();
    let now = Utc::now();
    let long_ago = format!("{} 0", (now - Duration::hours(5)).timestamp());
    h.meta()
        .set_project_setting(&p.id, "alert_rules_pass", &long_ago)
        .unwrap();
    pass::run(&h, &p, now, None, false).await;
    assert!(h.sent().is_empty());
    let check = view(&h, &p, "silence").await.check.unwrap();
    assert_eq!(check.outcome, Outcome::NotHeard);
    // The server without a network, the same (#1162).
    tick(&h, &p, now).await;
    assert_eq!(h.sent().len(), 1);
}

#[tokio::test]
async fn a_wait_and_planned_maintenance_hold_the_message() {
    let (h, p) = TestHost::new();
    let fields = json!({"condition": "nothing", "wait_minutes": 10});
    set(&h, &p, "silence", fields).await.unwrap();
    let now = Utc::now();
    tick(&h, &p, now).await;
    tick(&h, &p, now + Duration::minutes(5)).await;
    assert!(h.sent().is_empty(), "opened, not announced yet");
    tick(&h, &p, now + Duration::minutes(10)).await;
    assert_eq!(h.sent().len(), 1);

    let (h, p) = TestHost::new();
    set(&h, &p, "silence", json!({"condition": "nothing"}))
        .await
        .unwrap();
    let window = openlens_engine::commands::maintenance::ScheduleInput {
        project: p.id.clone(),
        minutes: Some(30),
        text: "Database".into(),
        ..Default::default()
    };
    openlens_engine::commands::maintenance::Schedule::run(&h, &Caller::default(), window)
        .await
        .unwrap();
    tick(&h, &p, Utc::now() + Duration::minutes(1)).await;
    assert!(h.sent().is_empty(), "a planned outage is not announced");
}

#[tokio::test]
async fn a_null_state_never_turns_a_rule_into_a_draft() {
    let (h, p) = TestHost::new();
    let fields = json!({"condition": "nothing", "window_minutes": 60});
    let made = set(&h, &p, "silence", fields).await.unwrap();
    assert_eq!(made.rule.state, State::Active);
    let every_field = json!({"state": null, "window_minutes": 120});
    let r = set(&h, &p, "silence", every_field.clone()).await;
    assert!(matches!(r, Err(Error::Invalid(_))), "{r:?}");
    let kept = view(&h, &p, "silence").await.rule;
    assert_eq!((kept.state, kept.window_minutes), (State::Active, 60));
    assert!(set(&h, &p, "new", every_field).await.is_err());
}

/// The requests of `n` routes `/<name>-<i>`, `mins` minutes before `now`.
fn routes_at(
    name: &str,
    n: usize,
    (status, count): (i64, i64),
    now: DateTime<Utc>,
    mins: i64,
) -> Vec<Event> {
    (0..n)
        .map(|i| {
            let mut buckets = vec![0; openlens_engine::routes::BUCKETS];
            buckets[3] = count;
            let props = json!({"http.request.method": "GET", "http.route": format!("/{name}-{i}"),
                "http.response.status_code": status, "count": count, "sum": 1.0, "min": 0.03,
                "max": 0.05, "bucket_counts": buckets});
            let t = now - Duration::minutes(mins);
            let mut e = ev(i, "$request_stats", "$server", t, &props.to_string());
            e.uuid = format!("{name}-{i}-{mins}");
            e.session_id = None;
            e
        })
        .collect()
}

/// A rule on any route sees the worst one, even when it has the fewest
/// requests and all the windows together are too much for one read. When
/// its own window is too much, it is not read.
#[tokio::test]
async fn a_cut_read_of_the_routes_never_misses_the_worst_one_in_silence() {
    let (mut h, p) = TestHost::new();
    h.limit_rows(8);
    let now = Utc::now();
    let mut evs = Vec::new();
    for mins in [20, 50] {
        evs.extend(routes_at("good", 5, (200, 100), now, mins));
        evs.extend(routes_at("bad", 1, (500, 1), now, mins));
    }
    store(&h, &evs);
    for (key, window) in [("hour", 60), ("half", 30)] {
        let rule = json!({"measure": "route_5xx", "value": 50, "window_minutes": window});
        set(&h, &p, key, rule).await.unwrap();
    }
    tick(&h, &p, now).await;
    for key in ["hour", "half"] {
        let c = view(&h, &p, key).await.check.unwrap();
        assert_eq!(
            (c.outcome, c.value),
            (Outcome::Firing, Some(100.0)),
            "{key}"
        );
    }
    store(&h, &routes_at("more", 6, (200, 100), now, 20));
    tick(&h, &p, now + Duration::minutes(1)).await;
    let c = view(&h, &p, "hour").await.check.unwrap();
    assert_eq!(c.outcome, Outcome::NotRead);
    assert!(c.text.contains("too many routes"), "{}", c.text);
}

/// The gauge of a rule on silence, and of one on new errors, as the pass
/// leaves them.
#[tokio::test]
async fn a_rule_says_how_close_it_is_to_its_limit() {
    let (h, p) = TestHost::new();
    let now = Utc::now();
    set(
        &h,
        &p,
        "silence",
        json!({"measure": "events", "condition": "nothing"}),
    )
    .await
    .unwrap();
    set(&h, &p, "new", json!({"measure": "new_error", "value": 2}))
        .await
        .unwrap();
    let before = view(&h, &p, "silence").await;
    assert!(before.gauge.is_none() && before.no_gauge.is_some());

    let boom = r#"{"$message":"boom","$source":"/app.js:1:2"}"#;
    store(
        &h,
        &[
            ev(1, "$pageview", "u1", now - Duration::minutes(50), "{}"),
            ev(2, "$error", "u1", now - Duration::minutes(30), boom),
        ],
    );
    tick(&h, &p, now).await;
    let silence = view(&h, &p, "silence").await;
    assert!(silence.no_gauge.is_none());
    let g = silence.gauge.unwrap();
    // 30 minutes of 60: since the last event, not the first.
    assert_eq!((g.value.as_str(), g.limit.as_str()), ("30 min", "1 h"));
    assert!((g.value_at * 2.0 - g.limit_at).abs() < 0.01, "{g:?}");
    // One person met it, and the rule asks for more than two.
    let new = view(&h, &p, "new").await;
    assert_eq!(new.check.unwrap().outcome, Outcome::Ok);
    let g = new.gauge.unwrap();
    assert!(g.value_at > 0.0 && g.value_at < g.limit_at, "{g:?}");
}
