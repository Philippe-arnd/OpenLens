#![allow(clippy::unwrap_used, clippy::panic)]

use super::*;
use crate::audience::Audience;

const MAP: &str = "features:
  - key: editor
    name: Editor
    paths: ['src/editor/**']
  - key: export
    name: Export
    renamed_from: [pdf]
    paths: ['src/export/**']
  - key: reports
    name: Reports
    paths: ['src/reports/**']
  - key: share
    name: Share
  - key: assistant
    name: Assistant
    stage: beta
    paths: ['src/assistant/**']
  - key: legacy
    name: Legacy
    stage: retiring
    paths: ['src/legacy/**']
";

fn map() -> FeatureMap {
    let p = openlens_featuremap::parse(MAP);
    p.map.unwrap_or_else(|| panic!("{:?}", p.issues))
}

fn row(key: &str, uses: i64, users: i64, status: &'static str) -> FeatureHealth {
    FeatureHealth {
        key: key.into(),
        uses,
        users,
        prev_uses: 3,
        status,
        ..FeatureHealth::default()
    }
}

fn health(audience: Audience) -> MapHealth {
    MapHealth {
        audience,
        features: vec![
            row("editor", 500, 80, "ok"),
            row("export", 0, 0, "dead"),
            row("reports", 20, 4, "ok"),
            row("share", 0, 0, "dead"),
            row("assistant", 0, 0, "dead"),
            row("legacy", 0, 0, "quiet"),
        ],
        ..MapHealth::default()
    }
}

/// Four releases of 60 days, matched with maps where `export` was `pdf`.
fn releases() -> Releases {
    let r = |fs: &[(&str, i64)]| -> Vec<(String, i64)> {
        fs.iter().map(|(k, n)| ((*k).to_owned(), *n)).collect()
    };
    Releases {
        linked: true,
        deployed: 5,
        matched: vec![
            r(&[("editor", 3), ("pdf", 5)]),
            r(&[("export", 4), ("reports", 9)]),
            r(&[("reports", 7)]),
            r(&[("editor", 1)]),
        ],
        unmatched: Some("their changed files are read from GitHub and matched every hour".into()),
    }
}

fn value() -> Value {
    Value {
        active_users: 100,
        stick_drivers: Some(["editor".to_owned()].into()),
        ..Value::default()
    }
}

fn verdicts(s: &Subtraction) -> Vec<(&str, &str)> {
    s.features
        .iter()
        .map(|x| (x.key.as_str(), x.verdict))
        .collect()
}

#[test]
fn a_changed_feature_nobody_uses_ranks_first() {
    let s = review(
        &map(),
        &health(Audience::Normal),
        &releases(),
        &value(),
        "production",
    );
    assert_eq!(
        verdicts(&s),
        [
            ("export", "retire"),
            ("share", "retire"),
            ("reports", "simplify"),
            ("editor", "keep"),
            ("assistant", "not_judged"),
            ("legacy", "retiring"),
        ],
        "{s:#?}"
    );
    assert_eq!(s.candidates, 3);
    assert_eq!((s.releases, s.releases_matched), (5, 4));
    let export = &s.features[0];
    // Its former key counts: one release changed `pdf`, one `export`.
    assert_eq!(
        export.effort,
        Some(Effort {
            releases: 2,
            files: 9
        })
    );
    assert!(
        export.why.contains("yet 2 releases changed 9 of its files"),
        "{}",
        export.why
    );
    let plan = export.retire.as_ref().unwrap();
    assert_eq!(plan.flag, "retire-export");
    assert_eq!(plan.yaml, "- key: export\n  stage: retiring");
    assert!(
        export
            .evidence()
            .iter()
            .any(|l| l.contains("2 releases changed 9"))
    );
    // Without `paths`, its effort is unknown, and it still is a candidate.
    let share = &s.features[1];
    assert_eq!(share.effort, None);
    assert!(
        share
            .effort_unknown
            .as_deref()
            .unwrap()
            .contains("no `paths`")
    );
    // Changed the most, used by 4% of the active users.
    let reports = &s.features[2];
    assert_eq!(reports.users_share, Some(0.04));
    assert!(
        reports
            .why
            .starts_with("2 releases changed 16 of its files"),
        "{}",
        reports.why
    );
    // A stick driver is kept, whatever it costs.
    assert_eq!(s.features[3].stick_driver, Some(true));
    // One card, the one releases still changed, ranked below every other.
    let card = s.card().unwrap();
    assert_eq!(
        (card.kind, card.subject.as_str()),
        ("subtraction", "export")
    );
    assert!(
        card.title.contains("2 releases changed it"),
        "{}",
        card.title
    );
    assert!(card.next_step.contains("retire-export"));
    assert!(card.score <= 0.0);
}

