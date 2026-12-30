//! `replays.list` (#1388, #1389): the recorded sessions through the API and
//! the agent tool, before and after the background pass read them.

use super::agent_views::over_mcp;
use super::environments::api;
use super::*;

const LIST: &str = "/api/projects/default/recordings";

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_says_when_it_is_not_read_then_how_it_went() {
    let h = harness();
    let t0 = chrono::Utc::now() - chrono::Duration::minutes(50);
    let at = |ms: i64| {
        (t0 + chrono::Duration::milliseconds(ms))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    };
    let ev = |name: &str, ms: i64, props: serde_json::Value| serde_json::json!({"event": name, "distinct_id": "u1", "session_id": "rec-1", "timestamp": at(ms), "properties": props});
    let events = [
        ev(
            "$pageview",
            100,
            serde_json::json!({"$pathname": "/notes", "$browser": "Firefox"}),
        ),
        ev(
            "$click",
            2_000,
            serde_json::json!({"$pathname": "/notes", "$tag": "button", "$text": "Save", "$feature": "notes.save"}),
        ),
        ev(
            "$error",
            2_500,
            serde_json::json!({"$pathname": "/notes", "$kind": "error", "$message": "Save failed"}),
        ),
    ];
    let batch = serde_json::json!({ "key": h.key, "batch": events });
    let (status, _) = post(&h, "/capture", batch.to_string().into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();

    // Over for long enough for the background pass to read it.
    let ms0 = t0.timestamp_millis();
    let rec = serde_json::json!([
        {"type": 4, "timestamp": ms0, "data": {"href": "https://app.test/notes", "width": 1280, "height": 800}},
        {"type": 2, "timestamp": ms0 + 10, "data": {"node": {"type": 0, "id": 1, "childNodes": [{"type": 2, "id": 2, "tagName": "html", "attributes": {}, "childNodes": []}]}, "initialOffset": {"left": 0, "top": 0}}},
        {"type": 3, "timestamp": ms0 + 20_000, "data": {"source": 1, "positions": [{"x": 1, "y": 1, "id": 2, "timeOffset": 0}]}}
    ]);
    let rec = serde_json::value::RawValue::from_string(rec.to_string()).unwrap();
    openlens_replay::append(&h.state.data_dir, "default", "rec-1", "u1", 0, &rec, t0).unwrap();
    // Its last chunk came long enough ago for no event to be on its way.
    let session = h.state.data_dir.join("replay/project=default/rec-1");
    let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(40 * 60);
    for file in std::fs::read_dir(session).unwrap() {
        let file = std::fs::File::options()
            .write(true)
            .open(file.unwrap().path());
        file.unwrap().set_modified(long_ago).unwrap();
    }

    let (status, new) = api(&h, "GET", LIST, None).await;
    assert_eq!(status, StatusCode::OK);
    let one = &new["recordings"][0];
    assert_eq!(
        (&one["session"], &one["person"]),
        (&"rec-1".into(), &"u1".into())
    );
    assert_eq!(one["read"], false);
    assert!(one["tally"].is_null(), "nothing is known yet: {one}");
    assert_eq!(
        (&new["unread"], &new["counts"]["all"]),
        (&1.into(), &1.into())
    );

    openlens_server::read_replays_now(&h.state).await;
    let (_, read) = api(&h, "GET", LIST, None).await;
    let one = &read["recordings"][0];
    assert_eq!(one["read"], true);
    assert_eq!(read["unread"], 0);
    assert_eq!(one["browser"], "Firefox");
    assert!(one["tally"]["errors"].as_u64().unwrap() >= 1, "{one}");
    let moments = one["moments"].as_array().unwrap();
    assert!(moments.iter().any(|m| m["error"] == true), "{one}");
    let used = one["used"].as_array().unwrap();
    assert!(used.iter().any(|u| u["feature"] == "notes.save"), "{one}");
    assert!(used.iter().all(|u| u["end"].is_null()), "no success event");
    assert!(one["replay"].as_str().unwrap().ends_with("/replays/rec-1"));

    // The filters reach the command, and the agent tool gives the same.
    for (query, found) in [
        ("show=errors", 1),
        ("search=notes", 1),
        ("search=u1", 1),
        ("search=elsewhere", 0),
        ("env=production", 1),
        ("env=staging", 0),
    ] {
        let (status, v) = api(&h, "GET", &format!("{LIST}?{query}"), None).await;
        assert_eq!(status, StatusCode::OK, "{query}: {v}");
        assert_eq!(v["recordings"].as_array().unwrap().len(), found, "{query}");
    }
    let (_, token) = h
        .state
        .meta
        .create_api_token("read", None, "agent", openlens_meta::OWNER)
        .unwrap();
    let mcp = over_mcp(&h, &token, "replays", serde_json::json!({})).await;
    assert_eq!(mcp, read);
    for wrong in ["show=bad", "days=31", "days=x", "limit=0", "cursor=x"] {
        let (status, _) = api(&h, "GET", &format!("{LIST}?{wrong}"), None).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{wrong}");
    }
}
