//! #1148: a friction is a comparison of `insights`, with the subject
//! `ticket_draft` takes; `next_actions` lists it only once someone
//! concluded that it calls for an action.

use openlens_engine::Filters;
use openlens_engine::candidates::Pick;
use openlens_engine::commands::actions::{self, NextInput};
use openlens_engine::commands::{Caller, Command, tickets, views};

use super::*;

/// Recorded sessions with a dead help link on /notes.
const DEAD: usize = 6;

/// Records [`DEAD`] sessions that open /notes and click a help link
/// nothing answers: a friction on /notes.
pub(crate) async fn dead_help_links(h: &Harness) {
    let t0 = chrono::Utc::now() - chrono::Duration::seconds(300);
    let ms0 = t0.timestamp_millis();
    let at = |ms: i64| {
        (t0 + chrono::Duration::milliseconds(ms))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    };

    // DEAD sessions open /notes and click a help link nothing answers.
    let events: Vec<serde_json::Value> = (0..DEAD)
        .map(|i| {
            serde_json::json!({
                "event": "$pageview",
                "distinct_id": format!("u{i}"),
                "session_id": format!("na-{i}"),
                "timestamp": at(100),
                "properties": {"$pathname": "/notes"},
            })
        })
        .collect();
    let (status, _) = post(
        h,
        "/capture",
        serde_json::json!({ "key": h.key, "batch": events })
            .to_string()
            .into_bytes(),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();

    let el = |id: i64, tag: &str, attrs: serde_json::Value, kids: Vec<serde_json::Value>| serde_json::json!({"type": 2, "id": id, "tagName": tag, "attributes": attrs, "childNodes": kids});
    for i in 0..DEAD {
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
        let rec = serde_json::json!([
            {"type": 4, "timestamp": ms0, "data": {"href": "https://app.test/notes", "width": 1280, "height": 800}},
            {"type": 2, "timestamp": ms0 + 10, "data": {"node": {"type": 0, "id": 1, "childNodes": [el(2, "html", serde_json::json!({}), vec![body])]}, "initialOffset": {"left": 0, "top": 0}}},
            {"type": 3, "timestamp": ms0 + 30_000, "data": {"source": 2, "type": 2, "id": 7, "x": 5, "y": 50}},
            {"type": 3, "timestamp": ms0 + 33_000, "data": {"source": 1, "positions": [{"x": 1, "y": 1, "id": 3, "timeOffset": 0}]}}
        ]);
        let chunk = serde_json::json!({"key": h.key, "session_id": format!("na-{i}"), "distinct_id": format!("u{i}"), "seq": 0, "events": rec});
        let (status, _) = post(h, "/r", chunk.to_string().into_bytes(), false).await;
        assert_eq!(status, StatusCode::OK);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_friction_is_an_action_only_once_someone_concludes_on_it() {
    let h = harness();
    dead_help_links(&h).await;

    // `insights` has the dead link of /notes among its candidates.
    let input = views::InsightsInput {
        project: "default".into(),
        filters: Filters::default(),
        pick: Pick {
            kind: Some("friction".into()),
            limit: Some(100),
            ..Pick::default()
        },
    };
    let insights = views::Insights::run(&*h.state, &Caller::default(), input)
        .await
        .unwrap();
    let cards = insights["candidates"].as_array().unwrap();
    let card = cards
        .iter()
        .find(|c| {
            c["subject"].as_str().unwrap().starts_with("/notes:")
                && c["measure"].as_str().unwrap().starts_with("Dead clicks")
        })
        .expect("the dead link as a candidate");
    let subject = format!("friction:{}", card["subject"].as_str().unwrap());

    // Seen by nobody: no action, and the list says it was not analysed.
    let next = || async {
        let input = NextInput {
            project: "default".into(),
            state: None,
        };
        actions::Next::run(&*h.state, &Caller::default(), input)
            .await
            .unwrap()
    };
    let before = next().await;
    assert!(before.actions.is_empty(), "{:?}", before.actions);
    assert!(before.last_analysis.is_none());
    let (_, token) = h
        .state
        .meta
        .create_api_token("write", None, "review", openlens_meta::OWNER)
        .unwrap();
    super::agent_views::over_mcp(
        &h,
        &token,
        "record_finding",
        serde_json::json!({"kind": "app", "conclusion": "problem", "priority": "high",
            "reason": "The help link of the notes does nothing."}),
    )
    .await;
    let after = next().await;
    assert_eq!(after.actions.len(), 1, "{:?}", after.actions);
    let said = after.actions[0].finding.evidence.join(" ");
    assert!(said.contains("does nothing"), "{said}");
    assert!(after.last_analysis.is_some());

    // `ticket_draft` takes the comparison's subject.
    let p = h.state.meta.project("default").unwrap().unwrap();
    let draft = tickets::draft(&*h.state, &p, "insight", &subject, "", None)
        .await
        .unwrap();
    assert!(
        draft.markdown.contains("/replays/na-"),
        "{}",
        draft.markdown
    );
}
