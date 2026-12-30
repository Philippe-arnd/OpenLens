//! What was decided and what came of it (#1324): the numbers of the daily
//! pass are those of `tickets.measure`, and the history reads what is stored.

use chrono::{Duration, NaiveDate, Utc};
use openlens_engine::commands::actions::{self, HISTORY_PAGE, Outcome, Past};
use openlens_engine::commands::tickets::{self, Found, Measure, MeasureInput};
use openlens_engine::commands::{Caller, Command, Error, Host};
use openlens_engine::goals::Standing;
use openlens_event::Event;
use openlens_meta::Project;
use openlens_meta::product_memory::{DecisionRow, PredictionRow};
use serde_json::{Value, json};

use super::lifecycle::ev;
use super::next_actions::Shop;

fn ago(days: i64) -> NaiveDate {
    Utc::now().date_naive() - Duration::days(days)
}

fn ticket(fp: &str, more: &Value) -> Value {
    let mut t = json!({"fp": fp, "kind": "error", "subject": "s", "title": format!("Ticket {fp}"),
        "metric": "error_rate", "baseline": 0.1, "baseline_n": 100, "target": null,
        "up": false, "created": ago(20).to_string(), "recorded": true,
        "issue": [1, format!("https://tracker.example/{fp}")]});
    for (k, v) in more.as_object().unwrap() {
        t[k] = v.clone();
    }
    t
}

fn save(h: &Shop, p: &Project, key: &str, v: &Value) {
    let stored = h.meta().set_project_setting(&p.id, key, &v.to_string());
    stored.unwrap();
}

/// Four sessions a day at noon for ten days; more of them meet an error as
/// the days go.
fn visits(h: &Shop, p: &Project) {
    let mut all: Vec<Event> = Vec::new();
    for back in 1..=10 {
        for i in 0..4 {
            let (who, s) = (format!("u{i}"), format!("s-{back}-{i}"));
            let events = if i * 3 < 10 - back {
                &["$pageview", "$error"][..]
            } else {
                &["$pageview"][..]
            };
            for name in events {
                let mut e = ev(&who, name, &s, 0, "/", "{}");
                e.uuid = format!("{name}-{s}");
                e.project = p.id.clone();
                e.timestamp = ago(back).and_hms_opt(12, 0, 0).unwrap().and_utc();
                e.received_at = e.timestamp;
                all.push(e);
            }
        }
    }
    let policy = openlens_storage::FlushPolicy::default();
    let (mut w, _) = openlens_storage::Writer::open(h.data_dir(), policy).unwrap();
    w.append(&all).unwrap();
    w.flush().unwrap();
}

/// What `tickets.measure` counts from `from` to `to`.
async fn measured(h: &Shop, p: &Project, from: NaiveDate, to: NaiveDate) -> Found {
    let input = MeasureInput {
        project: p.id.clone(),
        ticket: "a".into(),
        from: Some(from.to_string()),
        to: Some(to.to_string()),
        ..MeasureInput::default()
    };
    let m = Measure::run(h, &Caller::default(), input).await.unwrap();
    let after = m.before_after.unwrap().after;
    Found::Counted {
        count: after.count,
        total: after.of,
    }
}

fn stored(h: &Shop, p: &Project, fp: &str) -> Option<tickets::After> {
    let all = tickets::load(h.meta(), &p.id);
    all.into_iter().find(|t| t.fp == fp).unwrap().after
}

#[tokio::test]
async fn the_totals_are_those_of_the_measure_and_a_day_is_added_once() {
    let (h, p) = Shop::new();
    visits(&h, &p);
    let (from, closed) = (ago(8), openlens_query::last_closed(Utc::now()));
    let shipped = json!({"shipped_in": format!("v2|{}", ago(9))});
    save(&h, &p, "tickets", &json!([ticket("a", &shipped)]));
    tickets::results(&h, &p).await.unwrap();
    let whole = measured(&h, &p, from, closed).await;
    let a = stored(&h, &p, "a").unwrap();
    assert_eq!((a.from, a.to), (from, closed));
    assert_eq!(a.found, whole);
    assert!(
        matches!(whole, Found::Counted { count, total } if count > 0 && count < total),
        "{whole:?}"
    );

    // Read again the same day: nothing changes.
    let kept = || h.meta().project_setting(&p.id, "tickets").unwrap().unwrap();
    let before = kept();
    tickets::results(&h, &p).await.unwrap();
    assert_eq!(kept(), before);

    // Two days behind, only they are added.
    let early = closed - Duration::days(2);
    let Found::Counted { count, total } = measured(&h, &p, from, early).await else {
        panic!("not a share");
    };
    let mut more = shipped.clone();
    more["after"] = json!({"metric": "error_rate", "from": from.to_string(), "to": early.to_string(),
        "count": count, "total": total});
    save(&h, &p, "tickets", &json!([ticket("a", &more)]));
    tickets::results(&h, &p).await.unwrap();
    let a = stored(&h, &p, "a").unwrap();
    assert_eq!((a.to, a.found), (closed, whole));
}

