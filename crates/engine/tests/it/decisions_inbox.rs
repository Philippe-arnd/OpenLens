//! The decisions inbox (#1091, D-236): a few decisions at a time, a
//! request for more that the agent reads and answers, and the recorded
//! findings that ask for something.

use openlens_engine::commands::actions::{
    self, AskInput, INBOX, Inbox, NextInput, Offer, ProposeInput, State,
};
use openlens_engine::commands::{Caller, Command, Error, Host};
use openlens_meta::Project;
use openlens_meta::findings::{FindingSubject, FindingVersion};

use super::next_actions::Shop;

fn conclude(h: &Shop, p: &Project, kind: &str, subject: &str, said: &serde_json::Value) {
    h.meta()
        .record_finding(
            &p.id,
            FindingSubject {
                kind,
                subject,
                environment: "production",
                alone: false,
            },
            &FindingVersion {
                at: chrono::Utc::now().timestamp(),
                author: "weekly review".into(),
                json: said.to_string(),
            },
        )
        .unwrap();
}

fn problem(reason: &str) -> serde_json::Value {
    serde_json::json!({"conclusion": "problem", "reason": reason, "priority": "high",
        "next_step": "Shorten the form."})
}

async fn inbox(h: &Shop, p: &Project) -> Inbox {
    actions::inbox(h, &p.id).await.unwrap()
}

fn ask(p: &Project, id: &str, note: &str) -> AskInput {
    AskInput {
        project: p.id.clone(),
        id: id.into(),
        note: note.into(),
    }
}

#[tokio::test]
async fn the_agent_reads_what_the_person_asked_and_answers_it() {
    let (h, p) = Shop::new();
    let me = Caller::default();
    let id = actions::id_of(&p.id, "insight", "friction:checkout");
    let empty = actions::AskMore::run(&h, &me, ask(&p, &id, "  ")).await;
    assert!(matches!(empty, Err(Error::Invalid(_))));
    let a = actions::AskMore::run(&h, &me, ask(&p, &id, "Is it all browsers?"))
        .await
        .unwrap();
    assert_eq!(a.state, State::NeedsEvidence);

    // It waits for the agent now, not for the person.
    let seen = inbox(&h, &p).await;
    assert!(seen.waiting.is_empty());
    assert_eq!(seen.decided.first().map(|a| a.id.clone()), Some(id.clone()));
    let input = NextInput {
        project: p.id.clone(),
        state: Some("needs_evidence".into()),
    };
    let next = actions::Next::run(&h, &me, input).await.unwrap().actions;
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].asked.as_ref().unwrap().note, "Is it all browsers?");
    // As the API writes it.
    let json = serde_json::to_value(&next[0]).unwrap();
    assert_eq!(json["state"], "needs_evidence");

    let answer = ProposeInput {
        project: p.id.clone(),
        id: id.clone(),
        note: Some("Only on phones.".into()),
        options: vec![Offer {
            what: "Shorten the form".into(),
            cost: "two days".into(),
        }],
        recommendation: Some("Shorten it.".into()),
        ..ProposeInput::default()
    };
    let too_many = ProposeInput {
        options: vec![answer.options[0].clone(); actions::MAX_OPTIONS + 1],
        ..answer.clone()
    };
    assert!(actions::Propose::run(&h, &me, too_many).await.is_err());
    let a = actions::Propose::run(&h, &me, answer).await.unwrap();
    assert_eq!(a.state, State::Proposed);
    let seen = inbox(&h, &p).await;
    let d = &seen.waiting[0].action;
    assert_eq!(d.case.answers.as_deref(), Some("Is it all browsers?"));
    assert_eq!(d.case.options[0].cost, "two days");
    assert!(d.asked.is_none());

    // The request is remembered with the decisions (#1092).
    let kept = h.meta().decisions(&p.id).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].decision, "asked_more");

    // Decided, there is nothing left to ask about.
    let input = actions::ApproveInput {
        project: p.id.clone(),
        id: id.clone(),
        host: String::new(),
        prediction: None,
    };
    actions::Approve::run(&h, &me, input).await.unwrap();
    assert!(
        actions::AskMore::run(&h, &me, ask(&p, &id, "And tablets?"))
            .await
            .is_err()
    );
    assert_eq!(h.posts(), 0, "approving files nothing (D-166)");
}

#[tokio::test]
async fn the_inbox_never_shows_more_than_its_limit_and_counts_the_rest() {
    let (h, p) = Shop::new();
    for i in 0..INBOX + 2 {
        conclude(&h, &p, "app", "", &problem(&format!("reason {i}")));
    }
    // One that asks for nothing is no decision.
    let quiet = serde_json::json!({"conclusion": "healthy", "reason": "All is well."});
    conclude(&h, &p, "app", "", &quiet);
    // The low card, proposed, comes before the findings.
    let id = actions::id_of(&p.id, "insight", "friction:checkout");
    let input = ProposeInput {
        project: p.id.clone(),
        id: id.clone(),
        ..ProposeInput::default()
    };
    actions::Propose::run(&h, &Caller::default(), input)
        .await
        .unwrap();
    let seen = inbox(&h, &p).await;
    assert_eq!((seen.waiting.len(), seen.more), (INBOX, 3));
    assert_eq!(seen.waiting[0].action.id, id);
    assert!(
        seen.waiting[1..]
            .iter()
            .all(|d| d.action.finding.kind == "finding")
    );
}

#[tokio::test]
async fn a_recorded_finding_becomes_a_ticket_and_never_names_an_account() {
    let (h, p) = Shop::new();
    conclude(&h, &p, "app", "", &problem("Half of them leave."));
    let risk = serde_json::json!({"conclusion": "at_risk", "reason": "Duo stopped.",
        "priority": "high"});
    conclude(&h, &p, "account", "Duo", &risk);
    let seen = inbox(&h, &p).await;
    let shown = serde_json::to_string(&seen).unwrap();
    assert!(shown.contains("Half of them leave."), "{shown}");
    assert!(!shown.contains("Duo"), "{shown}");

    let finding = seen
        .waiting
        .iter()
        .find(|d| d.action.finding.title.contains("problem"))
        .unwrap();
    let input = ProposeInput {
        project: p.id.clone(),
        id: finding.action.id.clone(),
        ..ProposeInput::default()
    };
    let a = actions::Propose::run(&h, &Caller::default(), input)
        .await
        .unwrap();
    let md = a.draft.unwrap();
    assert!(md.contains("Half of them leave.") && md.contains("Shorten the form."));
}
