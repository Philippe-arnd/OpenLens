//! #961, part 3: the `frictions` tool answers what `frictions.list`
//! returns, grouping the session digest's friction moments across
//! recorded sessions, without what the recorder masked; its top groups
//! become `friction` insight cards a ticket can be drafted from.

use openlens_engine::Filters;
use openlens_engine::commands::{Caller, Command, actions, frictions, tickets, views};

use super::agent_views::over_mcp;
use super::*;

/// Recorded sessions with a dead help link on /notes.
const DEAD: usize = 6;

#[tokio::test(flavor = "multi_thread")]
async fn frictions_group_recorded_sessions_without_masked_text() {
    let h = harness();
    let t0 = chrono::Utc::now() - chrono::Duration::seconds(300);
    let ms0 = t0.timestamp_millis();
    let at = |ms: i64| {
        (t0 + chrono::Duration::milliseconds(ms))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    };

    // DEAD sessions open /notes and click a help link nothing answers; the
    // first also rage-clicks Save (feature notes.save) and hits an error.
    let mut events = Vec::new();
    for i in 0..DEAD {
        let (who, session) = (format!("u{i}"), format!("fr-{i}"));
        let ev = |name: &str, ms: i64, mut props: serde_json::Value| {
            props["$release"] = serde_json::json!("2.0");
            serde_json::json!({"event": name, "distinct_id": who, "session_id": session, "timestamp": at(ms), "properties": props})
        };
        events.push(ev(
            "$pageview",
            100,
            serde_json::json!({"$pathname": "/notes"}),
        ));
        if i == 0 {
            for (ms, rage) in [(2_000, false), (2_200, true), (2_400, true)] {
                events.push(ev(
                    "$click",
                    ms,
                    serde_json::json!({"$pathname": "/notes", "$tag": "button", "$text": "Save", "$feature": "notes.save", "$rage": rage}),
                ));
            }
            events.push(ev(
                "$error",
                2_500,
                serde_json::json!({"$pathname": "/notes", "$kind": "error", "$message": "Save failed"}),
            ));
        }
    }
    let (status, _) = post(
        &h,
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
            vec![
                el(
                    4,
                    "button",
                    serde_json::json!({"id": "save"}),
                    vec![serde_json::json!({"type": 3, "id": 5, "textContent": "Masked Words"})],
                ),
                el(
                    6,
                    "input",
                    serde_json::json!({"name": "title", "value": "SECRET-VALUE"}),
                    vec![],
                ),
                el(
                    7,
                    "a",
                    serde_json::json!({"href": "/help", "id": "help"}),
                    vec![],
                ),
            ],
        );
        let rec = serde_json::json!([
            {"type": 4, "timestamp": ms0, "data": {"href": "https://app.test/notes", "width": 1280, "height": 800}},
            {"type": 2, "timestamp": ms0 + 10, "data": {"node": {"type": 0, "id": 1, "childNodes": [el(2, "html", serde_json::json!({}), vec![body])]}, "initialOffset": {"left": 0, "top": 0}}},
            {"type": 3, "timestamp": ms0 + 30_000, "data": {"source": 2, "type": 2, "id": 7, "x": 5, "y": 50}},
            {"type": 3, "timestamp": ms0 + 33_000, "data": {"source": 1, "positions": [{"x": 1, "y": 1, "id": 3, "timeOffset": 0}]}}
        ]);
        let chunk = serde_json::json!({"key": h.key, "session_id": format!("fr-{i}"), "distinct_id": format!("u{i}"), "seq": 0, "events": rec});
        let (status, _) = post(&h, "/r", chunk.to_string().into_bytes(), false).await;
        assert_eq!(status, StatusCode::OK);
    }

    // #1004: a recording without any event in the window still counts
    // among the window's sessions.
    let orphan = serde_json::json!([
        {"type": 4, "timestamp": ms0, "data": {"href": "https://app.test/orphan", "width": 1280, "height": 800}},
        {"type": 2, "timestamp": ms0 + 10, "data": {"node": {"type": 0, "id": 1, "childNodes": [el(2, "html", serde_json::json!({}), vec![el(3, "body", serde_json::json!({}), vec![])])]}, "initialOffset": {"left": 0, "top": 0}}}
    ]);
    let chunk = serde_json::json!({"key": h.key, "session_id": "fr-orphan", "distinct_id": "u-orphan", "seq": 0, "events": orphan});
    let (status, _) = post(&h, "/r", chunk.to_string().into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);

    let (_, token) = h
        .state
        .meta
        .create_api_token("read", None, "agent", openlens_meta::OWNER)
        .unwrap();
    let input = frictions::ListInput {
        project: "default".into(),
        ..frictions::ListInput::default()
    };
    let engine = frictions::List::run(&h.state, &Caller::default(), input)
        .await
        .unwrap();
    let engine = serde_json::to_value(engine).unwrap();
    let mcp = over_mcp(&h, &token, "frictions", serde_json::json!({})).await;
    assert_eq!(mcp, engine, "frictions");

    // The sample: every recording read, against every session.
    let sample = &mcp["sample"];
    let scanned = sample["scanned"].as_u64().unwrap();
    assert_eq!(scanned, sample["recorded"].as_u64().unwrap());
    assert!(scanned >= DEAD as u64);
    assert!(sample["sessions"].as_u64().unwrap() >= DEAD as u64);
    assert!(
        sample["sessions"].as_u64().unwrap() >= sample["recorded"].as_u64().unwrap(),
        "{sample}"
    );
    assert!(
        sample["recorded_without_events"].as_u64().unwrap() >= 1,
        "{sample}"
    );
    assert_eq!(sample["capped"], false);
    assert!(mcp["note"].as_str().unwrap().contains("consenting"));

    let groups = mcp["groups"].as_array().unwrap();
    let dead = groups
        .iter()
        .find(|g| g["kind"] == "dead_click")
        .expect("the dead help link");
    assert_eq!(dead["page"], "/notes");
    assert!(dead["element"].as_str().unwrap().contains("help"), "{dead}");
    assert_eq!(dead["sessions"].as_u64(), Some(DEAD as u64));
    assert!(dead["users"].as_u64() <= dead["sessions"].as_u64());
    assert!(dead["page_sessions"].as_u64() >= dead["sessions"].as_u64());
    assert!(dead["share"].as_f64().unwrap() <= 1.0);
    let examples = dead["examples"].as_array().unwrap();
    assert!(!examples.is_empty() && examples.len() <= 3);
    for e in examples {
        let link = e["link"].as_str().unwrap();
        assert!(
            link.contains("/replays/fr-") && link.contains("?t="),
            "{link}"
        );
    }
    // Labelled as `pages` labels it: the feature first, then the text.
    let rage = groups
        .iter()
        .find(|g| g["kind"] == "rage")
        .expect("the rage on Save");
    assert_eq!(rage["element"], "notes.save", "{rage}");
    assert!(rage["sessions"].as_u64() < dead["sessions"].as_u64());
    // Ranked by sessions × share.
    let score =
        |g: &serde_json::Value| g["sessions"].as_f64().unwrap() * g["share"].as_f64().unwrap();
    assert!(groups.windows(2).all(|w| score(&w[0]) >= score(&w[1])));
    let text = mcp.to_string();
    for masked in ["Masked", "SECRET", "*****"] {
        assert!(!text.contains(masked), "{masked} leaked: {text}");
    }

    // Narrowed: the error segment keeps the one session with an error;
    // another release keeps none.
    let errors = over_mcp(
        &h,
        &token,
        "frictions",
        serde_json::json!({"segment": "errors"}),
    )
    .await;
    assert!(errors["sample"]["kept"].as_u64() < sample["kept"].as_u64());
    assert!(
        errors["sample"]["sessions"].as_u64() >= errors["sample"]["kept"].as_u64(),
        "{errors}"
    );
    let other = over_mcp(
        &h,
        &token,
        "frictions",
        serde_json::json!({"release": "9.9"}),
    )
    .await;
    assert_eq!(other["sample"]["kept"], 0);
    assert!(other["groups"].as_array().unwrap().is_empty());
    for bad in [
        serde_json::json!({"days": 0}),
        serde_json::json!({"days": 15}),
        serde_json::json!({"segment": "funnel"}),
    ] {
        let input = frictions::ListInput {
            project: "default".into(),
            days: bad["days"].as_i64(),
            segment: bad["segment"].as_str().map(str::to_owned),
            ..frictions::ListInput::default()
        };
        let r = frictions::List::run(&h.state, &Caller::default(), input).await;
        assert!(
            matches!(r, Err(openlens_engine::commands::Error::Invalid(_))),
            "{bad}"
        );
    }

    // The top group is a `friction` card among the insights, and a ticket
    // can be drafted from it.
    let input = views::FilteredInput {
        project: "default".into(),
        filters: Filters::default(),
    };
    let insights = views::Insights::run(&h.state, &Caller::default(), input)
        .await
        .unwrap();
    let card = insights["insights"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == "friction" && c["subject"].as_str().unwrap().starts_with("/notes:"))
        .cloned()
        .expect("a friction card");
    assert!(!card["title"].as_str().unwrap().contains("help"));
    // The dead link's card and `frictions` take its share over the same
    // page sessions.
    let subject = format!("/notes:{}", dead["element"].as_str().unwrap());
    let dead_card = insights["insights"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == "friction" && c["subject"].as_str() == Some(subject.as_str()))
        .expect("the dead link's card");
    let of = format!(
        "{} of {} recorded sessions of /notes",
        dead["sessions"], dead["page_sessions"]
    );
    assert!(
        dead_card["evidence"].as_str().unwrap().contains(&of),
        "{dead_card}"
    );
    let subject = format!("friction:{}", card["subject"].as_str().unwrap());
    let p = h.state.meta.project("default").unwrap().unwrap();
    let draft = tickets::draft(&h.state, &p, "insight", &subject, "", None)
        .await
        .unwrap();
    assert!(
        draft.markdown.contains("/replays/fr-"),
        "{}",
        draft.markdown
    );

    // `next_actions` carries the same card (#1000), under the subject a
    // ticket takes.
    let next = actions::Next::run(
        &h.state,
        &Caller::default(),
        actions::NextInput {
            project: "default".into(),
            state: None,
        },
    )
    .await
    .unwrap();
    let next = serde_json::to_value(next).unwrap();
    let listed = next["actions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["kind"] == "insight" && a["subject"] == subject.as_str());
    assert!(listed, "{next}");
    assert!(
        next["unavailable"].as_array().is_none_or(|u| u
            .iter()
            .all(|x| !x.as_str().unwrap_or_default().starts_with("frictions"))),
        "{next}"
    );
}

