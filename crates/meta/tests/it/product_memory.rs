//! Product memory (#1092, D-235): decisions are added, never replaced; a
//! prediction is stored once per author and attempt; both go with their
//! project.

use openlens_meta::Meta;
use openlens_meta::product_memory::{DecisionRow, PredictionRow};

#[test]
fn decisions_add_up_and_a_prediction_is_stored_once() {
    let m = Meta::in_memory().unwrap();
    let p = m.create_project("shop", None).unwrap().id;
    let other = m.create_project("blog", None).unwrap().id;
    let decided = |at: i64, reason: &str| DecisionRow {
        at,
        fp: "f1".into(),
        kind: "insight".into(),
        subject: "friction:checkout".into(),
        feature: None,
        title: "Checkouts".into(),
        decision: "dismissed".into(),
        reason: reason.into(),
    };
    m.add_decision(&p, &decided(10, "first")).unwrap();
    m.add_decision(&p, &decided(20, "second")).unwrap();
    let why: Vec<String> = m
        .decisions(&p)
        .unwrap()
        .into_iter()
        .map(|d| d.reason)
        .collect();
    assert_eq!(why, ["second", "first"]);

    let predicted = PredictionRow {
        fp: "f1".into(),
        author: "agent".into(),
        attempt: 0,
        at: 10,
        direction: "improve".into(),
        size: Some(0.05),
        confidence: 0.7,
    };
    assert!(m.add_prediction(&p, &predicted).unwrap());
    let again = PredictionRow {
        confidence: 0.1,
        ..predicted.clone()
    };
    assert!(!m.add_prediction(&p, &again).unwrap());
    assert_eq!(m.predictions(&p).unwrap(), std::slice::from_ref(&predicted));
    // Only this author's, on this finding, since then (D-382).
    for (fp, author, since) in [("f1", "person", 0), ("f2", "agent", 0), ("f1", "agent", 11)] {
        m.remove_predictions(&p, fp, author, since).unwrap();
        assert_eq!(m.predictions(&p).unwrap().len(), 1, "{fp} {author}");
    }
    m.remove_predictions(&p, "f1", "agent", 10).unwrap();
    assert!(m.predictions(&p).unwrap().is_empty());
    assert!(m.add_prediction(&p, &predicted).unwrap());
    assert!(m.decisions(&other).unwrap().is_empty());
    assert!(m.predictions(&other).unwrap().is_empty());

    assert!(m.delete_project(&p).unwrap());
    assert!(m.decisions(&p).unwrap().is_empty());
    assert!(m.predictions(&p).unwrap().is_empty());
}
