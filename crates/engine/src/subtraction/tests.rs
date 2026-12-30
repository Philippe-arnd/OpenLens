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
        unread: false,
    }
}

fn value() -> Value {
    Value {
        active_users: 100,
        compared: Some(
            Candidate::shares(
                "retention",
                "editor",
                "still active in the churn window",
                ("used editor in their first week", 30, 40),
                ("the others", 10, 40),
            )
            .into_iter()
            .collect(),
        ),
        ..Value::default()
    }
}

fn keys(s: &Subtraction) -> Vec<&str> {
    s.features.iter().map(|x| x.key.as_str()).collect()
}

fn one<'a>(s: &'a Subtraction, key: &str) -> &'a FeatureCost {
    s.features
        .iter()
        .find(|x| x.key == key)
        .unwrap_or_else(|| panic!("{key}"))
}

fn noted(conclusion: &str, priority: Option<crate::findings::Priority>) -> Noted {
    Noted {
        id: 1,
        conclusion: conclusion.into(),
        reason: "Nobody asked for it.".into(),
        priority,
        next_step: None,
        by: "by agent, 27 Dec 2026".into(),
    }
}

/// #1148: both sides are set next to each other and no word judges them.
#[test]
fn the_review_sets_cost_against_value_and_concludes_nothing() {
    let s = review(
        &map(),
        &health(Audience::Normal),
        &releases(),
        &value(),
        "production",
        EFFORT_DAYS,
    );
    // The fewest users first, then the most changed files.
    assert_eq!(
        keys(&s),
        [
            "export",
            "share",
            "assistant",
            "legacy",
            "reports",
            "editor"
        ],
        "{s:#?}"
    );
    assert_eq!((s.releases, s.releases_matched), (5, 4));
    let export = one(&s, "export");
    // Its former key counts: one release changed `pdf`, one `export`.
    assert_eq!(
        export.effort,
        Some(Effort {
            releases: 2,
            files: 9
        })
    );
    let evidence = export.evidence();
    assert!(
        evidence.iter().any(|l| l.contains("2 releases changed 9")),
        "{evidence:?}"
    );
    // Without `paths`, its effort is unknown.
    let share = one(&s, "share");
    assert_eq!(share.effort, None);
    assert!(
        share
            .effort_unknown
            .as_deref()
            .unwrap()
            .contains("no `paths`")
    );
    assert_eq!(one(&s, "reports").users_share, Some(0.04));
    let kept = one(&s, "editor").retention.as_ref().unwrap();
    assert!(kept.difference.is_some_and(|d| d > 0.0) && kept.interval.is_some());
    let json = serde_json::to_value(&s).unwrap();
    for word in ["verdict", "why", "retire", "candidates"] {
        assert!(json["features"][0].get(word).is_none(), "{word}: {json}");
    }
    assert!(s.retire_steps[1].contains("retire-<key>"));
}

/// What was concluded about a feature leads, in its author's words.
#[test]
fn a_finding_on_a_feature_comes_first_with_its_words() {
    use crate::findings::Priority;
    let mut v = value();
    v.findings = Ok(BTreeMap::from([
        ("editor".to_owned(), noted("healthy", None)),
        ("reports".to_owned(), noted("unused", Some(Priority::High))),
    ]));
    let s = review(
        &map(),
        &health(Audience::Normal),
        &releases(),
        &v,
        "production",
        EFFORT_DAYS,
    );
    assert_eq!(keys(&s)[..3], ["reports", "editor", "export"]);
    let reports = &s.features[0];
    assert!(reports.why().contains("Nobody asked for it."));
    // Without one, its use says it.
    assert!(one(&s, "export").why().contains("used it in"));
    // Findings that could not be read are said, never taken for none.
    v.findings = Err("disk".into());
    let s = review(
        &map(),
        &health(Audience::Normal),
        &releases(),
        &v,
        "production",
        EFFORT_DAYS,
    );
    assert!(s.note.as_deref().unwrap().contains("could not be read"));
}

/// Revenue that could not be read is said, never taken for none.
#[test]
fn revenue_that_could_not_be_read_is_not_a_feature_that_earns_nothing() {
    let share = "  - key: share\n    name: Share\n";
    let m =
        openlens_featuremap::parse(&MAP.replace(share, &format!("{share}    success: shared\n")))
            .map
            .unwrap();
    let with = |revenue| {
        let v = Value { revenue, ..value() };
        review(
            &m,
            &health(Audience::Normal),
            &releases(),
            &v,
            "production",
            EFFORT_DAYS,
        )
    };
    let said = |s: &Subtraction| {
        let of = one(s, "share").evidence();
        of.iter().any(|l| l.contains("Revenue"))
    };
    let s = with(None);
    assert!(s.note.as_deref().unwrap().contains("revenue"));
    assert!(one(&s, "share").revenue_unread && said(&s));
    // No success event: no revenue to read.
    assert!(!one(&s, "editor").revenue_unread);
    let s = with(Some(Vec::new()));
    assert!(s.note.is_none() && !one(&s, "share").revenue_unread && !said(&s));
}

#[test]
fn effort_is_unknown_without_a_link_a_release_or_a_match() {
    let m = map();
    let h = health(Audience::Normal);
    let mut r = releases();
    r.linked = false;
    let s = review(&m, &h, &r, &value(), "production", EFFORT_DAYS);
    assert!(
        s.effort_unknown
            .as_deref()
            .unwrap()
            .starts_with("no GitHub repository is linked")
    );
    assert!(s.features.iter().all(|x| x.effort.is_none()));

    let none = Releases {
        linked: true,
        ..Releases::default()
    };
    let s = review(&m, &h, &none, &value(), "staging", EFFORT_DAYS);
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
        unread: false,
    };
    let s = review(&m, &h, &unmatched, &value(), "production", EFFORT_DAYS);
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
fn a_solo_audience_is_not_compared_and_a_feature_gives_its_age() {
    let mut v = value();
    v.added_days = [("export".to_owned(), 5)].into();
    let s = review(
        &map(),
        &health(Audience::Solo),
        &releases(),
        &v,
        "production",
        EFFORT_DAYS,
    );
    assert!(s.note.as_deref().unwrap().starts_with("A solo audience"));
    assert!(
        s.features
            .iter()
            .all(|x| x.users_share.is_none() && x.retention.is_none())
    );
    assert_eq!(one(&s, "export").added_days, Some(5));
    assert_eq!(one(&s, "assistant").stage.as_deref(), Some("beta"));
}

#[test]
fn a_feature_s_age_is_known_only_after_a_version_without_it() {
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
    let renamed_now = added(
        &[at(1, 40, one), at(2, 35, old), at(3, 10, two)],
        &renamed,
        now,
    );
    assert_eq!(renamed_now, HashMap::from([("export".to_owned(), 35)]));
}

#[test]
fn a_retirement_flag_names_its_feature() {
    assert_eq!(retire_flag("export"), "retire-export");
    assert_eq!(retired_by("retire-export"), Some("export"));
    assert_eq!(retired_by("retire-"), None);
    assert_eq!(retired_by("beta-export"), None);
    // A key too long for a flag gets no plan.
    let long = "a".repeat(60);
    assert!(plan(&long).is_none());
    let p = plan("export").unwrap();
    assert_eq!(p.flag, "retire-export");
    assert!(p.steps[0].contains("`stage: retiring` on `export`"));
}