/// It cannot be added up day by day, so its last value is kept.
#[tokio::test]
async fn a_measure_that_is_no_share_of_sessions_keeps_its_last_value() {
    let (h, p) = Shop::new();
    visits(&h, &p);
    let more = json!({"metric": "dau", "up": true,
        "shipped_in": format!("v2|{}", ago(9))});
    save(&h, &p, "tickets", &json!([ticket("a", &more)]));
    tickets::results(&h, &p).await.unwrap();
    let a = stored(&h, &p, "a").unwrap();
    assert!(
        matches!(
            a.found,
            Found::Last {
                value: Some(_),
                range: None
            }
        ),
        "{a:?}"
    );
}

fn decide(h: &Shop, p: &Project, fp: &str, decision: &str, back: i64) {
    let d = DecisionRow {
        at: (Utc::now() - Duration::days(back)).timestamp(),
        fp: fp.into(),
        kind: "error".into(),
        subject: "s".into(),
        feature: None,
        title: format!("Action {fp}"),
        decision: decision.into(),
        reason: if decision == "dismissed" {
            "Not now"
        } else {
            ""
        }
        .into(),
    };
    h.meta().add_decision(&p.id, &d).unwrap();
}

fn rows(h: &Shop, p: &Project, state: Option<&str>) -> Vec<Past> {
    let read = actions::history(h.meta(), &p.id, state, 1);
    read.unwrap().rows
}

