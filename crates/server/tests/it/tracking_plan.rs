//! #1079: the map as the tracking plan (D-175). Map health says which
//! declared event never arrived, which required property does not come
//! and which custom event no feature declares; the Events page lists the
//! declared events with what arrived.

use super::*;

const MAP: &str = "features:
  - key: notes
    name: Notes
    entry: { routes: ['/notes'] }
    events:
      - name: note_saved
        required: [words]
      - name: note_shared
";

#[tokio::test(flavor = "multi_thread")]
async fn map_health_checks_the_declared_events() {
    let h = harness();
    h.state.meta.save_feature_map("default", MAP).unwrap();
    let at = (chrono::Utc::now() - chrono::Duration::minutes(10)).to_rfc3339();
    let mut events = Vec::new();
    for i in 0..24 {
        let who = format!("u{i}");
        let one = |event: &str, properties: serde_json::Value| {
            serde_json::json!({"event": event, "distinct_id": who, "session_id": format!("s-{who}"),
                "timestamp": at, "properties": properties})
        };
        events.push(one("$pageview", serde_json::json!({"$pathname": "/notes"})));
        // Saved every time, but a third of the time without `words`.
        let saved = if i % 3 == 0 {
            serde_json::json!({"$pathname": "/notes"})
        } else {
            serde_json::json!({"$pathname": "/notes", "words": 120})
        };
        events.push(one("note_saved", saved));
        // Sent by the app on the same feature, declared by none.
        events.push(one(
            "note_pinned",
            serde_json::json!({"$pathname": "/notes"}),
        ));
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

    let health: serde_json::Value = serde_json::from_str(
        &body_text(get(&h, "/api/projects/default/feature-map/health", None, true).await).await,
    )
    .unwrap();
    let finding = |kind: &str, about: &str| {
        health["findings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["kind"] == kind && f["message"].as_str().unwrap_or("").contains(about))
            .cloned()
            .unwrap_or_else(|| panic!("no {kind} about {about}: {health}"))
    };
    let missing = finding("event_missing", "note_shared");
    assert_eq!(missing["level"], "warning");
    assert_eq!(missing["feature"], "notes");
    assert!(
        missing["fix"].as_str().unwrap().contains("note_pinned"),
        "the undeclared event of the same feature is offered as its new name: {missing}"
    );
    let prop = finding("prop_missing", "note_saved");
    assert!(
        prop["message"].as_str().unwrap().contains("`words`"),
        "{prop}"
    );
    assert!(
        prop["evidence"].as_str().unwrap().starts_with("8 of 24 "),
        "{prop}"
    );
    let undeclared = finding("event_undeclared", "note_pinned");
    assert_eq!(undeclared["level"], "info");
    assert_eq!(undeclared["feature"], "notes", "{undeclared}");
    assert!(
        !health["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["kind"] == "event_missing"
                && f["message"].as_str().unwrap_or("").contains("note_saved")),
        "it arrives: {health}"
    );

    let declared = health["declared_events"].as_array().unwrap();
    assert_eq!(declared.len(), 2, "{health}");
    assert_eq!(declared[0]["name"], "note_saved");
    assert_eq!(declared[0]["feature"], "notes");
    assert_eq!(declared[0]["events"], 24);
    assert_eq!(declared[0]["required"][0], "words");
    assert!(declared[0]["last_seen"].is_string(), "{health}");
    assert_eq!(declared[1]["name"], "note_shared");
    assert_eq!(declared[1]["events"], 0);
    assert!(declared[1]["last_seen"].is_null());

    // The Events page lists them, with what arrived.
    let cookie = login_cookie(&h).await;
    let page = body_text(get(&h, "/p/default/events", Some(&cookie), false).await).await;
    for s in [
        "Declared events",
        "note_saved",
        "note_shared",
        "(required)",
        "None in 30 days",
    ] {
        assert!(page.contains(s), "{s} missing");
    }
}
