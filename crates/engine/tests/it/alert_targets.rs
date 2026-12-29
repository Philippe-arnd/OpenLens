//! A feature's quality targets as rules and in the weekly digest (#1112,
//! D-205): each target gives a draft with the owner's own bar, an accepted
//! one alerts once and closes when the feature meets it again, and a
//! sample that is too small says nothing. A session still open counts for no
//! task yet (D-252).

use chrono::DateTime;
use openlens_engine::Digest;
use openlens_engine::commands::features::{Health, HealthInput};
use openlens_engine::commands::{Caller, Command, Host};
use openlens_engine::digest_week::add_week;
use openlens_engine::rules::drafts::propose;
use openlens_engine::rules::features::below;
use openlens_engine::rules::pass::Outcome;
use openlens_engine::rules::replay::replay;
use openlens_engine::rules::{Condition, Measure, Rule, State};
use openlens_featuremap::FeatureMap;
use serde_json::json;

use super::*;
use crate::alert_rules::{ev, set, store, tick, view};
use crate::maintenance::TestHost;

fn map() -> FeatureMap {
    parse(
        "features:\n  - key: checkout\n    name: Checkout\n    entry: { routes: ['/checkout'] }\n    \
         success: order_paid\n    \
         targets: { completion: 0.8, error_free_sessions: 0.95, lcp_p75_ms: 2500, inp_p75_ms: 200, rating: 4 }\n  \
         - key: search\n    name: Search\n    entry: { routes: ['/search'] }\n    success: found\n    \
         targets: { completion: 0.9 }\n",
    )
    .map
    .unwrap()
}

