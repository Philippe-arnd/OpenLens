#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::field_reassign_with_default
)]

use super::*;

const MAP: &str = "features:
  - key: write
    name: Write
    success: entry_saved
    events:
      - name: entry_saved
        required: [words]
      - name: entry_tagged
        props: [tag_count]
  - key: read
    name: Read
";

fn map() -> FeatureMap {
    let p = openlens_featuremap::parse(MAP);
    p.map.unwrap_or_else(|| panic!("{:?}", p.issues))
}

fn counts(all: i64, release: i64, before: i64) -> Counts {
    Counts {
        all,
        release,
        before,
        ..Counts::default()
    }
}

/// Release `v2`, with 150 sessions before it and 50 in it.
fn in_release(events: &[(&str, Counts)]) -> Observed {
    Observed {
        release: Some(("v2".into(), 1_000)),
        sessions: Sessions {
            all: 200,
            release: 50,
            before: 150,
        },
        events: events
            .iter()
            .map(|(n, c)| ((*n).to_owned(), c.clone()))
            .collect(),
        undeclared: Vec::new(),
    }
}

fn kinds(f: &[(String, Finding)]) -> Vec<(&str, &str)> {
    f.iter().map(|(e, f)| (f.kind, e.as_str())).collect()
}

#[test]
fn a_rename_in_a_release_is_missing_and_its_new_name_undeclared() {
    let m = map();
    // `entry_saved` became `entry_save` in v2: still in the 30 days, gone
    // from the release, and the new name arrives on the same feature.
    let mut o = in_release(&[
        ("entry_saved", counts(300, 0, 300)),
        ("entry_tagged", counts(40, 10, 30)),
    ]);
    o.undeclared = vec![("entry_save".into(), 120, Some("write".into()))];
    let used: HashSet<&str> = ["write"].into();
    let f = findings(&m, &o, &used, false);
    assert_eq!(
        kinds(&f),
        [
            ("event_missing", "entry_saved"),
            ("event_undeclared", "entry_save")
        ],
        "{f:#?}"
    );
    let missing = &f[0].1;
    assert_eq!(missing.level, "warning");
    assert!(
        missing.evidence.contains("about 100 were expected"),
        "{missing:?}"
    );
    let fix = missing.fix.as_deref().unwrap();
    assert!(
        fix.contains("- name: entry_save   # was entry_saved"),
        "{fix}"
    );
    let undeclared = &f[1].1;
    assert_eq!(
        (undeclared.level, undeclared.feature.as_deref()),
        ("info", Some("write"))
    );
    assert!(
        undeclared
            .fix
            .as_deref()
            .unwrap()
            .contains("- key: write\n  events:\n    - name: entry_save")
    );
}

#[test]
fn absence_waits_for_enough_evidence() {
    let m = map();
    let used: HashSet<&str> = ["write"].into();
    // A rare event: 3 in 150 sessions before, so 1 expected in 50.
    let o = in_release(&[
        ("entry_saved", counts(300, 40, 260)),
        ("entry_tagged", counts(3, 0, 3)),
    ]);
    assert!(findings(&m, &o, &used, false).is_empty());
    // Never arrived: judged from 20 sessions in 30 days.
    let mut o = Observed::default();
    o.events.insert("entry_saved".into(), counts(500, 0, 0));
    o.sessions.all = 19;
    assert!(findings(&m, &o, &used, false).is_empty());
    o.sessions.all = 20;
    assert_eq!(
        kinds(&findings(&m, &o, &used, false)),
        [("event_missing", "entry_tagged")]
    );
    // A solo audience, or a feature nobody used: no absence at all.
    assert!(findings(&m, &o, &used, true).is_empty());
    assert!(findings(&m, &o, &HashSet::new(), false).is_empty());
}

#[test]
fn a_required_property_is_missing_above_a_tenth_of_enough_events() {
    let m = map();
    let used: HashSet<&str> = ["write"].into();
    let with = |all: i64, without: i64| {
        let mut o = Observed::default();
        o.sessions.all = 500;
        let mut c = counts(all, 0, 0);
        c.without.insert("words".into(), without);
        o.events.insert("entry_saved".into(), c);
        o.events.insert("entry_tagged".into(), counts(50, 0, 0));
        findings(&m, &o, &used, false)
    };
    let f = with(100, 11);
    assert_eq!(kinds(&f), [("prop_missing", "entry_saved")], "{f:#?}");
    assert!(f[0].1.message.starts_with("11% of `entry_saved`"));
    assert!(with(100, 10).is_empty(), "a tenth is still fine");
    assert!(with(19, 19).is_empty(), "too few to judge");
}

#[test]
fn a_map_without_events_reads_as_before() {
    let m = openlens_featuremap::parse(
        "features:\n  - key: write\n    name: Write\n    success: entry_saved\n",
    )
    .map
    .unwrap();
    assert!(!m.has_tracking_plan());
    let mut o = Observed::default();
    o.sessions.all = 500;
    o.undeclared = vec![("entry_save".into(), 120, Some("write".into()))];
    assert!(findings(&m, &o, &["write"].into(), false).is_empty());
    assert!(declared(&m, &o).is_empty());
    // Map health keeps its `success_never`, and its score.
    let mut u = crate::maphealth::Usage::default();
    u.by_feature = vec![(Some("write".into()), true, 500, 40)];
    let before = crate::maphealth::assess(&m, &u);
    u.tracking = o;
    let after = crate::maphealth::assess(&m, &u);
    assert_eq!(after.findings, before.findings);
    assert_eq!(after.score, before.score);
    assert!(after.findings.iter().any(|f| f.kind == "success_never"));
}

#[test]
fn an_event_missing_on_a_success_event_replaces_success_never() {
    let m = map();
    let mut u = crate::maphealth::Usage::default();
    u.by_feature = vec![(Some("write".into()), true, 500, 40)];
    u.tracking = in_release(&[
        ("entry_saved", counts(300, 0, 300)),
        ("entry_tagged", counts(40, 10, 30)),
    ]);
    let h = crate::maphealth::assess(&m, &u);
    let kinds: Vec<&str> = h.findings.iter().map(|f| f.kind).collect();
    assert!(kinds.contains(&"event_missing"), "{kinds:?}");
    assert!(!kinds.contains(&"success_never"), "{kinds:?}");
    // The declared events come with what arrived.
    let names: Vec<(&str, i64)> = h
        .declared_events
        .iter()
        .map(|d| (d.name.as_str(), d.events))
        .collect();
    assert_eq!(names, [("entry_saved", 300), ("entry_tagged", 40)]);
    assert_eq!(h.declared_events[0].props, ["words"]);
}
