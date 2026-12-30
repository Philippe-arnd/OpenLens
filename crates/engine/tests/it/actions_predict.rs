//! A person's prediction after their approval (#1325): the same line as one
//! made with it, and the same rules.

use openlens_engine::commands::actions::{
    self, ApproveInput, Predict, PredictInput, Predicted, Undo, UndoInput,
};
use openlens_engine::commands::learnings::predictions::{Direction, Prediction};
use openlens_engine::commands::{Caller, Command, Error, Host, tickets};
use openlens_meta::Project;

use super::next_actions::{NOTED, Shop};

fn sure(confidence: f64) -> Prediction {
    Prediction {
        direction: Direction::Improve,
        size: Some(0.05),
        confidence,
    }
}

async fn approve(h: &Shop, p: &Project, prediction: Option<Prediction>) -> actions::Action {
    let input = ApproveInput {
        project: p.id.clone(),
        id: actions::id_of(&p.id, "finding", NOTED),
        host: String::new(),
        prediction,
        seen: None,
    };
    let r = actions::Approve::run(h, &Caller::default(), input).await;
    r.unwrap()
}

async fn predict(h: &Shop, p: &Project, person: bool, sure_of: f64) -> Result<Predicted, Error> {
    let caller = Caller {
        session: person,
        ..Caller::default()
    };
    let input = PredictInput {
        project: p.id.clone(),
        id: actions::id_of(&p.id, "finding", NOTED),
        prediction: sure(sure_of),
    };
    Predict::run(h, &caller, input).await
}

fn invalid<T>(r: &Result<T, Error>, says: &str) -> bool {
    matches!(r, Err(Error::Invalid(m)) if m.contains(says))
}

#[tokio::test]
async fn a_prediction_after_the_approval_is_the_line_of_one_made_with_it() {
    let (with, p1) = Shop::new();
    approve(&with, &p1, Some(sure(0.7))).await;
    let (after, p2) = Shop::new();
    let early = predict(&after, &p2, true, 0.7).await;
    assert!(invalid(&early, "Approve this action"), "{early:?}");
    approve(&after, &p2, None).await;
    let said = predict(&after, &p2, true, 0.7).await.unwrap();
    assert_eq!(said.predictions.len(), 1);

    let line = |h: &Shop, p: &Project| {
        let all = h.meta().predictions(&p.id).unwrap();
        assert_eq!(all.len(), 1);
        let r = &all[0];
        let fp = r.fp == actions::id_of(&p.id, "finding", NOTED);
        let of = (r.author.clone(), r.direction.clone(), r.attempt);
        (fp, of, r.size, r.confidence)
    };
    assert_eq!(line(&with, &p1), line(&after, &p2));
}

#[tokio::test]
async fn a_second_one_and_one_by_an_agent_are_refused() {
    let (h, p) = Shop::new();
    approve(&h, &p, None).await;
    let agent = predict(&h, &p, false, 0.7).await;
    assert!(invalid(&agent, "propose_action"), "{agent:?}");
    predict(&h, &p, true, 0.7).await.unwrap();
    let second = predict(&h, &p, true, 0.2).await;
    assert!(invalid(&second, "never replaced"), "{second:?}");
    assert_eq!(h.meta().predictions(&p.id).unwrap().len(), 1);
}

#[tokio::test]
async fn one_made_after_the_ticket_is_closed_is_refused() {
    let (h, p) = Shop::new();
    approve(&h, &p, None).await;
    let input = tickets::RecordInput {
        project: p.id.clone(),
        kind: "finding".into(),
        subject: NOTED.into(),
        url: "https://tracker.example/acme/shop/issues/42".into(),
        number: None,
        flag: None,
        closed: Some(chrono::Utc::now().format("%Y-%m-%d").to_string()),
        prediction: None,
        host: String::new(),
    };
    tickets::Record::run(&h, &Caller::default(), input)
        .await
        .unwrap();
    let late = predict(&h, &p, true, 0.7).await;
    assert!(invalid(&late, "already closed"), "{late:?}");
}

#[tokio::test]
async fn a_person_predicts_again_after_an_undo_and_a_new_approval() {
    let (h, p) = Shop::new();
    let a = approve(&h, &p, None).await;
    predict(&h, &p, true, 0.7).await.unwrap();
    let input = UndoInput {
        project: p.id.clone(),
        id: a.id.clone(),
        decision: a.last_decision.unwrap().id,
    };
    Undo::run(&h, &Caller::default(), input).await.unwrap();
    assert!(h.meta().predictions(&p.id).unwrap().is_empty());
    approve(&h, &p, None).await;
    let said = predict(&h, &p, true, 0.3).await.unwrap();
    assert_eq!(said.predictions.len(), 1);
}
