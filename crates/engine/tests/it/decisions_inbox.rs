//! The decisions inbox (#1091, D-236): a few decisions at a time, a
//! request for more that the agent reads and answers, and the recorded
//! findings that ask for something.

use std::sync::atomic::Ordering;

use openlens_engine::commands::actions::{
    self, AskInput, INBOX, Inbox, NextInput, Offer, ProposeInput, State,
};
use openlens_engine::commands::learnings::predictions::{Direction, Prediction};
use openlens_engine::commands::{Caller, Command, Error, Host};
use openlens_meta::Project;
use openlens_meta::findings::{FindingSubject, FindingVersion};

use super::next_actions::{NOTED, Shop};

fn conclude(h: &Shop, p: &Project, kind: &str, subject: &str, said: &serde_json::Value) {
    conclude_as(h, p, "weekly review", (kind, subject), said);
}

fn conclude_as(
    h: &Shop,
    p: &Project,
    author: &str,
    (kind, subject): (&str, &str),
    said: &serde_json::Value,
) {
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
                author: author.into(),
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
        seen: None,
    }
}

#[tokio::test]
async fn the_agent_reads_what_the_person_asked_and_answers_it() {
    let (h, p) = Shop::new();
    let me = Caller::default();
    let id = actions::id_of(&p.id, "finding", NOTED);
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
        seen: None,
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
    // The one without a priority, proposed, comes before the others.
    let id = actions::id_of(&p.id, "finding", NOTED);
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

/// The agent files the draft as an issue, maybe on a public repository.
#[tokio::test]
async fn a_drafted_ticket_never_names_the_person_who_recorded_the_finding() {
    let (h, p) = Shop::new();
    conclude_as(&h, &p, "Ada Lovelace", ("app", ""), &problem("They leave."));
    // The first finding is the shop's own.
    let id = actions::id_of(&p.id, "finding", "2");
    let a = actions::Propose::run(&h, &Caller::default(), propose(&p, &id))
        .await
        .unwrap();
    assert!(!a.finding.evidence.join(" ").contains("Ada"));
    let md = a.draft.unwrap();
    assert!(md.contains("They leave.") && md.contains("by a team member"));
    assert!(!md.contains("Ada"), "{md}");
}

fn propose(p: &Project, id: &str) -> ProposeInput {
    ProposeInput {
        project: p.id.clone(),
        id: id.into(),
        ..ProposeInput::default()
    }
}

/// A stored record, with `more` of its fields.
fn kept(p: &Project, subject: &str, more: &serde_json::Value) -> serde_json::Value {
    let mut v = serde_json::json!({
        "id": actions::id_of(&p.id, "insight", subject), "since": "2026-01-01",
        "finding": {"kind": "insight", "subject": subject, "title": "Half leave the cart",
            "evidence": ["120 of 240"], "links": ["/p/x/replays"],
            "impact": 0.5, "confidence": 0.5},
    });
    for (k, x) in more.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

fn actions_of(h: &Shop, p: &Project) -> Vec<serde_json::Value> {
    let json = h.meta().project_setting(&p.id, "actions").unwrap().unwrap();
    serde_json::from_str(&json).unwrap()
}

#[tokio::test]
async fn a_decision_taken_while_a_proposal_is_written_stands() {
    let (h, p) = Shop::new();
    // Asked about, so still followed though no finding names it.
    let asked = serde_json::json!({"asked": {"day": "2026-01-02", "note": "Which one?"}});
    let all = serde_json::json!([kept(&p, "friction:checkout", &asked)]);
    h.meta()
        .set_project_setting(&p.id, "actions", &all.to_string())
        .unwrap();
    // How many boards one list reads: the next one is the ticket's.
    inbox(&h, &p).await;
    let n = h.boards.load(Ordering::Relaxed);
    let approved = kept(
        &p,
        "friction:checkout",
        &serde_json::json!({"approved": "2026-01-02"}),
    );
    let no = serde_json::json!({"dismissed": {"until": "2999-01-01", "reason": "Not now"}});
    let json = serde_json::json!([approved, kept(&p, "friction:cart", &no)]);
    *h.meanwhile.lock().unwrap() = Some((2 * n + 1, json.to_string()));
    let id = actions::id_of(&p.id, "insight", "friction:checkout");
    let a = actions::Propose::run(&h, &Caller::default(), propose(&p, &id))
        .await
        .unwrap();
    assert!(h.boards.load(Ordering::Relaxed) > 2 * n, "it was stored");
    assert_eq!(a.state, State::Approved);
    let all = actions_of(&h, &p);
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(all[0]["proposed"].is_null() && all[0]["approved"] == "2026-01-02");
    assert_eq!(all[1]["dismissed"]["reason"], "Not now");
}

#[tokio::test]
async fn a_stored_list_that_cannot_be_read_is_never_overwritten() {
    let (h, p) = Shop::new();
    h.meta()
        .set_project_setting(&p.id, "actions", "[{broken")
        .unwrap();
    let me = Caller::default();
    let id = actions::id_of(&p.id, "finding", NOTED);
    let no = actions::DismissInput {
        project: p.id.clone(),
        id: id.clone(),
        reason: "Not now".into(),
        seen: None,
    };
    let yes = actions::ApproveInput {
        project: p.id.clone(),
        id: id.clone(),
        host: String::new(),
        prediction: None,
        seen: None,
    };
    let refused = |r: Result<actions::Action, Error>| matches!(r, Err(Error::Storage(_)));
    assert!(refused(actions::Dismiss::run(&h, &me, no).await));
    assert!(refused(actions::Approve::run(&h, &me, yes).await));
    assert!(refused(
        actions::AskMore::run(&h, &me, ask(&p, &id, "Why?")).await
    ));
    assert!(refused(
        actions::Propose::run(&h, &me, propose(&p, &id)).await
    ));
    // Nor shown as a list where nobody decided anything.
    let list = actions::inbox(&h, &p.id).await;
    assert!(matches!(list, Err(Error::Storage(_))), "{list:?}");
    let left = h.meta().project_setting(&p.id, "actions").unwrap();
    assert_eq!(left.as_deref(), Some("[{broken"));
}

#[tokio::test]
async fn a_question_is_answered_even_once_the_finding_left() {
    let (h, p) = Shop::new();
    let asked = serde_json::json!({"asked": {"day": "2026-01-02", "note": "Which cart?"}});
    let all = serde_json::json!([kept(&p, "friction:cart", &asked)]);
    h.meta()
        .set_project_setting(&p.id, "actions", &all.to_string())
        .unwrap();
    let id = actions::id_of(&p.id, "insight", "friction:cart");
    let a = actions::Propose::run(&h, &Caller::default(), propose(&p, &id))
        .await
        .unwrap();
    assert_eq!((a.state, a.current), (State::Proposed, false));
    assert_eq!(a.case.answers.as_deref(), Some("Which cart?"));
    let md = a.draft.unwrap();
    assert!(md.contains("Half leave the cart") && md.contains("120 of 240"));
    // It waits for the person again, after what is seen now.
    let seen = inbox(&h, &p).await;
    let ids: Vec<&str> = seen.waiting.iter().map(|d| d.action.id.as_str()).collect();
    assert_eq!(ids.len(), 2);
    assert_eq!(ids[1], id);
}

#[tokio::test]
async fn an_approval_does_not_come_back_after_a_dismissal() {
    let (h, p) = Shop::new();
    let me = Caller::default();
    let id = actions::id_of(&p.id, "finding", NOTED);
    let yes = actions::ApproveInput {
        project: p.id.clone(),
        id: id.clone(),
        host: String::new(),
        prediction: None,
        seen: None,
    };
    actions::Approve::run(&h, &me, yes).await.unwrap();
    let no = actions::DismissInput {
        project: p.id.clone(),
        id,
        reason: "Changed our mind".into(),
        seen: None,
    };
    let a = actions::Dismiss::run(&h, &me, no).await.unwrap();
    assert_eq!(a.state, State::Dismissed);
    let t: actions::Tracked = serde_json::from_value(actions_of(&h, &p).remove(0)).unwrap();
    let later = chrono::Utc::now().date_naive() + chrono::Duration::days(31);
    assert_eq!(actions::state_of(Some(&t), None, later), State::New);
    let kept = h.meta().decisions(&p.id).unwrap();
    assert!(kept.iter().any(|d| d.decision == "approved"));
}

/// A token that only reads proposes, and takes the place of nothing
/// (D-255).
#[tokio::test]
async fn a_reader_s_proposal_gives_way_to_one_that_writes() {
    let (h, p) = Shop::new();
    let me = Caller::default();
    let id = actions::id_of(&p.id, "finding", NOTED);
    let said = |note: &str, reader: bool| ProposeInput {
        note: Some(note.into()),
        reader,
        ..propose(&p, &id)
    };
    let note = |a: &actions::Action| a.proposed.as_ref().map(|(_, n)| n.clone()).unwrap();
    let a = actions::Propose::run(&h, &me, said("first", true))
        .await
        .unwrap();
    assert_eq!((a.state, note(&a).as_str()), (State::Proposed, "first"));
    for (words, reader, stays) in [
        ("second", true, "first"),
        ("third", false, "third"),
        ("fourth", true, "third"),
        ("fifth", false, "third"),
    ] {
        let a = actions::Propose::run(&h, &me, said(words, reader))
            .await
            .unwrap();
        assert_eq!(note(&a), stays, "{words}");
    }

    actions::AskMore::run(&h, &me, ask(&p, &id, "Which browsers?"))
        .await
        .unwrap();
    let refused = actions::Propose::run(&h, &me, said("sixth", true)).await;
    assert!(matches!(refused, Err(Error::Invalid(_))), "{refused:?}");
    assert_eq!(actions_of(&h, &p)[0]["asked"]["note"], "Which browsers?");
    let a = actions::Propose::run(&h, &me, said("Safari", false))
        .await
        .unwrap();
    assert_eq!((a.state, note(&a).as_str()), (State::Proposed, "Safari"));
}

/// A decision is taken on what the person read (D-325): the agent proposed
/// something else in between, so nothing is stored.
#[tokio::test]
async fn a_proposal_changed_since_it_was_read_is_not_decided_on() {
    let (h, p) = Shop::new();
    let me = Caller::default();
    let id = actions::id_of(&p.id, "finding", NOTED);
    let said = |note: &str, reader: bool| ProposeInput {
        note: Some(note.into()),
        reader,
        ..propose(&p, &id)
    };
    let read = actions::Propose::run(&h, &me, said("Shorten the form", true))
        .await
        .unwrap();
    let now = actions::Propose::run(&h, &me, said("Remove the form", false))
        .await
        .unwrap();
    assert_ne!(read.mark, now.mark);
    let yes = |mark: &str| actions::ApproveInput {
        project: p.id.clone(),
        id: id.clone(),
        host: String::new(),
        prediction: Some(Prediction {
            direction: Direction::Improve,
            size: None,
            confidence: 0.7,
        }),
        seen: Some(mark.into()),
    };
    let no = actions::DismissInput {
        project: p.id.clone(),
        id: id.clone(),
        reason: "Not now".into(),
        seen: Some(read.mark.clone()),
    };
    let more = AskInput {
        seen: Some(read.mark.clone()),
        ..ask(&p, &id, "Which form?")
    };
    let before = actions_of(&h, &p);
    for r in [
        actions::Approve::run(&h, &me, yes(&read.mark)).await,
        actions::Dismiss::run(&h, &me, no).await,
        actions::AskMore::run(&h, &me, more).await,
    ] {
        let clear = |why: &str| why.contains("changed") && why.contains("Read it again");
        assert!(
            matches!(&r, Err(Error::Invalid(why)) if clear(why)),
            "{r:?}"
        );
    }
    assert_eq!(actions_of(&h, &p), before);
    assert!(h.meta().decisions(&p.id).unwrap().is_empty());
    assert!(h.meta().predictions(&p.id).unwrap().is_empty());

    // What the list gives is what a decision sends back, twice the same.
    let listed = inbox(&h, &p).await.waiting.remove(0).action.mark;
    assert_eq!(listed, now.mark);
    for _ in 0..2 {
        let a = actions::Approve::run(&h, &me, yes(&listed)).await.unwrap();
        assert_eq!(a.state, State::Approved);
    }
    assert_eq!(h.meta().predictions(&p.id).unwrap().len(), 1);
}

/// The author revised the finding while the page was open.
#[tokio::test]
async fn a_finding_revised_since_it_was_read_is_not_approved() {
    let (h, p) = Shop::new();
    let me = Caller::default();
    let read = inbox(&h, &p).await.waiting.remove(0).action;
    let said = serde_json::json!({"conclusion": "painful", "reason": "It was a bot.",
        "next_step": "Do nothing."});
    let at = chrono::Utc::now().timestamp();
    let version = FindingVersion {
        at,
        author: "agent".into(),
        json: said.to_string(),
    };
    h.meta()
        .revise_finding(&p.id, NOTED.parse().unwrap(), &version)
        .unwrap();
    let yes = |seen: Option<String>| actions::ApproveInput {
        project: p.id.clone(),
        id: read.id.clone(),
        host: String::new(),
        prediction: None,
        seen,
    };
    let refused = actions::Approve::run(&h, &me, yes(Some(read.mark.clone()))).await;
    assert!(matches!(refused, Err(Error::Invalid(_))), "{refused:?}");
    // A caller from before 0.20 sends no mark: it approves what is there.
    for none in [None, Some(String::new())] {
        let a = actions::Approve::run(&h, &me, yes(none)).await.unwrap();
        assert_eq!(a.state, State::Approved);
    }
}

/// The question, the work and the value expected (D-383) reach the person
/// and the agent as they were given, beside the title of the finding.
#[tokio::test]
async fn a_proposal_gives_its_question_its_work_and_what_it_expects() {
    let (h, p) = Shop::new();
    let me = Caller::default();
    let id = actions::id_of(&p.id, "finding", NOTED);
    let by = (chrono::Utc::now() + chrono::Duration::days(20))
        .format("%Y-%m-%d")
        .to_string();
    let given = ProposeInput {
        title: Some("Shorten the form?".into()),
        work: Some("half a day".into()),
        expected: Some(actions::Expected {
            metric: "task_completion".into(),
            value: 0.6,
            by: by.clone(),
        }),
        ..propose(&p, &id)
    };
    let late = ProposeInput {
        expected: given.expected.clone().map(|e| actions::Expected {
            by: "2026-01-01".into(),
            ..e
        }),
        ..given.clone()
    };
    let r = actions::Propose::run(&h, &me, late).await;
    assert!(matches!(&r, Err(Error::Invalid(m)) if m.contains("expected.by")));
    let a = actions::Propose::run(&h, &me, given).await.unwrap();
    let shown = serde_json::to_value(&inbox(&h, &p).await.waiting[0]).unwrap();
    for v in [serde_json::to_value(&a).unwrap(), shown] {
        assert_eq!(v["proposed_title"], "Shorten the form?");
        assert_eq!(v["title"], a.finding.title);
        assert_eq!(v["work"], "half a day");
        let value = serde_json::json!({"metric": "task_completion", "value": 0.6, "by": by});
        assert_eq!(v["expected"], value);
    }
}
