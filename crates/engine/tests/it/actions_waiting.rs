//! The number of decisions waiting (#1323): the same as the inbox's, read
//! from what is stored.

use std::sync::atomic::Ordering;

use openlens_engine::commands::Host;
use openlens_engine::commands::actions::{self, INBOX, State};
use openlens_engine::commands::goals::hourly;
use openlens_engine::goals::Ended;
use openlens_meta::Project;
use openlens_meta::findings::{FindingSubject, FindingVersion};
use serde_json::{Value, json};

use super::goals_hourly::goal;
use super::next_actions::Shop;

const DAY: &str = "2026-12-01";

/// Record a finding that asks for something, and give its action's id.
fn finding(h: &Shop, p: &Project, n: usize) -> String {
    let said = json!({"conclusion": "problem", "reason": format!("Reason {n}"),
        "next_step": "Look at it."});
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
    // The shop starts with finding 1.
    actions::id_of(&p.id, "finding", &(n + 2).to_string())
}

fn ticket(id: &str, more: &Value) -> Value {
    let mut t = json!({"fp": id, "kind": "finding", "subject": "x", "title": "t",
        "metric": null, "baseline": null, "baseline_n": 0, "target": null, "up": false,
        "created": DAY, "issue": [1, "https://tracker.example/1"], "recorded": true});
    for (k, v) in more.as_object().unwrap() {
        t[k] = v.clone();
    }
    t
}

#[tokio::test]
async fn the_count_is_the_one_of_the_inbox_and_reads_no_board() {
    let (h, p) = Shop::new();
    let ids: Vec<String> = (0..9).map(|n| finding(&h, &p, n)).collect();
    let tomorrow = (chrono::Utc::now() + chrono::Duration::days(1))
        .date_naive()
        .to_string();
    let draft = json!({"ticket": ticket(&ids[0], &json!({})), "markdown": "x"});
    let tracked = |id: &str, more: &Value| {
        let mut t = json!({"id": id, "since": DAY, "finding": {"kind": "finding",
            "subject": "x", "title": "t", "evidence": [], "links": []}});
        for (k, v) in more.as_object().unwrap() {
            t[k] = v.clone();
        }
        t
    };
    let proposed = json!({"proposed": {"day": DAY, "note": "n", "draft": draft}});
    let stored = json!([
        tracked(&ids[0], &proposed),
        tracked(&ids[1], &json!({"asked": {"day": DAY, "note": "Why?"}})),
        tracked(&ids[2], &json!({"approved": DAY})),
        tracked(
            &ids[3],
            &json!({"dismissed": {"until": tomorrow, "reason": "No"}})
        ),
        // It was dismissed, and it is back.
        tracked(
            &ids[4],
            &json!({"dismissed": {"until": DAY, "reason": "No"}})
        ),
        // Its finding was closed.
        tracked("gone", &proposed),
    ]);
    let tickets = json!([
        ticket(&ids[5], &json!({"shipped_in": "v2|2026-12-05"})),
        ticket(&ids[6], &json!({"outcome": ["improved", "Better"]})),
    ]);
    let ended = |id: &str, reached: bool| {
        let mut g = goal("bounce_rate", Vec::new());
        g.id = id.into();
        g.deadline = DAY.into();
        g.ended = Some(Ended {
            day: DAY.into(),
            value: Some(0.6),
            reached: Some(reached),
            ..Ended::default()
        });
        g
    };
    let goals = [ended("missed", false), ended("reached", true)];
    for (key, json) in [
        ("actions", stored.to_string()),
        ("tickets", tickets.to_string()),
        ("goals", serde_json::to_string(&goals).unwrap()),
    ] {
        h.meta().set_project_setting(&p.id, key, &json).unwrap();
    }
    hourly(&h, &p).await.unwrap();

    let inbox = actions::inbox(&h, &p.id).await.unwrap();
    assert!(inbox.unavailable.is_empty(), "{:?}", inbox.unavailable);
    let boards = h.boards.load(Ordering::Relaxed);
    let n = actions::waiting(h.meta(), &p.id).unwrap();
    assert_eq!(h.boards.load(Ordering::Relaxed), boards, "no board is read");
    assert_eq!(n, inbox.waiting.len() + inbox.more);
    // New: the shop's own finding, two others and the missed goal. Proposed:
    // one. Back: one.
    assert_eq!(n, 6);
    assert!(n > INBOX, "all of them, not only those shown");
    for state in [State::NeedsEvidence, State::Approved, State::Shipped] {
        assert!(inbox.decided.iter().any(|a| a.state == state), "{state:?}");
    }
    assert_eq!(inbox.dismissed, 1);
}

/// Then the menu has no number, and not 0.
#[tokio::test]
async fn a_count_that_cannot_be_read_is_an_error() {
    for key in ["actions", "tickets", "goals", "goals_snapshot"] {
        let (h, p) = Shop::new();
        assert_eq!(actions::waiting(h.meta(), &p.id).unwrap(), 1);
        h.meta().set_project_setting(&p.id, key, "{broken").unwrap();
        assert!(actions::waiting(h.meta(), &p.id).is_err(), "{key}");
    }
}
