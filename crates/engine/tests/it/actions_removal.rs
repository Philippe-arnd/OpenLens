//! A proposal to remove a feature (D-385): approved, its ticket is a removal
//! and belongs to the same action.

use openlens_engine::commands::actions::{
    self, Action, ApproveInput, NextInput, ProposeInput, State,
};
use openlens_engine::commands::learnings::{self, Learnings};
use openlens_engine::commands::{Caller, Command, Error, Host, tickets};
use openlens_meta::Project;
use openlens_meta::findings::{FindingSubject, FindingVersion};

use super::next_actions::{NOTED, Shop};

const URL: &str = "https://tracker.example/acme/shop/issues/42";

/// A shop with `checkout` in its map, and the id of the action on it.
fn shop() -> (Shop, Project, String) {
    let (mut h, p) = Shop::new();
    h.map = openlens_featuremap::parse(
        "features:\n  - key: checkout\n    name: Checkout\n    success: order_placed\n",
    )
    .map;
    let id = actions::id_of(&p.id, "finding", NOTED);
    (h, p, id)
}

async fn propose(h: &Shop, p: &Project, id: &str) -> Result<Action, Error> {
    let input = ProposeInput {
        project: p.id.clone(),
        id: id.into(),
        title: Some("Remove Checkout?".into()),
        retire: true,
        ..ProposeInput::default()
    };
    actions::Propose::run(h, &Caller::default(), input).await
}

async fn record(h: &Shop, p: &Project, kind: &str, subject: &str) -> tickets::Ticket {
    let input = tickets::RecordInput {
        project: p.id.clone(),
        kind: kind.into(),
        subject: subject.into(),
        url: URL.into(),
        number: None,
        flag: None,
        closed: None,
        prediction: None,
        host: String::new(),
    };
    let r = tickets::Record::run(h, &Caller::default(), input).await;
    r.unwrap()
}

/// Say that every recorded ticket shipped, then read what was learned.
async fn shipped(h: &Shop, p: &Project) -> Learnings {
    let read = h.meta().project_setting(&p.id, "tickets").unwrap().unwrap();
    let mut all: serde_json::Value = serde_json::from_str(&read).unwrap();
    for t in all.as_array_mut().unwrap() {
        t["shipped_in"] = "v2|2026-12-20".into();
    }
    h.meta()
        .set_project_setting(&p.id, "tickets", &all.to_string())
        .unwrap();
    let input = learnings::ListInput {
        project: p.id.clone(),
        ..learnings::ListInput::default()
    };
    let r = learnings::List::run(h, &Caller::default(), input).await;
    r.unwrap()
}

#[tokio::test]
async fn an_approved_removal_is_one_ticket_under_the_id_of_the_action() {
    let (h, p, id) = shop();
    let a = propose(&h, &p, &id).await.unwrap();
    assert_eq!(a.state, State::Proposed);
    let r = a.removes.as_ref().unwrap();
    assert_eq!(
        (r.feature.as_str(), r.name.as_str()),
        ("checkout", "Checkout")
    );
    assert_eq!((r.value_days, r.effort_days), (30, 60));
    // No repository is linked: said, not guessed.
    assert!(r.effort.is_none() && r.effort_unknown.is_some(), "{r:?}");
    let draft = a.draft.unwrap();
    for says in ["retire-checkout", "`stage: retiring`", id.as_str()] {
        assert!(draft.contains(says), "{says}: {draft}");
    }

    let input = ApproveInput {
        project: p.id.clone(),
        id: id.clone(),
        host: String::new(),
        prediction: None,
        seen: Some(a.mark),
    };
    let approved = actions::Approve::run(&h, &Caller::default(), input).await;
    assert_eq!(approved.unwrap().state, State::Approved);

    // As the action names it, and as the steps of a removal name it.
    for (kind, subject) in [("finding", NOTED), ("retire", "checkout")] {
        let t = record(&h, &p, kind, subject).await;
        assert_eq!((t.fp.as_str(), t.kind.as_str()), (id.as_str(), "retire"));
        assert_eq!(t.flag.as_deref(), Some("retire-checkout"));
        assert_eq!(t.metric.as_deref(), Some("task_completion"));
    }
    let list = NextInput {
        project: p.id.clone(),
        state: None,
    };
    let next = actions::Next::run(&h, &Caller::default(), list).await;
    let ours = next.unwrap().actions;
    assert_eq!(ours.len(), 1, "one line, not two: {ours:?}");
    assert!(ours[0].id == id && ours[0].ticket.is_some(), "{ours:?}");
    let l = shipped(&h, &p).await;
    assert_eq!(l.tried.len(), 1);
    let gone: Vec<&str> = l.retired.iter().map(|r| r.feature.as_str()).collect();
    assert_eq!(gone, ["checkout"]);
}

/// Until a person approves the removal, a ticket recorded for the finding is
/// the one of the finding.
#[tokio::test]
async fn a_removal_nobody_approved_changes_no_ticket() {
    let (h, p, id) = shop();
    propose(&h, &p, &id).await.unwrap();
    let t = record(&h, &p, "finding", NOTED).await;
    assert_eq!((t.kind.as_str(), t.flag), ("finding", None));
    assert_eq!(t.metric.as_deref(), Some("success:checkout"));
}

#[tokio::test]
async fn only_a_finding_about_a_feature_asks_to_remove_one() {
    let (h, p, _) = shop();
    let said = serde_json::json!({
        "conclusion": "problem", "reason": "Fewer sessions.", "next_step": "Look at it.",
    });
    h.meta()
        .record_finding(
            &p.id,
            FindingSubject {
                kind: "app",
                subject: "",
                environment: "production",
                alone: false,
            },
            &FindingVersion {
                at: chrono::Utc::now().timestamp(),
                author: "agent".into(),
                json: said.to_string(),
            },
        )
        .unwrap();
    let app = actions::id_of(&p.id, "finding", "2");
    let refused = propose(&h, &p, &app).await;
    assert!(
        matches!(&refused, Err(Error::Invalid(m)) if m.starts_with("retire:")),
        "{refused:?}"
    );
    // Nor one about a feature that left the map.
    let (mut h, p2, _) = shop();
    h.map = openlens_featuremap::parse("features:\n  - key: search\n    name: Search\n").map;
    let refused = propose(&h, &p2, &actions::id_of(&p2.id, "finding", NOTED)).await;
    assert!(
        matches!(&refused, Err(Error::Invalid(m)) if m.starts_with("retire:")),
        "{refused:?}"
    );
}

/// A removal recorded as before 0.21, without a proposal.
#[tokio::test]
async fn a_removal_recorded_the_old_way_is_still_counted() {
    let (h, p, id) = shop();
    let t = record(&h, &p, "retire", "checkout").await;
    assert_ne!(t.fp, id);
    assert_eq!(t.flag.as_deref(), Some("retire-checkout"));
    assert_eq!(shipped(&h, &p).await.retired.len(), 1);
}