#[test]
fn value_saves_a_costly_feature() {
    let mut v = value();
    // Revenue on its success event.
    v.revenue = vec![("reports".into(), "EUR".into(), 120.0)];
    let s = review(
        &map(),
        &health(Audience::Normal),
        &releases(),
        &v,
        "production",
    );
    let reports = s.features.iter().find(|x| x.key == "reports").unwrap();
    assert_eq!(reports.verdict, "keep");
    assert_eq!(reports.revenue, [("EUR".to_owned(), 120.0)]);
    // Too few active users to judge a share: only unused features are.
    let mut few = value();
    few.active_users = 12;
    let s = review(
        &map(),
        &health(Audience::Normal),
        &releases(),
        &few,
        "production",
    );
    assert_eq!(s.candidates, 2, "{s:#?}");
    assert!(s.note.as_deref().unwrap().contains("Fewer than 20"));
}

#[test]
fn effort_is_unknown_without_a_link_a_release_or_a_match() {
    let m = map();
    let h = health(Audience::Normal);
    let mut r = releases();
    r.linked = false;
    let s = review(&m, &h, &r, &value(), "production");
    assert!(
        s.effort_unknown
            .as_deref()
            .unwrap()
            .starts_with("no GitHub repository is linked")
    );
    assert!(s.features.iter().all(|x| x.effort.is_none()));
    // Unused features stay candidates; none is changed, so no card.
    assert_eq!(s.candidates, 2);
    assert!(s.card().is_none());

    let none = Releases {
        linked: true,
        ..Releases::default()
    };
    let s = review(&m, &h, &none, &value(), "staging");
    assert!(
        s.effort_unknown
            .as_deref()
            .unwrap()
            .starts_with("no release of `staging` was recorded in 60 days")
    );

    let unmatched = Releases {
        linked: true,
        deployed: 3,
        matched: Vec::new(),
        unmatched: Some("no feature map was saved when they came out".into()),
    };
    let s = review(&m, &h, &unmatched, &value(), "production");
    assert!(
        s.effort_unknown
            .as_deref()
            .unwrap()
            .ends_with("no feature map was saved when they came out"),
        "{:?}",
        s.effort_unknown
    );
}

#[test]
fn a_solo_audience_or_a_new_feature_is_not_judged() {
    let s = review(
        &map(),
        &health(Audience::Solo),
        &releases(),
        &value(),
        "production",
    );
    assert_eq!(s.candidates, 0);
    assert!(s.note.as_deref().unwrap().starts_with("A solo audience"));
    assert!(s.card().is_none());
    let mut v = value();
    v.added_days = [("export".to_owned(), 5)].into();
    let s = review(
        &map(),
        &health(Audience::Normal),
        &releases(),
        &v,
        "production",
    );
    let export = s.features.iter().find(|x| x.key == "export").unwrap();
    assert_eq!(export.verdict, "not_judged");
    assert_eq!(export.why, "Added to the map 5 days ago: too new to judge.");
}

#[test]
fn a_feature_is_new_only_after_a_version_without_it() {
    let now = Utc::now();
    let at = |version: i64, days: i64, yaml: &str| crate::inforce::MapAt {
        version,
        saved: now - chrono::Duration::days(days),
        map: openlens_featuremap::parse(yaml).map.unwrap(),
    };
    let one = "features:\n  - key: editor\n    name: Editor\n";
    let two = "features:\n  - key: editor\n    name: Editor\n  - key: export\n    name: Export\n";
    let old = "features:\n  - key: editor\n    name: Editor\n  - key: pdf\n    name: PDF\n";
    let m = openlens_featuremap::parse(
        "features:\n  - key: editor\n    name: Editor\n  - key: export\n    name: Export\n  - key: fresh\n    name: Fresh\n",
    )
    .map
    .unwrap();
    // `editor` was in the oldest version kept: its age is not known.
    // `export` came in 10 days ago; `fresh` is in no stored version.
    let added_now = added(&[at(2, 10, two), at(1, 40, one)], &m, now);
    assert_eq!(added_now, HashMap::from([("export".to_owned(), 10)]));
    // Under a former key, it is as old as that key.
    let mut renamed = m.clone();
    renamed.features[1].renamed_from = vec!["pdf".into()];
    assert!(
        added(
            &[at(1, 40, one), at(2, 35, old), at(3, 10, two)],
            &renamed,
            now
        )
        .is_empty()
    );
}

#[test]
fn a_retirement_flag_names_its_feature() {
    assert_eq!(retire_flag("export"), "retire-export");
    assert_eq!(retired_by("retire-export"), Some("export"));
    assert_eq!(retired_by("retire-"), None);
    assert_eq!(retired_by("beta-export"), None);
    // A key too long for a flag gets no plan.
    let long = "a".repeat(60);
    let m = openlens_featuremap::parse(&format!("features:\n  - key: {long}\n    name: Long\n"))
        .map
        .unwrap();
    assert!(plan(&m.features[0]).is_none());
}
