//! Product memory (#1092, D-235): a decision is never lost, `learnings`
//! filters and bounds, and a prediction is made once, before the change
//! ships.

use openlens_engine::commands::actions::{self, ApproveInput, DismissInput, ProposeInput};
use openlens_engine::commands::learnings::predictions::{Direction, Prediction};
use openlens_engine::commands::learnings::{self, LIMIT, Learnings, ListInput};
use openlens_engine::commands::{Caller, Command, Error, Host, tickets};
use openlens_meta::Project;

use super::next_actions::{NOTED, Shop};

const MAP: &str = "outcomes:\n  - key: buy\n    name: People buy what they came for\n    measure: success:checkout\nfeatures:\n  - key: checkout\n    name: Checkout\n    success: order_placed\n    serves: [buy]\n  - key: search\n    name: Search\n";

fn shop() -> (Shop, Project, String) {
    let (mut h, p) = Shop::new();
    h.map = openlens_featuremap::parse(MAP).map;
    let id = actions::id_of(&p.id, "finding", NOTED);
    (h, p, id)
}

async fn dismiss(h: &Shop, p: &Project, id: &str, reason: &str) {
    let input = DismissInput {
        project: p.id.clone(),
        id: id.into(),
        reason: reason.into(),
        seen: None,
    };
    actions::Dismiss::run(h, &Caller::default(), input)
        .await
        .unwrap();
}

fn approve(p: &Project, id: &str, prediction: Option<Prediction>) -> ApproveInput {
    ApproveInput {
        project: p.id.clone(),
        id: id.into(),
        host: String::new(),
        prediction,
        seen: None,
    }
}

async fn read(h: &Shop, input: ListInput) -> Result<Learnings, Error> {
    learnings::List::run(h, &Caller::default(), input).await
}

fn of(p: &Project) -> ListInput {
    ListInput {
        project: p.id.clone(),
        ..ListInput::default()
    }
}

#[tokio::test]
async fn every_dismissal_keeps_its_reason() {
    let (h, p, id) = shop();
    dismiss(&h, &p, &id, "The redesign ships first").await;
    actions::Approve::run(&h, &Caller::default(), approve(&p, &id, None))
        .await
        .unwrap();
    dismiss(&h, &p, &id, "Too few buyers to tell").await;
    // The actions forget (pruned past their limit): the memory does not.
    h.meta()
        .set_project_setting(&p.id, "actions", "[]")
        .unwrap();

    let all = read(&h, of(&p)).await.unwrap();
    let why: Vec<&str> = all.dismissed.iter().map(|d| d.reason.as_str()).collect();
    assert_eq!(why, ["Too few buyers to tell", "The redesign ships first"]);
    assert_eq!(all.decided.len(), 1, "the approval");

    // By feature, outcome and text.
    let by = |feature: Option<&str>, outcome: Option<&str>, search: Option<&str>| ListInput {
        feature: feature.map(str::to_owned),
        outcome: outcome.map(str::to_owned),
        search: search.map(str::to_owned),
        ..of(&p)
    };
    for (input, n) in [
        (by(Some("checkout"), None, None), 2),
        (by(Some("search"), None, None), 0),
        (by(None, Some("buy"), None), 2),
        (by(None, None, Some("REDESIGN")), 1),
        (by(Some("search"), None, Some("redesign")), 0),
    ] {
        let got = read(&h, input.clone()).await.unwrap();
        assert_eq!(got.dismissed.len(), n, "{input:?}");
    }
    for bad in [
        by(None, Some("nope"), None),
        by(None, None, Some(&"x".repeat(101))),
    ] {
        assert!(matches!(read(&h, bad).await, Err(Error::Invalid(_))));
    }
}

/// A dismissal stored before the journal existed is kept when the next
/// decision replaces it.
#[tokio::test]
async fn a_decision_from_before_the_journal_is_kept() {
    let (h, p, id) = shop();
    let old = serde_json::json!([{ "id": id, "since": "2026-01-01",
        "finding": {"kind": "insight", "subject": "friction:checkout", "title": "Checkouts",
            "evidence": [], "links": [], "impact": 0.5, "confidence": 0.5},
        "dismissed": {"until": "2026-01-31", "reason": "Not this quarter"} }]);
    h.meta()
        .set_project_setting(&p.id, "actions", &old.to_string())
        .unwrap();
    let seen = read(&h, of(&p)).await.unwrap();
    assert_eq!(seen.dismissed[0].day, "2026-01-01");
    actions::Approve::run(&h, &Caller::default(), approve(&p, &id, None))
        .await
        .unwrap();
    let seen = read(&h, of(&p)).await.unwrap();
    assert_eq!(seen.dismissed.len(), 1);
    assert_eq!(seen.dismissed[0].reason, "Not this quarter");
    assert_eq!(seen.decided.len(), 1);
}

