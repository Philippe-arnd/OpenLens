//! #1061: the replay page tells the session (What happened), marks its
//! frictions for the player, lists the other recorded sessions with the
//! same error, and the replay list never reads a recording for a count.

use super::*;

async fn body(resp: axum::response::Response) -> String {
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 22)
        .await
        .unwrap();
    String::from_utf8_lossy(&bytes).into_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_replay_page_tells_what_happened_without_recorded_text() {
    let h = harness();
    let t0 = chrono::Utc::now() - chrono::Duration::seconds(300);
    let ms0 = t0.timestamp_millis();
    let at = |ms: i64| {
        (t0 + chrono::Duration::milliseconds(ms))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    };
    // Two sessions open /checkout and hit the same error.
    let mut events = Vec::new();
    for (who, session) in [("u-a", "story-a"), ("u-b", "story-b")] {
        let ev = |name: &str, ms: i64, props: serde_json::Value| serde_json::json!({"event": name, "distinct_id": who, "session_id": session, "timestamp": at(ms), "properties": props});
        events.push(ev(
            "$pageview",
            100,
            serde_json::json!({"$pathname": "/checkout"}),
        ));
        events.push(ev(
            "$error",
            20_000,
            serde_json::json!({"$pathname": "/checkout", "$kind": "error", "$message": "cart.items is undefined"}),
        ));
    }
    // Many later sessions hit it too, unrecorded: they must not push the
    // recorded one out of the lookup.
    for i in 0..60 {
        events.push(serde_json::json!({"event": "$error", "distinct_id": format!("n{i}"), "session_id": format!("noise-{i}"), "timestamp": at(30_000 + i), "properties": {"$pathname": "/checkout", "$kind": "error", "$message": "cart.items is undefined"}}));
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

    // Each recording: a help link clicked that nothing answers.
    let el = |id: i64, tag: &str, attrs: serde_json::Value, kids: Vec<serde_json::Value>| serde_json::json!({"type": 2, "id": id, "tagName": tag, "attributes": attrs, "childNodes": kids});
    for (who, session) in [("u-a", "story-a"), ("u-b", "story-b")] {
        let body = el(
            3,
            "body",
            serde_json::json!({}),
            vec![el(
                7,
                "a",
                serde_json::json!({"href": "/help", "id": "help"}),
                vec![serde_json::json!({"type": 3, "id": 8, "textContent": "Masked Words"})],
            )],
        );
        let rec = serde_json::json!([
            {"type": 4, "timestamp": ms0, "data": {"href": "https://app.test/checkout", "width": 1280, "height": 800}},
            {"type": 2, "timestamp": ms0 + 10, "data": {"node": {"type": 0, "id": 1, "childNodes": [el(2, "html", serde_json::json!({}), vec![body])]}, "initialOffset": {"left": 0, "top": 0}}},
            {"type": 3, "timestamp": ms0 + 12_000, "data": {"source": 2, "type": 2, "id": 7, "x": 5, "y": 50}},
            {"type": 3, "timestamp": ms0 + 40_000, "data": {"source": 1, "positions": [{"x": 1, "y": 1, "id": 3, "timeOffset": 0}]}}
        ]);
        let chunk = serde_json::json!({"key": h.key, "session_id": session, "distinct_id": who, "seq": 0, "events": rec});
        let (status, _) = post(&h, "/r", chunk.to_string().into_bytes(), false).await;
        assert_eq!(status, StatusCode::OK);
    }

    let cookie = login_cookie(&h).await;
    let resp = get(&h, "/p/default/replays/story-a", Some(&cookie), false).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let html = body(resp).await;
    assert!(html.contains("What happened"), "{html}");
    assert!(html.contains("u-a, today at") || html.contains("u-a, yesterday at"));
    // The dead click is a moment linked into the player at its time, and
    // a marker for the player's timeline.
    assert!(html.contains("nothing happened"), "{html}");
    assert!(html.contains("data-frictions") && html.contains("dead_click"));
    assert!(html.contains("/p/default/replays/story-a?t="));
    // The other session with the same error, by its person.
    assert!(
        html.contains("Other sessions with the same error"),
        "{html}"
    );
    assert!(html.contains("/p/default/replays/story-b") && html.contains("u-b"));
    assert!(!html.contains("Masked"), "recorded text leaked");

    // The list counts no row it would have to read a recording for: these
    // recordings are too fresh to be derived, so their rows stay blank.
    let resp = get(&h, "/p/default/replays", Some(&cookie), false).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let list = body(resp).await;
    assert!(list.contains("Frictions") && list.contains("story-a"));
    assert!(
        !list.contains(" friction<") && !list.contains(" frictions<"),
        "{list}"
    );
}

/// #1382: each session with the same error says what it used and whether it
/// reached the success event; a task begun and failed is not reached.
#[tokio::test(flavor = "multi_thread")]
async fn sessions_with_the_same_error_say_what_they_reached() {
    const MAP: &str = "features:\n  - key: checkout\n    name: Pay the cart\n    \
        entry: { routes: ['/checkout'] }\n    success: order_paid\n  \
        - key: search\n    name: Search\n    entry: { routes: ['/search'] }\n  \
        - key: export\n    name: Export\n    entry: { routes: ['/export'] }\n    success: exported\n";
    let mut h = harness();
    h.state.meta.save_feature_map("default", MAP).unwrap();
    let t0 = chrono::Utc::now() - chrono::Duration::seconds(300);
    let mut batch = Vec::new();
    for session in ["seen", "failed", "paid"] {
        let mut ev = |name: &str, secs: i64, path: &str| {
            let at = (t0 + chrono::Duration::seconds(secs))
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            batch.push(serde_json::json!({"event": name, "distinct_id": session, "session_id": session,
                "timestamp": at, "properties": {"$pathname": path, "$kind": "error", "$message": "cart.items is undefined"}}));
        };
        ev("$pageview", 1, "/search");
        ev("$pageview", 5, "/checkout");
        ev("$error", 20, "/checkout");
        if session == "paid" {
            ev("order_paid", 30, "/checkout");
        }
    }
    let body = serde_json::json!({ "key": h.key, "batch": batch }).to_string();
    let (status, _) = post(&h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let ms0 = t0.timestamp_millis();
    for session in ["seen", "failed", "paid"] {
        let events = serde_json::json!([
            {"type": 4, "timestamp": ms0, "data": {"href": "https://app.test/checkout"}},
            {"type": 2, "timestamp": ms0 + 10, "data": {"node": {"type": 0, "id": 1, "childNodes": []}}},
            {"type": 3, "timestamp": ms0 + 40_000, "data": {"source": 1, "positions": []}},
        ]);
        let chunk = serde_json::value::RawValue::from_string(events.to_string()).unwrap();
        let root = &h.state.data_dir;
        openlens_replay::append(root, "default", session, session, 0, &chunk, t0).unwrap();
    }

    let uri = "/api/projects/default/replays/seen/digest";
    let digest = async |h: &Harness| {
        let r = get(h, uri, None, true).await;
        assert_eq!(r.status(), StatusCode::OK);
        serde_json::from_str::<serde_json::Value>(&body_text(r).await).unwrap()
    };
    let v = digest(&h).await;
    let same = v["same_error"].as_array().unwrap();
    assert_eq!(same.len(), 2, "{v}");
    for s in same {
        // The feature used the most first; nothing about the one not used.
        assert_eq!(
            s["features"],
            serde_json::json!(["Pay the cart", "Search"]),
            "{s}"
        );
        let paid = s["session"] == "paid";
        let ends = serde_json::json!([{"feature": "Pay the cart", "reached": paid}]);
        assert_eq!(s["reached"], ends, "{s}");
    }

    // When that cannot be read, the sessions are still listed.
    h.state.query = h.state.query.failing_for_tests(&["END AS success"]);
    let v = digest(&h).await;
    let same = v["same_error"].as_array().unwrap();
    assert_eq!(same.len(), 2, "{v}");
    assert!(
        same.iter().all(|s| s["reached"] == serde_json::json!([])),
        "{v}"
    );
    let note = v["note"].as_str().unwrap();
    assert!(note.contains("what those sessions used"), "{note}");
}

/// #1227: the heatmap is drawn over a recording that shows the page, not
/// over the latest visit of it, whatever that one recorded.
#[tokio::test(flavor = "multi_thread")]
async fn the_heatmap_is_drawn_over_a_recording_that_shows_the_page() {
    let h = harness();
    let at = |secs: i64| {
        (chrono::Utc::now() - chrono::Duration::seconds(secs))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    };
    // The latest visit has a recording of another page only.
    let visits = [("shows-it", 300, "/pricing"), ("elsewhere", 100, "/")];
    let views: Vec<_> = visits
        .iter()
        .map(|(session, secs, _)| serde_json::json!({"event": "$pageview", "distinct_id": session, "session_id": session, "timestamp": at(*secs), "properties": {"$pathname": "/pricing"}}))
        .collect();
    let batch = serde_json::json!({ "key": h.key, "batch": views }).to_string();
    let (status, _) = post(&h, "/capture", batch.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    for (session, _, page) in visits {
        let events = serde_json::json!([
            {"type": 4, "timestamp": 1, "data": {"href": format!("https://app.test{page}")}},
            {"type": 2, "timestamp": 2, "data": {"node": {"type": 0, "id": 1, "childNodes": []}}},
        ]);
        let chunk = serde_json::value::RawValue::from_string(events.to_string()).unwrap();
        let (root, now) = (&h.state.data_dir, chrono::Utc::now());
        openlens_replay::append(root, "default", session, session, 0, &chunk, now).unwrap();
    }

    let cookie = login_cookie(&h).await;
    let url = "/p/default/heatmap?path=%2Fpricing";
    let map = body(get(&h, url, Some(&cookie), false).await).await;
    let overlay = "/p/default/heatmap/overlay?path=%2Fpricing";
    let link = format!("href=\"{overlay}&amp;env=production\"");
    assert!(map.contains(&link), "{map}");
    let shown = body(get(&h, overlay, Some(&cookie), false).await).await;
    assert!(shown.contains("/replays/shows-it/events.json"), "{shown}");
}

/// The heatmap follows the filters of the page it is opened from: it showed
/// production whatever that page showed.
#[tokio::test]
async fn the_heatmap_is_that_of_the_environment_asked_for() {
    let h = harness();
    let click = |env: &str, n: usize| {
        let one = serde_json::json!({"event": "$click", "distinct_id": "u1",
            "properties": {"$environment": env, "$pathname": "/pricing", "$x": 0.5, "$y": 300, "$vw": 1280}});
        vec![one; n]
    };
    let batch = [click("production", 3), click("staging", 1)].concat();
    let sent = serde_json::json!({"key": h.key, "batch": batch}).to_string();
    let (s, _) = post(&h, "/capture", sent.into_bytes(), false).await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let cookie = login_cookie(&h).await;
    for (env, clicks) in [("production", 3), ("staging", 1)] {
        let query = format!("?path=%2Fpricing&env={env}");
        let uri = format!("/p/default/heatmap.json{query}");
        let map = body(get(&h, &uri, Some(&cookie), false).await).await;
        let map: serde_json::Value = serde_json::from_str(&map).unwrap();
        assert_eq!(map["map"]["clicks"], clicks, "{env}: {map}");
        let uri = format!("/p/default/heatmap{query}");
        let page = body(get(&h, &uri, Some(&cookie), false).await).await;
        assert!(page.contains(&format!("<strong>{env}</strong>")), "{page}");
    }
}

/// The list shows the latest recordings; the page of an older one, which
/// other pages link to, still opens.
#[tokio::test]
async fn a_recording_too_old_for_the_list_still_opens() {
    let h = harness();
    let events = serde_json::value::RawValue::from_string("[]".to_owned()).unwrap();
    let now = chrono::Utc::now();
    for i in 0..=openlens_replay::LIST_LIMIT {
        let session = format!("s{i}");
        openlens_replay::append(
            &h.state.data_dir,
            "default",
            &session,
            "ana",
            0,
            &events,
            now,
        )
        .unwrap();
    }
    let listed = openlens_replay::list(&h.state.data_dir, "default", None).unwrap();
    let left_out = (0..=openlens_replay::LIST_LIMIT)
        .map(|i| format!("s{i}"))
        .find(|s| listed.iter().all(|r| r.session_id != *s))
        .unwrap();
    let cookie = login_cookie(&h).await;
    let page = format!("/p/default/replays/{left_out}");
    let resp = get(&h, &page, Some(&cookie), false).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(body(resp).await.contains("ana"));
}
