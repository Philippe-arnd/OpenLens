//! Alert rules in the store (#1139): a change and its history are stored
//! together, a stale change is refused, and the history stays bounded.

use openlens_meta::Meta;
use openlens_meta::alert_rules::{KEEP_CHANGES, NewChange};

fn change<'a>(before: Option<&'a str>, after: Option<&'a str>, at: i64) -> NewChange<'a> {
    NewChange {
        at,
        author: "agent",
        action: "change",
        reason: "test",
        before,
        after,
    }
}

#[test]
fn a_stale_change_is_refused_and_leaves_no_history() {
    let m = Meta::in_memory().unwrap();
    let p = m.create_project("shop", None).unwrap().id;
    assert!(
        m.change_alert_rule(&p, "a", &change(None, Some("1"), 10))
            .unwrap()
    );
    assert!(
        !m.change_alert_rule(&p, "a", &change(None, Some("2"), 11))
            .unwrap(),
        "someone made it meanwhile"
    );
    m.record_rule_checks(&p, &[("a".into(), "ok".into()), ("b".into(), "ok".into())])
        .unwrap();
    let r = m.alert_rules(&p).unwrap();
    assert_eq!(r.len(), 1, "a check never makes a rule");
    assert_eq!(
        (r[0].json.as_str(), r[0].check.as_deref()),
        ("1", Some("ok"))
    );
    assert_eq!(m.alert_rule_changes(&p, None, 10).unwrap().len(), 1);
    assert!(
        m.change_alert_rule(&p, "a", &change(Some("1"), Some("2"), 12))
            .unwrap()
    );
    assert!(m.alert_rules(&p).unwrap()[0].check.is_none());
    let last = m.alert_rules_last_change(&p).unwrap();
    assert_eq!(last[0].before.as_deref(), Some("1"));
}

#[test]
fn the_history_is_bounded_and_goes_with_the_project() {
    let m = Meta::in_memory().unwrap();
    let p = m.create_project("shop", None).unwrap().id;
    let mut before: Option<String> = None;
    for i in 0..KEEP_CHANGES + 5 {
        let after = i.to_string();
        assert!(
            m.change_alert_rule(&p, "a", &change(before.as_deref(), Some(&after), i))
                .unwrap()
        );
        before = Some(after);
    }
    let kept = m.alert_rule_changes(&p, Some("a"), 1000).unwrap();
    assert_eq!(kept.len() as i64, KEEP_CHANGES);
    m.change_alert_rule(&p, "a", &change(before.as_deref(), None, 100))
        .unwrap();
    // A removed rule keeps its history for a while, then it goes.
    m.change_alert_rule(&p, "b", &change(None, Some("1"), 200))
        .unwrap();
    assert!(
        !m.alert_rule_changes(&p, Some("a"), 1000)
            .unwrap()
            .is_empty()
    );
    m.change_alert_rule(&p, "b", &change(Some("1"), Some("2"), 500 * 86_400))
        .unwrap();
    assert!(
        m.alert_rule_changes(&p, Some("a"), 1000)
            .unwrap()
            .is_empty()
    );
    m.delete_project(&p).unwrap();
    assert!(m.alert_rules(&p).unwrap().is_empty());
    assert!(m.alert_rule_changes(&p, None, 10).unwrap().is_empty());
}

#[test]
fn closing_a_rule_takes_the_incidents_named_under_it() {
    let m = Meta::in_memory().unwrap();
    let p = m.create_project("shop", None).unwrap().id;
    for rule in ["rule:a", "rule:a:x", "rule:ab", "down"] {
        m.start_incident(&p, rule, 10, "why").unwrap();
    }
    assert_eq!(
        m.close_rule_incidents(&p, "rule:a", 20, "removed").unwrap(),
        2
    );
    let open: Vec<String> = m
        .incidents(&p, 0)
        .unwrap()
        .into_iter()
        .filter(|i| i.2.is_none())
        .map(|i| i.0)
        .collect();
    assert_eq!(open.len(), 2, "{open:?}");
    let by = m.incidents_by_rule(&p, "rule:").unwrap();
    assert_eq!(by.len(), 3);
    assert_eq!(by[0], ("rule:a".to_owned(), 10, false));
}
