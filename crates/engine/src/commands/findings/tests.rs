use super::*;
use crate::findings::Number;

fn words(conclusion: &str) -> Words {
    Words {
        conclusion: conclusion.into(),
        reason: "Errors rose from 2% to 9% on 300 sessions a side.".into(),
        ..Words::default()
    }
}

#[test]
fn a_conclusion_out_of_the_list_is_refused_with_the_valid_ones() {
    let e = check(Kind::Release, &words("awful"))
        .unwrap_err()
        .to_string();
    for c in Kind::Release.conclusions() {
        assert!(e.contains(c), "{e}");
    }
    assert!(check(Kind::Release, &words("regressed")).is_ok());
    let silent = Words {
        reason: " \n ".into(),
        ..words("regressed")
    };
    assert!(check(Kind::Release, &silent).is_err(), "a reason is needed");
    let urgent = Words {
        priority: Some("now".into()),
        ..words("regressed")
    };
    assert!(check(Kind::Release, &urgent).is_err());
}

#[test]
fn a_read_is_named_never_a_figure_and_belongs_to_its_subject() {
    let named = |r: &[&str], k| {
        let r: Vec<String> = r.iter().map(|s| (*s).to_owned()).collect();
        reads::parse(&r, k)
    };
    // Without a read, the one about the subject.
    assert_eq!(named(&[], Kind::Release).unwrap(), [Read::Release]);
    assert_eq!(
        named(&["", "kpis", "kpis"], Kind::App).unwrap(),
        [Read::Kpis]
    );
    assert_eq!(
        named(&["kpi:error_rate"], Kind::App).unwrap(),
        [Read::Kpi("error_rate".into())]
    );
    // An account's numbers are read for a finding about it only.
    assert!(named(&["account"], Kind::App).is_err());
    let e = named(&["errors went up 40%"], Kind::App)
        .unwrap_err()
        .to_string();
    assert!(e.contains("kpis"), "{e}");
    let many: Vec<String> = (0..9).map(|i| format!("goal:{i}")).collect();
    assert!(reads::parse(&many, Kind::App).is_err());
}

#[test]
fn only_the_numbers_of_an_answer_are_kept() {
    let v = serde_json::json!({
        "errors": { "sessions": 40, "with_errors": 4, "note": "names a page" },
        "active_share": 0.5,
        "groups": [{ "element": "Pay", "sessions": 9 }],
        "p75": null,
    });
    let mut out: Vec<Number> = Vec::new();
    reads::leaves("feature_health", "", &v, &mut out);
    let labels: Vec<&str> = out.iter().map(|n| n.label.as_str()).collect();
    assert_eq!(out.len(), 3, "{labels:?}");
    assert!(labels.contains(&"errors with errors"), "{labels:?}");
    assert!(out.iter().any(|n| n.share && n.label == "active share"));
}
