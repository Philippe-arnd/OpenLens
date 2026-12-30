use openlens_meta::findings::{FindingSubject, FindingVersion};
use openlens_meta::product_memory::PredictionRow;

use super::predictions::{Author, Prediction, brier, ready};
use super::*;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// A project with one recorded ticket per name.
fn project(fps: &[String]) -> (Meta, String) {
    let meta = Meta::in_memory().unwrap();
    let p = meta.create_project("shop", None).unwrap().id;
    let all: Vec<serde_json::Value> = fps
        .iter()
        .map(|fp| {
            // As a ticket was stored before this memory existed.
            serde_json::json!({"fp": fp, "kind": "insight", "subject": "friction:checkout",
                "title": format!("Fix {fp}"), "created": "2026-01-01", "metric": "success:checkout"})
        })
        .collect();
    let json = serde_json::to_string(&all).unwrap();
    meta.set_project_setting(&p, "tickets", &json).unwrap();
    (meta, p)
}

fn predict(meta: &Meta, p: &str, fp: &str, author: &str, at: i64, confidence: f64) {
    let row = PredictionRow {
        fp: fp.into(),
        author: author.into(),
        attempt: 0,
        at,
        direction: "improve".into(),
        size: None,
        confidence,
    };
    assert!(meta.add_prediction(p, &row).unwrap());
}

fn conclude(meta: &Meta, p: &str, fp: &str, at: i64, conclusion: &str) {
    let json = serde_json::json!({"conclusion": conclusion, "reason": "from the numbers"});
    meta.record_finding(
        p,
        FindingSubject {
            kind: "ticket",
            subject: fp,
            environment: "production",
            alone: true,
        },
        &FindingVersion {
            at,
            author: "weekly review".into(),
            json: json.to_string(),
        },
    )
    .unwrap();
}

#[test]
fn a_sure_miss_scores_worse_than_a_sure_hit() {
    assert!(close(brier(&[(0.9, true)]), 0.01));
    assert!(close(brier(&[(0.9, false)]), 0.81));
    assert!(close(brier(&[(0.5, true), (0.5, false)]), 0.25));
}

#[test]
fn calibration_gives_the_score_with_how_many_it_rests_on() {
    const JUDGED: usize = 20;
    let fps: Vec<String> = (0..=JUDGED).map(|i| format!("t{i}")).collect();
    let (meta, p) = project(&fps);
    let now = chrono::Utc::now().timestamp();
    for (i, fp) in fps.iter().enumerate() {
        predict(&meta, &p, fp, "agent", now - 100, 1.0);
        // The first is concluded without enough evidence: never counted.
        let said = match i {
            0 => "not_enough_evidence",
            1 => "worse",
            _ => "improved",
        };
        if i + 1 < fps.len() {
            conclude(&meta, &p, fp, now, said);
        }
    }
    let (_, all) = on_tickets(&meta, &p).unwrap();
    let agents = |all: &[Calibration]| {
        all.iter()
            .find(|c| c.author == Author::Agent)
            .cloned()
            .unwrap()
    };
    assert_eq!(agents(&all).judged, JUDGED - 1);
    assert_eq!(agents(&all).right, JUDGED - 2, "one got worse");
    assert!(close(
        agents(&all).brier.unwrap(),
        1.0 / (JUDGED - 1) as f64
    ));
    let last = fps.last().unwrap();
    conclude(&meta, &p, last, now, "improved");
    let (tried, all) = on_tickets(&meta, &p).unwrap();
    assert_eq!(agents(&all).judged, JUDGED);
    assert!(close(agents(&all).brier.unwrap(), 1.0 / JUDGED as f64));
    assert!(
        all.iter()
            .any(|c| c.author == Author::Person && c.judged == 0 && c.brier.is_none())
    );
    // The ticket holds its prediction next to its conclusion.
    let t = tried.iter().find(|t| t.id == "t1").unwrap();
    assert_eq!(t.conclusion.as_ref().unwrap().conclusion, "worse");
    assert_eq!(t.predictions.first().unwrap().happened, Some(false));
    assert!(t.predictions.first().unwrap().line().contains("(wrong)"));
}

#[test]
fn a_conclusion_older_than_the_prediction_does_not_judge_it() {
    let (meta, p) = project(&["t".into()]);
    let now = chrono::Utc::now().timestamp();
    conclude(&meta, &p, "t", now - 1_000, "improved");
    predict(&meta, &p, "t", "agent", now, 0.9);
    let (_, all) = on_tickets(&meta, &p).unwrap();
    assert!(all.iter().all(|c| c.judged == 0));
}