/// Ten sessions of the checkout at `t`: when `bad`, six are paid, three
/// meet an error on its page, which shows in 3 s, and it is rated 3.
/// Three sessions search and find nothing.
pub(crate) fn sessions(t: DateTime<Utc>, bad: bool) -> Vec<Event> {
    let mut out = Vec::new();
    let mut add = |n: usize, name: &str, path: &str, props: &str| {
        let mut e = ev(n, name, &format!("u{n}"), t, props);
        e.uuid = format!("{}-{n}-{name}", t.timestamp());
        e.session_id = Some(format!("s-{}-{n}", t.timestamp()));
        e.path = Some(path.into());
        out.push(e);
    };
    for n in 0..10 {
        add(n, "$pageview", "/checkout", "{}");
        if !bad || n < 6 {
            add(n, "order_paid", "/checkout", "{}");
        }
        if bad && n < 3 {
            add(n, "$error", "/checkout", r#"{"$message":"boom"}"#);
        }
        // An error elsewhere is not the feature's.
        if n == 9 {
            add(n, "$error", "/", r#"{"$message":"elsewhere"}"#);
        }
        let ms = if bad { 3000 } else { 1000 };
        let lcp = format!(r#"{{"$name":"LCP","$value":{ms},"$rating":"good"}}"#);
        add(n, "$vital", "/checkout", &lcp);
        if n < 5 {
            let r = if bad { 3 } else { 5 };
            let said = format!(r#"{{"$about":"checkout","$rating":{r}}}"#);
            add(n, "$feedback", "/", &said);
        }
    }
    for n in 20..23 {
        add(n, "$pageview", "/search", "{}");
    }
    out
}

#[tokio::test]
async fn a_missed_target_is_named_with_its_value_and_its_sample() {
    let (h, p) = TestHost::new();
    let now = Utc::now();
    store(&h, &sessions(now - Duration::days(1), true));
    let got = below(h.query(), &p.id, &map(), now).await;
    let said: Vec<(&str, String)> = got
        .iter()
        .map(|b| (b.feature.as_str(), b.words()))
        .collect();
    assert_eq!(said.len(), 5, "{said:?}");
    assert!(said[..4].iter().all(|s| s.0 == "checkout"), "{said:?}");
    // Three sessions are few, and the line says so.
    assert_eq!(
        (said[4].0, said[4].1.as_str()),
        ("search", "Task completion 0%, target 90% (3 sessions)")
    );
    assert_eq!(said[0].1, "Task completion 60%, target 80% (10 sessions)");
    assert_eq!(
        said[1].1,
        "Sessions without an error 70%, target 95% (10 sessions)"
    );
    assert_eq!((got[2].measure, got[2].value), ("lcp_p75_ms", 3000.0));
    assert_eq!(got[2].page.as_deref(), Some("/checkout"));
    assert_eq!(
        (got[3].measure, got[3].value, got[3].sample),
        ("rating", 3.0, 5)
    );

    // The digest shows the same, and nothing without targets.
    let mut d = Digest::default();
    add_week(&h, &p.id, &mut d).await;
    assert!(d.below_target.is_empty(), "no map, no target");
    let none = openlens_engine::digest_markdown("Shop", "https://x", &d);
    assert!(!none.contains("Below target"));
    h.set_map(map());
    add_week(&h, &p.id, &mut d).await;
    assert_eq!(d.below_target, got);
    let md = openlens_engine::digest_markdown("Shop", "https://x", &d);
    assert!(
        md.contains("## Below target\n\n- **Checkout:** Task completion 60%, target 80%"),
        "{md}"
    );
}

/// Every order has its own address: the ten together are the page judged,
/// not one measurement of one order.
#[tokio::test]
async fn a_page_with_an_id_in_its_address_is_judged_on_all_its_visits() {
    let map = parse(
        "features:\n  - key: orders\n    name: Orders\n    entry: { routes: ['/orders/:id'] }\n    \
         targets: { error_free_sessions: 0.95, lcp_p75_ms: 2500 }\n",
    )
    .map
    .unwrap();
    let (h, p) = TestHost::new();
    let now = Utc::now();
    let mut evs = sessions(now - Duration::days(1), true);
    for e in &mut evs {
        if e.path.as_deref() == Some("/checkout") {
            let order = e.distinct_id.replace('u', "/orders/");
            e.path = Some(order);
        }
    }
    store(&h, &evs);
    let got = below(h.query(), &p.id, &map, now).await;
    let said: Vec<_> = got
        .iter()
        .map(|b| (b.measure, b.sample, b.page.as_deref()))
        .collect();
    assert_eq!(
        said,
        [
            ("error_free_sessions", 10, None),
            ("lcp_p75_ms", 10, Some("/orders/:id"))
        ]
    );
}

#[tokio::test]
async fn a_target_is_a_draft_then_a_rule_that_opens_once_and_closes_on_recovery() {
    let (h, p) = TestHost::new();
    h.set_map(map());
    let now = Utc::now();
    let mut evs = sessions(now - Duration::days(10), true);
    evs.extend(sessions(now - Duration::days(2), false));
    store(&h, &evs);
    let d = propose(&h, &p, None, chrono_tz::UTC, now).await;
    let drafts: Vec<_> = d
        .drafts
        .iter()
        .filter(|x| x.key.starts_with("target-"))
        .collect();
    assert_eq!(drafts.len(), 6, "{drafts:?}");
    let c = drafts[0];
    assert_eq!(c.key, "target-completion-checkout");
    assert_eq!((c.rule.value, c.rule.min_sample), (Some(80.0), 10));
    assert_eq!(c.words, "Task completion of checkout below 80% over 7 days");
    assert!(
        c.evidence.contains("sets this target: 80%"),
        "{}",
        c.evidence
    );
    assert!(
        c.evidence.contains("100%, of 10 sessions"),
        "{}",
        c.evidence
    );
    assert!(c.replay.read, "{:?}", c.replay.note);

    // Without an accepted rule, a miss opens nothing.
    let then = now - Duration::days(9);
    tick(&h, &p, then).await;
    assert!(h.meta().incidents(&p.id, 0).unwrap().is_empty());

    for x in &drafts {
        let mut fields = serde_json::to_value(&x.rule).unwrap();
        fields["state"] = json!("active");
        set(&h, &p, &x.key, fields).await.unwrap();
    }
    tick(&h, &p, then).await;
    tick(&h, &p, then + Duration::hours(1)).await;
    let sent = h.sent();
    assert_eq!(sent.len(), 4, "once each: {sent:?}");
    assert!(
        sent.iter()
            .any(|m| m.0.contains("60%, of 10") || m.1.contains("60%, of 10")),
        "{sent:?}"
    );
    // Three sessions are under the rule's own minimum, and inp has none.
    let search = view(&h, &p, "target-completion-search").await;
    assert_eq!(search.check.unwrap().outcome, Outcome::SmallSample);
    let inp = view(&h, &p, "target-inp-p75-ms-checkout").await;
    assert_eq!(inp.check.unwrap().outcome, Outcome::NoData);

    // It meets its targets again: each incident closes.
    tick(&h, &p, now - Duration::days(1)).await;
    let open = h
        .meta()
        .incidents(&p.id, 0)
        .unwrap()
        .into_iter()
        .filter(|i| i.2.is_none())
        .count();
    assert_eq!(open, 0);
}

/// A history that cannot be read is not a week without a measure.
#[tokio::test]
async fn a_target_whose_history_cannot_be_read_says_so() {
    let (mut h, p) = TestHost::new();
    h.set_map(map());
    let now = Utc::now();
    store(&h, &sessions(now - Duration::days(2), true));
    h.fail_queries(&["AS part"]);
    let key = "target-completion-checkout";
    let d = propose(&h, &p, Some(key), chrono_tz::UTC, now).await;
    let told = &d.drafts[0].evidence;
    assert!(told.contains("could not be read"), "{told}");
    assert!(!told.contains("Not measured"), "{told}");
}

/// A map that cannot be read for a moment says nothing of the feature: the
/// incident stays open, and is not announced again after it.
#[tokio::test]
async fn an_unread_map_does_not_end_the_incident_of_a_feature() {
    let (h, p) = TestHost::new();
    h.set_map(map());
    let now = Utc::now();
    store(&h, &sessions(now - Duration::days(2), true));
    let rule = json!({"measure": "completion", "subject": "checkout", "condition": "below",
        "value": 80, "window_minutes": 10080});
    set(&h, &p, "paid", rule).await.unwrap();
    tick(&h, &p, now).await;
    assert_eq!(h.sent().len(), 1);
    h.lose_map();
    tick(&h, &p, now + Duration::minutes(5)).await;
    let check = view(&h, &p, "paid").await.check.unwrap();
    assert_eq!(check.outcome, Outcome::NotRead);
    assert!(
        h.meta()
            .open_incident(&p.id, "rule:paid")
            .unwrap()
            .is_some()
    );
    h.set_map(map());
    tick(&h, &p, now + Duration::minutes(10)).await;
    assert_eq!(h.sent().len(), 1, "{:?}", h.sent());
}

/// Four sessions on the checkout since 40 minutes, their last event 5
/// minutes before `now`, with nothing paid yet.
fn still_open(now: DateTime<Utc>) -> Vec<Event> {
    let mut out = Vec::new();
    for n in 30..34 {
        for mins in [40, 5] {
            let t = now - Duration::minutes(mins);
            let mut e = ev(n, "$pageview", &format!("u{n}"), t, "{}");
            e.uuid = format!("open-{n}-{mins}");
            e.session_id = Some(format!("open-{n}"));
            e.path = Some("/checkout".into());
            out.push(e);
        }
    }
    out
}

#[tokio::test]
async fn an_open_session_is_left_out_of_a_features_completion_everywhere() {
    let (h, p) = TestHost::new();
    h.set_map(map());
    let now = Utc::now();
    let mut evs = sessions(now - Duration::hours(2), true);
    evs.extend(still_open(now));
    store(&h, &evs);

    let input = HealthInput {
        project: p.id.clone(),
        key: "checkout".into(),
        environment: None,
    };
    let health = Health::run(&h, &Caller::default(), input).await.unwrap();
    let done = health.measures.completion.unwrap();
    assert_eq!((done.sessions, done.completed), (10, 6));
    let errors = health.measures.errors;
    assert_eq!(errors.sessions, 14, "the errors keep every session");

    let missed = below(h.query(), &p.id, &map(), now).await;
    assert_eq!(
        missed[0].words(),
        "Task completion 60%, target 80% (10 sessions)"
    );

    let fields = json!({"measure": "completion", "subject": "checkout",
        "condition": "below", "value": 80, "window_minutes": 10080});
    set(&h, &p, "paid", fields).await.unwrap();
    tick(&h, &p, now).await;
    let c = view(&h, &p, "paid").await.check.unwrap();
    assert_eq!((c.value, c.sample), (Some(60.0), 10), "{c:?}");
}

/// A window shorter than the 30 minutes a session needs to be over is read
/// 30 minutes late, live and in the replay.
#[tokio::test]
async fn a_short_window_on_completion_judges_the_one_that_ended_30_minutes_ago() {
    let (h, p) = TestHost::new();
    h.set_map(map());
    let now = Utc::now();
    let mut evs = sessions(now - Duration::minutes(40), true);
    evs.extend(still_open(now));
    store(&h, &evs);
    let fields = json!({"measure": "completion", "subject": "checkout",
        "condition": "below", "value": 80, "window_minutes": 15});
    set(&h, &p, "paid", fields).await.unwrap();
    tick(&h, &p, now).await;
    let c = view(&h, &p, "paid").await.check.unwrap();
    assert_eq!((c.value, c.sample), (Some(60.0), 10), "{c:?}");
    assert_eq!(c.outcome, Outcome::Firing);

    let rule = |value: f64| Rule {
        state: State::Active,
        measure: Measure::Completion,
        subject: Some("checkout".into()),
        condition: Condition::Below,
        value: Some(value),
        window_minutes: 15,
        ..Rule::default()
    };
    // 6 of 10 are not below 60%; with the open ones, 6 of 14 would be.
    for (value, times) in [(60.0, 0), (61.0, 1)] {
        let r = replay(&h, &p, &rule(value), chrono_tz::UTC, now).await;
        assert!(r.read, "{:?}", r.note);
        assert_eq!(r.times, times, "{value}: {:?}", r.firings);
    }
}
