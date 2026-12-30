//! What waits on a feature in the handbook (#1442): what the inbox of
//! decisions shows for it.

use openlens_engine::commands::actions::{self, DismissInput};
use openlens_engine::commands::features::{Handbook, HandbookInput};
use openlens_engine::commands::{Caller, Command, Host};
use openlens_engine::handbook;
use openlens_meta::Project;

use super::next_actions::{NOTED, Shop};
use super::*;

async fn book(h: &Shop, p: &Project) -> handbook::Handbook {
    let input = HandbookInput {
        project: p.id.clone(),
        environment: None,
    };
    Handbook::run(h, &Caller::default(), input).await.unwrap()
}

/// What waits on the first feature, and its number of goals.
async fn first(h: &Shop, p: &Project) -> (Option<usize>, Option<usize>) {
    let b = book(h, p).await;
    let e = &b.areas[0].features[0];
    (e.waiting, e.goals.as_ref().map(Vec::len))
}

#[tokio::test]
async fn a_feature_says_how_many_decisions_wait_on_it() {
    let (mut h, p) = Shop::new();
    // The finding was written under the former key of the feature.
    let map =
        "features:\n  - key: pay\n    name: Pay\n    renamed_from: [checkout]\n    success: paid\n";
    h.map = parse(map).map;
    let goal = |id: &str, ended: serde_json::Value| {
        serde_json::json!({"id": id, "kpi": "success:pay", "target": 0.8, "up": true,
            "deadline": "2026-12-01", "baseline": 0.5, "created": "2026-11-01", "ended": ended})
    };
    let missed = serde_json::json!({"day": "2026-12-01", "value": 0.6, "reached": false});
    let goals = serde_json::json!([goal("over", missed), goal("runs", serde_json::Value::Null)]);
    h.meta()
        .set_project_setting(&p.id, "goals", &goals.to_string())
        .unwrap();
    // The finding, and the goal that ended below its target.
    assert_eq!(first(&h, &p).await, (Some(2), Some(1)));

    let dismiss = DismissInput {
        project: p.id.clone(),
        id: actions::id_of(&p.id, "finding", NOTED),
        reason: "Not now".into(),
        seen: None,
    };
    actions::Dismiss::run(&h, &Caller::default(), dismiss)
        .await
        .unwrap();
    assert_eq!(first(&h, &p).await, (Some(1), Some(1)));
}

#[tokio::test]
async fn goals_and_decisions_that_cannot_be_read_leave_the_rest() {
    let (mut h, p) = Shop::new();
    h.map = parse("features:\n  - key: pay\n    name: Pay\n").map;
    for setting in ["goals", "actions"] {
        h.meta()
            .set_project_setting(&p.id, setting, "not a list")
            .unwrap();
    }
    assert_eq!(first(&h, &p).await, (None, None));
    let b = book(&h, &p).await;
    assert_eq!(b.features, 1);
    assert!(
        b.notes
            .iter()
            .any(|n| n.contains("goals could not be read"))
    );
}