#[tokio::test]
async fn the_answer_is_bounded() {
    let (h, p, id) = shop();
    for i in 0..LIMIT + 2 {
        dismiss(&h, &p, &id, &format!("reason {i}")).await;
    }
    let all = read(&h, of(&p)).await.unwrap();
    assert_eq!((all.dismissed.len(), all.dismissed_more), (LIMIT, 2));
    assert_eq!(all.dismissed[0].reason, format!("reason {}", LIMIT + 1));
}

#[tokio::test]
async fn a_prediction_is_made_once_and_before_the_change_is_closed() {
    let (h, p, id) = shop();
    let sure = |confidence: f64| {
        Some(Prediction {
            direction: Direction::Improve,
            size: Some(0.05),
            confidence,
        })
    };
    let propose = |prediction| ProposeInput {
        project: p.id.clone(),
        id: id.clone(),
        note: None,
        prediction,
        host: String::new(),
        ..ProposeInput::default()
    };
    let me = Caller::default();
    for _ in 0..2 {
        // The same one again changes nothing.
        actions::Propose::run(&h, &me, propose(sure(0.7)))
            .await
            .unwrap();
    }
    assert!(
        actions::Propose::run(&h, &me, propose(sure(0.9)))
            .await
            .is_err(),
        "never replaced"
    );
    // The person has their own.
    actions::Approve::run(&h, &me, approve(&p, &id, sure(0.2)))
        .await
        .unwrap();
    assert_eq!(h.meta().predictions(&p.id).unwrap().len(), 2);

    let record = |closed: Option<String>, prediction| tickets::RecordInput {
        project: p.id.clone(),
        kind: "finding".into(),
        subject: NOTED.into(),
        url: "https://tracker.example/acme/shop/issues/42".into(),
        number: None,
        flag: None,
        closed,
        prediction,
        host: String::new(),
    };
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let late = tickets::Record::run(&h, &me, record(Some(today), sure(0.7))).await;
    assert!(late.is_err(), "it is already closed");
    assert!(
        tickets::Record::run(&h, &me, record(None, None))
            .await
            .is_ok()
    );

    let all = read(&h, of(&p)).await.unwrap();
    assert_eq!(all.tried.len(), 1);
    assert_eq!(all.tried[0].feature.as_deref(), Some("checkout"));
    assert_eq!(all.tried[0].predictions.len(), 2);
    assert!(
        all.tried[0]
            .predictions
            .iter()
            .all(|x| x.happened.is_none())
    );
    assert!(all.calibration.iter().all(|c| c.brier.is_none()));
}

/// A decision that is stored is no failure when the memory cannot keep it:
/// the answer has the new state, and says what was not kept (#1277).
#[tokio::test]
async fn a_stored_decision_says_what_was_not_kept_beside_it() {
    let (h, p, id) = shop();
    h.meta().lose_table_for_tests("decisions").unwrap();
    let ask = actions::AskInput {
        project: p.id.clone(),
        id: id.clone(),
        note: "Which browsers?".into(),
        seen: None,
    };
    let asked = actions::AskMore::run(&h, &Caller::default(), ask).await;
    let approved = actions::Approve::run(&h, &Caller::default(), approve(&p, &id, None)).await;
    let input = DismissInput {
        project: p.id.clone(),
        id: id.clone(),
        reason: "Not now".into(),
        seen: None,
    };
    let dismissed = actions::Dismiss::run(&h, &Caller::default(), input).await;
    for (done, state) in [
        (asked, actions::State::NeedsEvidence),
        (approved, actions::State::Approved),
        (dismissed, actions::State::Dismissed),
    ] {
        let a = done.unwrap();
        assert_eq!(a.state, state);
        let lost = a.unkept.unwrap();
        assert!(lost.contains("product memory"), "{lost}");
    }
    // Once the memory works again, nothing is said.
    h.meta().find_table_for_tests("decisions").unwrap();
    let again = actions::Approve::run(&h, &Caller::default(), approve(&p, &id, None)).await;
    assert_eq!(again.unwrap().unkept, None);
}
