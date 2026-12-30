use super::*;

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

/// The action of a finding `subject`, with the priority its author gave.
fn found(subject: &str, priority: Option<Priority>) -> Finding {
    Finding {
        kind: noted::KIND.into(),
        subject: subject.into(),
        title: format!("Finding {subject}"),
        evidence: vec!["numbers".into()],
        links: Vec::new(),
        priority,
        written: None,
        app_outcomes: Vec::new(),
        numbers: Vec::new(),
    }
}

fn tracked(id: &str, since: &str) -> Tracked {
    Tracked {
        id: id.into(),
        finding: found(id, None),
        since: since.into(),
        proposed: None,
        approved: None,
        dismissed: None,
        asked: None,
        last: None,
    }
}

fn order(all: Vec<Finding>) -> Vec<String> {
    assemble("p", all, &[], &[], d("2026-11-28"))
        .into_iter()
        .map(|a| a.finding.subject)
        .collect()
}

#[test]
fn the_same_finding_seen_twice_is_one_action() {
    let both = vec![found("1", None), found("1", None)];
    let all = assemble("p", both, &[], &[], d("2026-11-28"));
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].state, State::New);
    assert_eq!(all[0].id, id_of("p", "finding", "1"));
}

/// The order is the author's priority (#1148, D-212); one without any
/// comes last, and the latest written first among equals.
#[test]
fn the_author_s_priority_is_the_order() {
    let mut late = found("late", None);
    late.written = Some("2026-12-27T10:00:00Z".into());
    let mut early = found("early", None);
    early.written = Some("2026-12-01T10:00:00Z".into());
    let got = order(vec![
        early,
        late,
        found("low", Some(Priority::Low)),
        found("high", Some(Priority::High)),
        found("medium", Some(Priority::Medium)),
    ]);
    assert_eq!(got, ["high", "medium", "low", "late", "early"]);
}

#[test]
fn a_dismissed_action_stays_hidden_for_thirty_days() {
    let id = id_of("p", "finding", "1");
    let today = d("2026-11-28");
    let mut t = tracked(&id, "2026-11-28");
    t.dismissed = Some(Dismissal {
        until: ymd(today + chrono::Duration::days(DISMISS_DAYS)),
        reason: "not now".into(),
    });
    let seen = |on: NaiveDate| {
        let all = assemble(
            "p",
            vec![found("1", None)],
            std::slice::from_ref(&t),
            &[],
            on,
        );
        list(all, None, None, Vec::new())
    };
    let before = seen(today + chrono::Duration::days(DISMISS_DAYS - 1));
    assert!(before.actions.is_empty() && before.dismissed == 1);
    let after = seen(today + chrono::Duration::days(DISMISS_DAYS));
    assert_eq!(after.actions.len(), 1, "back once the dismissal ends");
    assert_eq!(after.dismissed, 0);
}

#[test]
fn a_finding_closed_while_new_leaves_the_list() {
    let id = id_of("p", "finding", "1");
    let mut t = tracked(&id, "2026-11-01");
    let today = d("2026-11-28");
    assert!(assemble("p", Vec::new(), &[], &[], today).is_empty());
    t.approved = Some("2026-11-02".into());
    let gone = assemble("p", Vec::new(), &[t], &[], today);
    assert!(gone.len() == 1 && !gone[0].current && gone[0].state == State::Approved);
}

/// What was acted on before #1148 (a card, an error) still loads and is
/// still followed; its rank is forgotten.
#[test]
fn an_action_stored_with_an_impact_is_still_read() {
    let old = r#"[{"id": "a1", "since": "2026-11-01", "approved": "2026-11-02",
        "finding": {"kind": "insight", "subject": "friction:cart", "title": "Cart",
            "evidence": [], "links": [], "impact": 0.5, "confidence": 0.5}}]"#;
    let t: Vec<Tracked> = serde_json::from_str(old).unwrap();
    let all = assemble("p", Vec::new(), &t, &[], d("2026-11-28"));
    assert_eq!(all[0].state, State::Approved);
    assert_eq!(all[0].finding.priority, None);
    let json = serde_json::to_string(&all).unwrap();
    assert!(!json.contains("impact") && !json.contains("rank"), "{json}");
}

#[test]
fn pruning_drops_the_finished_first() {
    let mut all: Vec<Tracked> = (0..MAX_TRACKED + 2)
        .map(|i| tracked(&format!("a{i}"), &format!("2026-01-{:02}", 1 + i % 28)))
        .collect();
    all[5].since = "2025-01-01".into();
    let keep = all[5].id.clone();
    let done = ["a7", "a9"];
    prune(&mut all, |t| done.contains(&t.id.as_str()));
    assert_eq!(all.len(), MAX_TRACKED);
    assert!(
        all.iter().any(|t| t.id == keep),
        "the oldest open one stays"
    );
    assert!(all.iter().all(|t| !done.contains(&t.id.as_str())));
}

/// At equal priority, a finding linked to an app outcome comes first
/// (#1077, D-171), whatever the ids say; the priority still wins.
#[test]
fn at_equal_priority_a_finding_linked_to_an_outcome_comes_first() {
    let linked = |subject: &str| {
        let mut f = found(subject, Some(Priority::Medium));
        f.app_outcomes = vec![crate::outcomes::Named {
            key: "reflect".into(),
            name: "People reflect".into(),
        }];
        f
    };
    for (a, b) in [("a", "z"), ("z", "a")] {
        let got = order(vec![found(a, Some(Priority::Medium)), linked(b)]);
        assert_eq!(got[0], b, "{got:?}");
    }
    let got = order(vec![linked("small"), found("big", Some(Priority::High))]);
    assert_eq!(got[0], "big", "the author's priority first");
}

/// What is no longer among the findings does not take the place of what
/// is, unless a source could not be read.
#[test]
fn a_finding_that_is_gone_leaves_the_inbox_or_comes_last() {
    let today = d("2026-11-28");
    let proposed = |id: &str, kind: &str| {
        let ticket = serde_json::json!({"fp": id, "kind": kind, "subject": id,
            "title": "t", "created": "2026-11-01"});
        let proposal = serde_json::json!({"day": "2026-11-01",
            "draft": {"ticket": ticket, "markdown": "md"}});
        let mut t = tracked(id, "2026-11-01");
        t.finding.kind = kind.into();
        t.proposed = Some(serde_json::from_value(proposal).unwrap());
        t
    };
    let mut back = tracked("back", "2026-10-01");
    back.dismissed = Some(Dismissal {
        until: "2026-11-01".into(),
        reason: "not now".into(),
    });
    let records = [
        back,
        proposed("closed", noted::KIND),
        proposed("card", "insight"),
    ];
    let waiting = |unread: bool| -> Vec<String> {
        let now = vec![found("1", None)];
        let all = assemble("p", now, &records, &[], today);
        inbox::split(all, unread)
            .0
            .into_iter()
            .map(|a| a.id)
            .collect()
    };
    let seen = id_of("p", noted::KIND, "1");
    assert_eq!(waiting(false), [seen.clone(), "card".into()]);
    let all = waiting(true);
    assert!(all.len() == 4 && all[0] == seen, "{all:?}");
}