/// It takes the metadata alone, so it can read no event.
#[test]
fn each_decision_has_what_was_expected_and_what_happened() {
    let (h, p) = Shop::new();
    let after = |found: &Value| {
        let mut a =
            json!({"metric": "error_rate", "from": ago(8).to_string(), "to": ago(2).to_string()});
        for (k, v) in found.as_object().unwrap() {
            a[k] = v.clone();
        }
        json!({"shipped_in": format!("v2|{}", ago(9)), "after": a})
    };
    let mut slow = after(&json!({"value": 1900.0}));
    slow["metric"] = "lcp_p75".into();
    slow["after"]["metric"] = "lcp_p75".into();
    let tickets = json!([
        ticket("a", &after(&json!({"count": 45, "total": 100}))),
        ticket("slow", &slow),
        ticket("alone", &after(&json!({"count": 5, "total": 1000}))),
        ticket("dropped", &json!({"dropped": "not_planned"})),
    ]);
    save(&h, &p, "tickets", &tickets);
    let draft = json!({"ticket": ticket("a", &json!({})), "markdown": "x"});
    let expected = json!({"metric": "error_rate", "value": 0.05, "by": ago(-9).to_string()});
    // As the daily pass keeps it with the first day it reads.
    let mut kept = tickets.clone();
    kept[0]["after"]["expected"] = expected.clone();
    save(&h, &p, "tickets", &kept);
    let tracked = json!([{"id": "a", "since": ago(20).to_string(),
        "finding": {"kind": "error", "subject": "s", "title": "t", "evidence": [], "links": []},
        "proposed": {"day": ago(20).to_string(), "note": "n", "title": "Fix it?",
            "expected": expected, "draft": draft}}]);
    save(&h, &p, "actions", &tracked);
    h.meta()
        .add_prediction(
            &p.id,
            &PredictionRow {
                fp: "alone".into(),
                author: "agent".into(),
                attempt: 0,
                at: (Utc::now() - Duration::days(19)).timestamp(),
                direction: "improve".into(),
                size: Some(0.05),
                confidence: 0.7,
            },
        )
        .unwrap();
    decide(&h, &p, "a", "dismissed", 19);
    decide(&h, &p, "a", "approved", 18);
    decide(&h, &p, "slow", "approved", 17);
    decide(&h, &p, "dropped", "approved", 16);
    decide(&h, &p, "waits", "asked_more", 15);
    decide(&h, &p, "waits", "approved", 14);

    let all = rows(&h, &p, None);
    let ids: Vec<(&str, &str)> = all.iter().map(|r| (r.id.as_str(), r.decision)).collect();
    assert_eq!(
        ids,
        [
            ("waits", "approved"),
            ("dropped", "approved"),
            ("slow", "approved"),
            ("a", "approved"),
            ("a", "dismissed"),
            ("alone", "none"),
        ]
    );
    let near = |v: Option<f64>, x: f64| v.is_some_and(|v| (v - x).abs() < 1e-9);
    let a = &all[3];
    assert_eq!(a.state, Outcome::Shipped);
    assert_eq!(a.proposed_title.as_deref(), Some("Fix it?"));
    assert_eq!(a.release.as_deref(), Some("v2"));
    let m = a.measure.as_ref().unwrap();
    assert!(near(m.before, 0.1) && near(m.expected, 0.05) && near(m.now, 0.45));
    assert!(m.low.unwrap() > 0.05 && m.high.unwrap() < 1.0 && m.n == Some(100));
    assert_eq!(m.standing, Standing::Worse, "fewer errors are better");
    // Dismissed: why, and no value.
    let no = &all[4];
    assert_eq!(no.state, Outcome::Dismissed);
    assert_eq!(no.reason.as_deref(), Some("Not now"));
    assert!(no.measure.is_none() && no.issue.is_none());
    // From the size of the prediction: 0.1 less 0.05.
    let m = all[5].measure.as_ref().unwrap();
    assert!(near(m.expected, 0.05) && near(m.now, 0.005), "{m:?}");
    assert_eq!(m.standing, Standing::Better);
    // A value without a range is read against nothing.
    let m = all[2].measure.as_ref().unwrap();
    assert!(near(m.now, 1900.0) && m.low.is_none());
    assert_eq!(m.standing, Standing::None);
    assert_eq!(all[1].state, Outcome::Dropped);
    assert_eq!(all[0].state, Outcome::UnderWay);

    let h1 = actions::history(h.meta(), &p.id, Some("shipped"), 1).unwrap();
    assert!(h1.rows.iter().all(|r| r.state == Outcome::Shipped));
    let c = h1.counts;
    assert_eq!((c.all, c.under_way, c.shipped), (6, 1, 3));
    assert_eq!((c.dismissed, c.dropped), (1, 1));
    assert!(h1.calibration.iter().all(|c| c.right <= c.judged));
    let bad = actions::history(h.meta(), &p.id, Some("worked"), 1);
    assert!(matches!(bad, Err(Error::Invalid(_))));
}

/// An action that comes back has a second ticket: each approval has its own.
#[test]
fn each_approval_of_one_action_has_its_own_ticket() {
    let (h, p) = Shop::new();
    let first = json!({"shipped_in": format!("v1|{}", ago(15)), "outcome": ["worse", "r"],
        "concluded": {"by": "agent", "at": format!("{}T10:00:00+00:00", ago(12)),
            "finding": [7, 1], "kept": true}});
    save(&h, &p, "tickets", &json!([ticket("a", &first)]));
    decide(&h, &p, "a", "approved", 18);
    decide(&h, &p, "a", "approved", 5);
    let both = rows(&h, &p, None);
    let states: Vec<Outcome> = both.iter().map(|r| r.state).collect();
    assert_eq!(states, [Outcome::UnderWay, Outcome::Shipped]);
    let said = both[1].conclusion.as_ref().unwrap();
    assert_eq!(said.conclusion, "worse");
    assert!(both[0].conclusion.is_none());
}

#[test]
fn a_long_journal_is_given_a_page_at_a_time() {
    const LINES: usize = 520;
    let (h, p) = Shop::new();
    for i in 0..LINES {
        decide(&h, &p, &format!("a{i}"), "dismissed", 3);
    }
    let page = |n: usize| actions::history(h.meta(), &p.id, None, n).unwrap();
    let first = page(1);
    assert_eq!((first.rows.len(), first.pages), (HISTORY_PAGE, 11));
    assert_eq!(first.counts.dismissed, LINES);
    assert_eq!(first.rows[0].id, format!("a{}", LINES - 1));
    assert_eq!(page(11).rows.len(), LINES - 10 * HISTORY_PAGE);
    assert!(page(12).rows.is_empty());
}