/// #1004: a recording none of whose events fall in the window is still a
/// session, so the recorded sessions never outnumber the sessions.
#[tokio::test(flavor = "multi_thread")]
async fn a_recording_without_events_is_still_counted_as_a_session() {
    let h = harness();
    let ms0 = chrono::Utc::now().timestamp_millis() - 60_000;
    for i in 0..3 {
        let rec = serde_json::json!([
            {"type": 4, "timestamp": ms0, "data": {"href": "https://app.test/notes", "width": 1280, "height": 800}},
            {"type": 3, "timestamp": ms0 + 1_000, "data": {"source": 1, "positions": [{"x": 1, "y": 1, "id": 3, "timeOffset": 0}]}}
        ]);
        let chunk = serde_json::json!({"key": h.key, "session_id": format!("lone-{i}"), "distinct_id": format!("u{i}"), "seq": 0, "events": rec});
        let (status, _) = post(&h, "/r", chunk.to_string().into_bytes(), false).await;
        assert_eq!(status, StatusCode::OK);
    }
    let input = frictions::ListInput {
        project: "default".into(),
        ..frictions::ListInput::default()
    };
    let r = frictions::List::run(&h.state, &Caller::default(), input)
        .await
        .unwrap();
    assert_eq!(r.sample.recorded, 3);
    let sessions = r.sample.sessions.unwrap();
    assert!(
        sessions >= i64::try_from(r.sample.recorded).unwrap(),
        "{sessions}"
    );
}
