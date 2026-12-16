//! #1000: `next_actions` carries the `friction` cards `insights` adds to
//! the board's, with the subject `create_ticket` takes.

use openlens_engine::Filters;
use openlens_engine::commands::actions::{self, NextInput};
use openlens_engine::commands::{Caller, Command, tickets, views};

use super::*;

/// Recorded sessions with a dead help link on /notes.
const DEAD: usize = 6;

/// Records [`DEAD`] sessions that open /notes and click a help link
/// nothing answers: a friction card on /notes (also used by the
/// portfolio's test, #1012).
pub(super) async fn dead_help_links(h: &Harness) {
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
async fn next_actions_lists_the_friction_cards_of_insights() {
    let h = harness();
    dead_help_links(&h).await;

    // `insights` shows a friction card on /notes.
    let input = views::FilteredInput {
        project: "default".into(),
        filters: Filters::default(),
    };
    let insights = views::Insights::run(&h.state, &Caller::default(), input)
        .await
        .unwrap();
    let cards = insights["insights"].as_array().unwrap();
    let card = cards
        .iter()
        .find(|c| c["kind"] == "friction" && c["subject"].as_str().unwrap().starts_with("/notes:"))
        .expect("a friction card");
    let subject = format!("friction:{}", card["subject"].as_str().unwrap());

    // `next_actions` lists it once, as an `insight` with that subject, and
    // lists no insight `insights` does not show.
    let input = NextInput {
        project: "default".into(),
        state: None,
    };
    let next = actions::Next::run(&h.state, &Caller::default(), input)
        .await
        .unwrap();
    assert!(
        !next.unavailable.iter().any(|u| u.starts_with("frictions")),
        "{:?}",
        next.unavailable
    );
    let friction: Vec<_> = next
        .actions
        .iter()
        .filter(|a| a.finding.kind == "insight" && a.finding.subject.starts_with("friction:"))
        .collect();
    assert_eq!(friction.len(), 1, "{:?}", next.actions);
    assert_eq!(friction[0].finding.subject, subject);
    let shown: Vec<String> = cards
        .iter()
        .map(|c| {
            format!(
                "{}:{}",
                c["kind"].as_str().unwrap(),
                c["subject"].as_str().unwrap()
            )
        })
        .collect();
    for a in next.actions.iter().filter(|a| a.finding.kind == "insight") {
        assert!(shown.contains(&a.finding.subject), "{}", a.finding.subject);
    }

    // `create_ticket` takes the action's subject.
    let p = h.state.meta.project("default").unwrap().unwrap();
    let draft = tickets::draft(
        &h.state,
        &p,
        "insight",
        &friction[0].finding.subject,
        "",
        None,
    )
    .await
    .unwrap();
    assert!(
        draft.markdown.contains("/replays/na-"),
        "{}",
        draft.markdown
    );
}
