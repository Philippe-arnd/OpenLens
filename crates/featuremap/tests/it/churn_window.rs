//! The churn window changed in the text of a map (D-420).

use openlens_featuremap::{parse, with_churn_days};

const MAP: &str = "# The shop's map\nversion: 1\nchurn_after_days: 14   # two weeks\n\n\
    # Who does what\nroles:\n  - key: admin   # the owner\n    match: [admin]\n\
    features:\n  - key: pay\n    name: Pay\n    purpose: 'churn_after_days: 3'\n    \
    entry: { routes: ['/pay'] }\n";

/// Every line but the one changed.
fn others(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|l| !l.starts_with("churn_after_days"))
        .collect()
}

#[test]
fn only_the_value_changes_and_the_comments_stay() {
    for map in [MAP.to_owned(), MAP.replace('\n', "\r\n")] {
        let out = with_churn_days(&map, 30).unwrap();
        assert_eq!(others(&out), others(&map));
        assert!(out.contains("churn_after_days: 30   # two weeks"), "{out}");
        assert_eq!(out.matches("\r\n").count(), map.matches("\r\n").count());
        assert_eq!(parse(&out).map.unwrap().churn_days(), 30);
        // Back: the same text.
        assert_eq!(with_churn_days(&out, 14).unwrap(), map);
    }
}

#[test]
fn a_map_without_the_line_gets_it() {
    let without: String = MAP
        .split_inclusive('\n')
        .filter(|l| !l.starts_with("churn_after_days"))
        .collect();
    let bare = without.replace("version: 1\n", "");
    for map in [without.as_str(), bare.as_str(), "version: 1", ""] {
        let Some(before) = parse(map).map else {
            continue;
        };
        let out = with_churn_days(map, 21).unwrap();
        assert_eq!(others(&out), others(map), "{out}");
        let mut want = before;
        want.churn_after_days = Some(21);
        assert_eq!(parse(&out).map, Some(want), "{out}");
    }
}

#[test]
fn what_cannot_be_changed_is_refused_with_the_reason() {
    let refused = |map: &str, days: u32| with_churn_days(map, days).unwrap_err();
    assert!(refused("features: [", 30).contains("push a corrected one first"));
    assert!(refused("version: 9\n", 30).contains("version"));
    for days in [0, 366] {
        assert!(refused(MAP, days).contains("between 1 and 365"), "{days}");
    }
    // On one line, as JSON: it is not guessed.
    let json = r#"{"version": 1, "churn_after_days": 14, "features": []}"#;
    assert!(parse(json).map.is_some());
    assert!(refused(json, 30).contains("could not be changed in the text"));
}
