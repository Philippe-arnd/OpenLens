//! Undoing a decision on a next action (D-382): the action is as it was
//! before, the journal keeps every line, and what was undone counts as no
//! decision.

use openlens_engine::commands::actions::{
    self, Action, ApproveInput, DismissInput, ProposeInput, State, Undo, UndoInput,
};
use openlens_engine::commands::learnings::predictions::{Direction, Prediction};
use openlens_engine::commands::learnings::{self, Choice, Learnings};
use openlens_engine::commands::{Caller, Command, Error, Host, tickets};
use openlens_meta::Project;

use super::next_actions::{NOTED, Shop};

fn shop() -> (Shop, Project, String) {
    let (h, p) = Shop::new();
    let id = actions::id_of(&p.id, "finding", NOTED);
    (h, p, id)
}

async fn approve(h: &Shop, p: &Project, id: &str, prediction: Option<Prediction>) -> Action {
    let input = ApproveInput {
        project: p.id.clone(),
        id: id.into(),
        host: String::new(),
        prediction,
        seen: None,
    };
    let r = actions::Approve::run(h, &Caller::default(), input).await;
    r.unwrap()
}

async fn dismiss(h: &Shop, p: &Project, id: &str, reason: &str) -> Action {
    let input = DismissInput {
        project: p.id.clone(),
        id: id.into(),
        reason: reason.into(),
        seen: None,
    };
    let r = actions::Dismiss::run(h, &Caller::default(), input).await;
    r.unwrap()
}

async fn propose(h: &Shop, p: &Project, id: &str, prediction: Option<Prediction>) -> Action {
    let input = ProposeInput {
        project: p.id.clone(),
        id: id.into(),
        note: Some("Shorten the form".into()),
        prediction,
        ..ProposeInput::default()
    };
    let r = actions::Propose::run(h, &Caller::default(), input).await;
    r.unwrap()
}

/// Undo the decision that `a` shows.
async fn undo(h: &Shop, p: &Project, a: &Action) -> Result<Action, Error> {
    let input = UndoInput {
        project: p.id.clone(),
        id: a.id.clone(),
        decision: a.last_decision.as_ref().unwrap().id.clone(),
    };
    Undo::run(h, &Caller::default(), input).await
}

fn kept(h: &Shop, p: &Project) -> serde_json::Value {
    let json = h.meta().project_setting(&p.id, "actions").unwrap();
    serde_json::from_str(json.as_deref().unwrap_or("[]")).unwrap()
}

async fn learned(h: &Shop, p: &Project) -> Learnings {
    let input = learnings::ListInput {
        project: p.id.clone(),
        ..learnings::ListInput::default()
    };
    let r = learnings::List::run(h, &Caller::default(), input).await;
    r.unwrap()
}

/// What waits for a person, in order: the id and the mark of each.
async fn waiting(h: &Shop, p: &Project) -> Vec<(String, String)> {
    let all = actions::inbox(h, &p.id).await.unwrap().waiting;
    let one = |d: actions::Decision| (d.action.id, d.action.mark);
    all.into_iter().map(one).collect()
}

fn sure(confidence: f64) -> Option<Prediction> {
    Some(Prediction {
        direction: Direction::Improve,
        size: None,
        confidence,
    })
}

fn invalid<T>(r: &Result<T, Error>, says: &str) -> bool {
    matches!(r, Err(Error::Invalid(m)) if m.contains(says))
}

#[tokio::test]
async fn an_undone_decision_leaves_the_action_as_it_was() {
    let (h, p, id) = shop();
    // Nobody did anything yet, then an agent proposed.
    for proposed in [false, true] {
        if proposed {
            propose(&h, &p, &id, None).await;
        }
        let (before, order) = (kept(&h, &p), waiting(&h, &p).await);
        for decided in ["approve", "dismiss"] {
            let a = match decided {
                "approve" => approve(&h, &p, &id, None).await,
                _ => dismiss(&h, &p, &id, "Not now").await,
            };
            assert_ne!(kept(&h, &p), before, "{decided}");
            assert!(waiting(&h, &p).await.is_empty(), "{decided}");
            let back = undo(&h, &p, &a).await.unwrap();
            assert!(back.last_decision.is_none() && back.unkept.is_none());
            assert_eq!(kept(&h, &p), before, "{decided}");
            assert_eq!(waiting(&h, &p).await, order, "{decided}");
            let again = undo(&h, &p, &a).await;
            assert!(invalid(&again, "no decision"), "{again:?}");
        }
    }
}

