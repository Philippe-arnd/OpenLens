//! #1085: what unhappy sessions have in common (D-181). The people whose
//! latest mood-check answer was *Not great* met a help link nothing
//! answers before answering; the others did not. `insights` gives that
//! friction as an `unhappy` candidate with both shares and three of their
//! recorded sessions; `next_actions` lists its card and `ticket_draft`
//! drafts it. Everything is compared from 3 people on a side (#1149);
//! under that, `insights.readiness.unhappy` says why nothing is.

use openlens_engine::Filters;
use openlens_engine::candidates::Pick;
use openlens_engine::commands::actions::{self, NextInput};
use openlens_engine::commands::{Caller, Command, tickets, views};

use super::*;

/// Records `n` sessions `<prefix>-<i>` of people `<prefix>-p<i>`: each
/// opens /notes, clicks a help link nothing answers when `dead` (else
/// only moves the mouse), and answers the mood check at `level` a minute
/// in.
async fn answered(h: &Harness, prefix: &str, n: usize, dead: bool, level: i64) {
    let t0 = chrono::Utc::now() - chrono::Duration::seconds(300);
    let ms0 = t0.timestamp_millis();
    let at = |ms: i64| {
        (t0 + chrono::Duration::milliseconds(ms))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    };
    let mut events = Vec::new();
    for i in 0..n {
        let (who, sid) = (format!("{prefix}-p{i}"), format!("{prefix}-{i}"));
        events.push(serde_json::json!({
            "event": "$pageview", "distinct_id": who, "session_id": sid,
            "timestamp": at(100), "properties": {"$pathname": "/notes"},
        }));
        events.push(serde_json::json!({
            "event": "$mood", "distinct_id": who, "session_id": sid,
            "timestamp": at(60_000), "properties": {"$pathname": "/notes", "$level": level},
        }));
    }
    let body = serde_json::json!({ "key": h.key, "batch": events })
        .to_string()
        .into_bytes();
    let (status, _) = post(h, "/capture", body, false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();

    let el = |id: i64, tag: &str, attrs: serde_json::Value, kids: Vec<serde_json::Value>| serde_json::json!({"type": 2, "id": id, "tagName": tag, "attributes": attrs, "childNodes": kids});
    for i in 0..n {
        let body = el(
            3,
            "body",
            serde_json::json!({}),
            vec![el(
                7,
                "a",
                serde_json::json!({"href": "/help", "id": "help"}),
                vec![],
            )],
        );
        let mut rec = vec![
            serde_json::json!({"type": 4, "timestamp": ms0, "data": {"href": "https://app.test/notes", "width": 1280, "height": 800}}),
            serde_json::json!({"type": 2, "timestamp": ms0 + 10, "data": {"node": {"type": 0, "id": 1, "childNodes": [el(2, "html", serde_json::json!({}), vec![body])]}, "initialOffset": {"left": 0, "top": 0}}}),
        ];
        if dead {
            rec.push(serde_json::json!({"type": 3, "timestamp": ms0 + 30_000, "data": {"source": 2, "type": 2, "id": 7, "x": 5, "y": 50}}));
        }
        rec.push(serde_json::json!({"type": 3, "timestamp": ms0 + 33_000, "data": {"source": 1, "positions": [{"x": 1, "y": 1, "id": 3, "timeOffset": 0}]}}));
        let chunk = serde_json::json!({"key": h.key, "session_id": format!("{prefix}-{i}"), "distinct_id": format!("{prefix}-p{i}"), "seq": 0, "events": rec});
        let (status, _) = post(h, "/r", chunk.to_string().into_bytes(), false).await;
        assert_eq!(status, StatusCode::OK);
    }
}

async fn insights(h: &Harness) -> serde_json::Value {
    let input = views::InsightsInput {
        project: "default".into(),
        filters: Filters::default(),
        pick: Pick {
            kind: Some("unhappy".into()),
            limit: Some(100),
            ..Pick::default()
        },
    };
    views::Insights::run(&h.state, &Caller::default(), input)
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_friction_unhappy_sessions_met_is_named_first_with_their_sessions() {
    let h = harness();
    answered(&h, "sad", 10, true, 1).await;
    answered(&h, "fine", 10, false, 3).await;

    let v = insights(&h).await;
    let ready = &v["readiness"]["unhappy"];
    assert_eq!(ready["not_great"], 10, "{ready}");
    assert_eq!(ready["others"], 10, "{ready}");
    assert_eq!(ready["recorded_not_great"], 10, "{ready}");
    assert_eq!(ready["recorded_others"], 10, "{ready}");
    assert!(ready.get("why").is_none(), "{ready}");
    let unhappy = v["candidates"].as_array().unwrap();
    let first = unhappy
        .iter()
        .find(|c| {
            c["subject"]
                .as_str()
                .unwrap()
                .starts_with("friction:dead_click:/notes")
        })
        .expect("the dead link as a candidate");
    let subject = first["subject"].as_str().unwrap();
    assert_eq!(first["kind"], "unhappy");
    assert_eq!(first["a"]["value"], 1.0, "{first}");
    assert_eq!(first["a"]["n"], 10, "{first}");
    assert_eq!(first["b"]["value"], 0.0, "{first}");
    assert_eq!(first["b"]["n"], 10, "{first}");
    assert_eq!(first["difference"], 1.0, "{first}");
    assert!(first["p"].as_f64().unwrap() < 0.01, "{first}");
    assert!(first["interval"][0].as_f64().unwrap() > 0.5, "{first}");
    let sessions: Vec<&str> = first["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s.as_str())
        .collect();
    assert_eq!(sessions.len(), 3, "{first}");
    assert!(sessions.iter().all(|s| s.starts_with("sad-")), "{first}");

    // `next_actions` lists it, with the subject `ticket_draft` takes.
    let input = NextInput {
        project: "default".into(),
        state: None,
    };
    let next = actions::Next::run(&h.state, &Caller::default(), input)
        .await
        .unwrap();
    assert!(
        !next.unavailable.iter().any(|u| u.starts_with("unhappy")),
        "{:?}",
        next.unavailable
    );
    let full = format!("unhappy:{subject}");
    let action = next
        .actions
        .iter()
        .find(|a| a.finding.kind == "insight" && a.finding.subject == full)
        .expect("the unhappy card among the next actions");
    assert!(
        action
            .finding
            .links
            .iter()
            .any(|l| l.contains("/replays/sad-")),
        "{:?}",
        action.finding.links
    );
    let p = h.state.meta.project("default").unwrap().unwrap();
    let draft = tickets::draft(&h.state, &p, "insight", &full, "", None)
        .await
        .unwrap();
    assert!(
        draft
            .markdown
            .contains("Not great session: /p/default/replays/sad-"),
        "{}",
        draft.markdown
    );
    // No map names the card's feature: it measures the share of *Not
    // great* answers in the whole app, counted in answers (#1124, D-187).
    assert_eq!(draft.ticket.metric.as_deref(), Some("not_great"));
    assert_eq!(draft.ticket.baseline, Some(0.5), "10 of 20 answers");
    assert_eq!(draft.ticket.baseline_n, 20);
    assert!(
        draft.markdown.contains("Not great answers"),
        "{}",
        draft.markdown
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn five_people_are_compared_and_two_are_not_and_readiness_says_why() {
    let h = harness();
    answered(&h, "sad", 5, true, 1).await;
    answered(&h, "fine", 12, false, 2).await;

    let v = insights(&h).await;
    let ready = &v["readiness"]["unhappy"];
    assert_eq!(ready["not_great"], 5, "{ready}");
    assert_eq!(ready["others"], 12, "{ready}");
    assert!(ready.get("why").is_none(), "{ready}");
    let found = v["candidates"].as_array().unwrap();
    assert!(
        !found.is_empty(),
        "too few for a card, not for a number: {v}"
    );
    assert!(found.iter().all(|c| c["a"]["n"] == 5), "{v}");

    // Two people: an answer is never tied to one or two of them, whatever
    // the filters.
    let h = harness();
    answered(&h, "sad", 2, true, 1).await;
    answered(&h, "fine", 12, false, 2).await;
    let v = insights(&h).await;
    assert!(v["candidates"].as_array().unwrap().is_empty(), "{v}");
    assert!(!v.to_string().contains("sad-"), "{v}");
    let ready = &v["readiness"]["unhappy"];
    assert_eq!(ready["needed"], 3, "{ready}");
    let why = ready["why"].as_str().unwrap_or_default();
    assert!(why.contains("each side needs 3"), "{ready}");
}