/// The day a change was closed can be recorded after it: what was
/// predicted later than that day could already read the result.
#[test]
fn a_prediction_made_after_the_change_is_shown_and_never_scored() {
    let now = chrono::Utc::now();
    let day = |back: i64| {
        (now - chrono::Duration::days(back))
            .format("%Y-%m-%d")
            .to_string()
    };
    let shipped = |back: i64| format!("1.2|{}", day(back));
    for (closed, shipped_in, late) in [
        (Some(day(5)), None, true),
        (None, Some(shipped(5)), true),
        // The same day, and later: it was a prediction.
        (Some(day(3)), Some(shipped(2)), false),
        (Some(day(1)), None, false),
        (None, None, false),
    ] {
        let (meta, p) = project(&["t".into()]);
        let ticket = serde_json::json!([{"fp": "t", "kind": "error", "subject": "x",
            "title": "Fix", "created": "2026-01-01", "recorded": true,
            "closed": closed, "shipped_in": shipped_in}]);
        meta.set_project_setting(&p, "tickets", &ticket.to_string())
            .unwrap();
        let at = (now - chrono::Duration::days(3)).timestamp();
        predict(&meta, &p, "t", "agent", at, 1.0);
        conclude(&meta, &p, "t", now.timestamp(), "improved");
        let (tried, all) = on_tickets(&meta, &p).unwrap();
        let judged: usize = all.iter().map(|c| c.judged).sum();
        assert_eq!(judged, usize::from(!late), "{ticket}");
        let seen = &tried[0].predictions[0];
        assert_eq!(seen.late, late, "{ticket}");
        assert_eq!(seen.happened, (!late).then_some(true), "{ticket}");
        assert_eq!(seen.line().contains("not scored"), late, "{ticket}");
    }
}

/// Two tries of one finding (#1146): each keeps its own conclusion, and
/// what OpenLens judged before 0.19 is no conclusion of anyone.
#[test]
fn each_try_has_its_own_conclusion_and_an_old_verdict_is_none() {
    let (meta, p) = project(&["t".into()]);
    let now = chrono::Utc::now().timestamp();
    conclude(&meta, &p, "t", now - 1_000, "worse");
    let id = tickets::load(&meta, &p)[0].concluded.clone().unwrap();
    let again = serde_json::json!([
        {"fp": "old", "kind": "error", "subject": "x", "title": "Old", "created": "2025-12-01",
         "outcome": ["improved", "p = 0.01"], "method": "before_after"},
        {"fp": "t", "kind": "error", "subject": "x", "title": "First", "created": "2026-01-01",
         "outcome": ["worse", "from the numbers"], "concluded":
            {"by": id.by, "at": id.at, "finding": id.finding, "kept": true}},
        {"fp": "t", "kind": "error", "subject": "x", "title": "Second", "created": "2026-01-01",
         "seen_finding": id.finding},
    ]);
    meta.set_project_setting(&p, "tickets", &again.to_string())
        .unwrap();
    let (tried, _) = on_tickets(&meta, &p).unwrap();
    let of = |title: &str| {
        let t = tried.iter().find(|t| t.title == title).unwrap();
        t.conclusion.as_ref().map(|c| c.conclusion.clone())
    };
    assert_eq!(of("First").as_deref(), Some("worse"));
    assert_eq!(of("Second"), None);
    assert_eq!(of("Old"), None);
}

#[test]
fn a_prediction_is_bounded_and_refused_once_the_change_shipped() {
    let (meta, p) = project(&["t".into()]);
    let said = |confidence: f64, size: Option<f64>| Prediction {
        direction: predictions::Direction::Improve,
        size,
        confidence,
    };
    let try_it = |x: Prediction| ready(&meta, &p, "t", Author::Agent, Some(&x));
    for bad in [
        said(1.1, None),
        said(-0.1, None),
        said(f64::NAN, None),
        said(0.5, Some(f64::INFINITY)),
        said(0.5, Some(-1.0)),
    ] {
        assert!(try_it(bad).is_err(), "{bad:?}");
    }
    assert!(try_it(said(0.7, Some(0.05))).unwrap().is_some());
    // An unknown field is refused, not dropped.
    let odd = r#"{"direction":"improve","confidence":0.5,"author":"person"}"#;
    assert!(serde_json::from_str::<Prediction>(odd).is_err());

    let shipped = r#"[{"fp":"t","kind":"error","subject":"x","title":"Fix","created":"2026-01-01","closed":"2026-01-02","shipped_in":"1.2|2026-01-03"}]"#;
    meta.set_project_setting(&p, "tickets", shipped).unwrap();
    assert!(try_it(said(0.7, None)).is_err(), "it already shipped");
    // Its issue was closed without being done (D-278): it is still to come.
    let not_done = r#"[{"fp":"t","kind":"error","subject":"x","title":"Fix","created":"2026-01-01","closed":"2026-01-02","dropped":"not_planned"}]"#;
    meta.set_project_setting(&p, "tickets", not_done).unwrap();
    assert!(try_it(said(0.7, None)).is_ok());
}

#[test]
fn the_feature_comes_from_the_finding_then_from_its_metric() {
    let map = openlens_featuremap::parse(
        "features:\n  - key: checkout\n    name: Checkout\n    renamed_from: [cart]\n",
    )
    .map
    .unwrap();
    let of = |kind: &str, subject: &str, metric: Option<&str>| {
        feature_of(Some(&map), kind, subject, metric)
    };
    assert_eq!(
        of("insight", "churn_point:checkout", None).as_deref(),
        Some("checkout")
    );
    assert_eq!(
        of("map", "dead:cart", None).as_deref(),
        Some("checkout"),
        "a former key"
    );
    assert_eq!(
        of("goal", "g1", Some("success:checkout")).as_deref(),
        Some("checkout")
    );
    assert_eq!(of("error", "abc", Some("error_rate")), None);
}