#[tokio::test]
async fn what_was_undone_is_no_decision_any_more() {
    let (h, p, id) = shop();
    let a = dismiss(&h, &p, &id, "Too early").await;
    undo(&h, &p, &a).await.unwrap();
    let all = learned(&h, &p).await;
    assert!(all.dismissed.is_empty() && all.decided.is_empty());
    approve(&h, &p, &id, None).await;
    let lines = h.meta().decisions(&p.id).unwrap();
    let words: Vec<&str> = lines.iter().map(|d| d.decision.as_str()).collect();
    assert_eq!(words, ["approved", "undone", "dismissed"], "none is lost");
    let all = learned(&h, &p).await;
    assert!(all.dismissed.is_empty());
    assert_eq!(all.decided.len(), 1);
    assert_eq!(all.decided[0].decision, Choice::Approved);
}

/// What the person expected goes with their approval; what the agent
/// expected came with its proposal.
#[tokio::test]
async fn the_prediction_of_an_undone_approval_goes_with_it() {
    let (h, p, id) = shop();
    propose(&h, &p, &id, sure(0.7)).await;
    let a = approve(&h, &p, &id, sure(0.2)).await;
    assert_eq!(h.meta().predictions(&p.id).unwrap().len(), 2);
    undo(&h, &p, &a).await.unwrap();
    let left = h.meta().predictions(&p.id).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].author, "agent");
    // The agent predicted this change once; the person decides again.
    approve(&h, &p, &id, sure(0.9)).await;
    let left = h.meta().predictions(&p.id).unwrap();
    assert_eq!(left.len(), 2);
    assert!((left[1].confidence - 0.9).abs() < 1e-9);
    let all = learned(&h, &p).await;
    assert!(all.calibration.iter().all(|c| c.judged == 0));
}

#[tokio::test]
async fn a_decision_that_someone_replaced_is_not_undone() {
    let (h, p, id) = shop();
    let mine = approve(&h, &p, &id, None).await;
    let theirs = dismiss(&h, &p, &id, "Not this month").await;
    let before = kept(&h, &p);
    let r = undo(&h, &p, &mine).await;
    assert!(invalid(&r, "Another decision"), "{r:?}");
    assert_eq!(kept(&h, &p), before);
    // Undoing theirs gives mine back.
    let back = undo(&h, &p, &theirs).await.unwrap();
    assert_eq!(back.state, State::Approved);
}

#[tokio::test]
async fn an_approval_stands_once_its_issue_is_recorded() {
    let (h, p, id) = shop();
    let a = approve(&h, &p, &id, None).await;
    let url = "https://tracker.example/acme/shop/issues/42";
    let input = tickets::RecordInput {
        project: p.id.clone(),
        kind: "finding".into(),
        subject: NOTED.into(),
        url: url.into(),
        number: None,
        flag: None,
        closed: None,
        prediction: None,
        host: String::new(),
    };
    tickets::Record::run(&h, &Caller::default(), input)
        .await
        .unwrap();
    let r = undo(&h, &p, &a).await;
    assert!(invalid(&r, url), "{r:?}");
    let seen = actions::inbox(&h, &p.id).await.unwrap();
    assert!(seen.decided[0].last_decision.is_none(), "not offered");
}

/// A record written before 0.21 says nothing of what a decision replaced.
#[tokio::test]
async fn a_decision_from_before_has_no_id_and_can_be_undone() {
    let (h, p, id) = shop();
    dismiss(&h, &p, &id, "Not now").await;
    let mut old = kept(&h, &p);
    old[0].as_object_mut().unwrap().remove("last");
    let store = |v: &serde_json::Value| {
        h.meta()
            .set_project_setting(&p.id, "actions", &v.to_string())
            .unwrap();
    };
    store(&old);
    let input = || UndoInput {
        project: p.id.clone(),
        id: id.clone(),
        decision: String::new(),
    };
    let a = Undo::run(&h, &Caller::default(), input()).await.unwrap();
    assert_eq!(a.state, State::New);
    // One that is over hides nothing.
    old[0]["dismissed"]["until"] = "2026-01-31".into();
    store(&old);
    let r = Undo::run(&h, &Caller::default(), input()).await;
    assert!(invalid(&r, "is over"), "{r:?}");
}
