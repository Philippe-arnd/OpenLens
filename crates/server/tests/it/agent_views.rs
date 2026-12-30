//! The agent tools' views are engine commands (#690, rule 10): each MCP
//! tool answers what its command returns, over the same fixture.

use openlens_engine::commands::{Caller, Command, usage, views};
use openlens_engine::{Filters, Window};

use super::*;

/// What `tool` answers over `POST /mcp` with `args`, as JSON.
pub(super) async fn over_mcp(
    h: &Harness,
    token: &str,
    tool: &str,
    args: serde_json::Value,
) -> serde_json::Value {
    let body = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": tool, "arguments": args}})
    .to_string();
    let r = router(h.state.clone())
        .oneshot(
            Request::post("/mcp")
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .header("host", "localhost:8686")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    assert_eq!(v["result"]["isError"], false, "{tool}: {v}");
    let text = v["result"]["content"][0]["text"].as_str().unwrap();
    serde_json::from_str(openlens_mcp::unwrap_envelope(text).unwrap()).unwrap()
}

/// `v[key]` is a rate inside its 95% range `v[key_range]` (#1097).
fn holds(v: &serde_json::Value, key: &str) {
    let rate = v[key].as_f64().unwrap();
    let r = &v[format!("{key}_range")];
    let (low, high) = (r["low"].as_f64().unwrap(), r["high"].as_f64().unwrap());
    assert!((low..=high).contains(&rate) && low < high, "{key}: {v}");
}

#[tokio::test(flavor = "multi_thread")]
async fn each_view_tool_answers_what_its_engine_command_returns() {
    let h = harness();
    let map = "features:\n  - key: reading\n    name: Reading\n    area: Docs\n    success: doc_read\n    entry: { routes: ['/docs/*'] }\n  - key: edit\n    name: Edit\n    area: Docs\n    requires: [reading]\n    success: doc_saved\n    entry: { routes: ['/docs/:id/edit'] }\n  - key: gone\n    name: Gone\n    entry: { routes: ['/gone'] }\n";
    let r = router(h.state.clone())
        .oneshot(
            Request::put("/api/projects/default/feature-map")
                .header("authorization", "Bearer adm_test")
                .body(Body::from(map))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let mut events = Vec::new();
    for i in 0..6 {
        let (who, session) = (format!("u{i}"), format!("s{i}"));
        events.push(serde_json::json!({"event": "$pageview", "distinct_id": who, "session_id": session, "properties": {"$pathname": "/docs/1", "$feature": "reading", "role": "editor"}}));
        events.push(serde_json::json!({"event": "$click", "distinct_id": who, "session_id": session, "properties": {"$pathname": "/docs/1/edit", "$feature": "edit", "role": "editor"}}));
        events.push(serde_json::json!({"event": "$pageview", "distinct_id": format!("p{i}"), "properties": {"$pathname": format!("/billing/{i}")}}));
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
    let (_, token) = h
        .state
        .meta
        .create_api_token("read", None, "agent", openlens_meta::OWNER)
        .unwrap();
    // The filters the routes build with no parameter: the map's fixed
    // windows, the board's last 28 days (D-373), days in UTC (D-137).
    let map_filters = Filters::default();
    let board_filters = Filters {
        window: Window::DEFAULT_PAGE,
        ..map_filters.clone()
    };
    let caller = Caller::default();
    let filtered = |filters: &Filters| views::FilteredInput {
        project: "default".into(),
        filters: filters.clone(),
    };

    let engine = views::MapOverview::run(&*h.state, &caller, filtered(&map_filters))
        .await
        .unwrap();
    let mcp = over_mcp(&h, &token, "map_overview", serde_json::json!({})).await;
    assert_eq!(mcp, engine, "map_overview");
    assert!(engine["features"].is_array(), "{engine}");
    // #1097: each rate with its range.
    holds(&engine, "coverage");
    holds(&engine["features"][0], "success_rate");
    holds(&engine["ladder"][0], "reached_rate");

    let input = views::SuggestionsInput {
        project: "default".into(),
        filters: map_filters.clone(),
        limit: Some(2),
    };
    let engine = views::MapSuggestions::run(&*h.state, &caller, input)
        .await
        .unwrap();
    let mcp = over_mcp(
        &h,
        &token,
        "suggest_map_changes",
        serde_json::json!({"limit": 2}),
    )
    .await;
    assert_eq!(mcp, engine, "suggest_map_changes");

    for feature in [None, Some("edit")] {
        let input = views::RelationsInput {
            project: "default".into(),
            filters: map_filters.clone(),
            feature: feature.map(str::to_owned),
            pick: openlens_engine::relations::Pick::default(),
        };
        let engine = views::MapRelations::run(&*h.state, &caller, input)
            .await
            .unwrap();
        let args = feature.map_or_else(
            || serde_json::json!({}),
            |f| serde_json::json!({"feature": f}),
        );
        let mcp = over_mcp(&h, &token, "feature_relations", args).await;
        assert_eq!(mcp, engine, "feature_relations {feature:?}");
    }

    // The caller's limits reach the command (#1149): no pair was used
    // together in 1,000 sessions.
    let args = serde_json::json!({"min_together": 1000, "sort": "lift"});
    let none = over_mcp(&h, &token, "feature_relations", args).await;
    assert_eq!(none["matched"], 0, "{none}");
    assert_eq!(none["limits"]["min_together"], 1000, "{none}");
    assert!(none["relations"].as_array().unwrap().is_empty(), "{none}");
    for bad in ["min_together=x", "min_difference=2", "limit=0", "sort=best"] {
        let path = format!("/api/projects/default/feature-map/relations?{bad}");
        let r = get(&h, &path, None, true).await;
        assert_eq!(r.status(), StatusCode::BAD_REQUEST, "{bad}");
    }

    for limit in [None, Some(1)] {
        let input = views::InsightsInput {
            project: "default".into(),
            filters: board_filters.clone(),
            pick: openlens_engine::candidates::Pick {
                limit,
                ..openlens_engine::candidates::Pick::default()
            },
        };
        let engine = views::Insights::run(&*h.state, &caller, input)
            .await
            .unwrap();
        let args = limit.map_or_else(
            || serde_json::json!({}),
            |n| serde_json::json!({"limit": n}),
        );
        let mcp = over_mcp(&h, &token, "insights", args).await;
        assert_eq!(mcp, engine, "insights, limit {limit:?}");
    }

    for by in [None, Some("role")] {
        let input = views::KpiInput {
            project: "default".into(),
            filters: board_filters.clone(),
            by: by.map(str::to_owned),
        };
        let engine = views::KpiReport::run(&*h.state, &caller, input)
            .await
            .unwrap();
        let args = by.map_or_else(|| serde_json::json!({}), |b| serde_json::json!({"by": b}));
        let mcp = over_mcp(&h, &token, "kpi_report", args).await;
        assert_eq!(mcp, engine, "kpi_report by {by:?}");
        holds(&engine["users"], "stickiness");
        holds(&engine["sessions"], "error_rate");
        holds(&engine["sessions"], "bounce_rate");
        assert_eq!(engine["breakdown"].is_null(), by.is_none(), "{engine}");
    }

    // The app's rhythm (#1098): one day of use is not a rhythm.
    let engine = usage::Rhythm::run(&*h.state, &caller, filtered(&map_filters))
        .await
        .unwrap();
    assert!(engine.app.rhythm.is_none() && engine.app.why.is_some());
    let engine = serde_json::to_value(engine).unwrap();
    let mcp = over_mcp(&h, &token, "rhythm", serde_json::json!({})).await;
    assert_eq!(mcp, engine, "rhythm");

    // The shape of use (#1105): its period and its feature reach it, and
    // an account too small to show is refused.
    let input = usage::ShapeInput {
        project: "default".into(),
        filters: map_filters.clone(),
        feature: Some("edit".into()),
        account: None,
        period: Some("month".into()),
    };
    let engine = usage::Shape::run(&*h.state, &caller, input).await.unwrap();
    assert_eq!(engine.period_from, "asked");
    let engine = serde_json::to_value(engine).unwrap();
    let args = serde_json::json!({"feature": "edit", "period": "month"});
    let mcp = over_mcp(&h, &token, "use_shape", args).await;
    assert_eq!(mcp, engine, "use_shape");
    for q in ["account=nobody", "period=decade"] {
        let path = format!("/api/projects/default/use-shape?{q}");
        let r = get(&h, &path, None, true).await;
        assert_eq!(r.status(), StatusCode::UNPROCESSABLE_ENTITY, "{q}");
    }
}

/// #961: the `pages` tool reads what the Pages and Heatmap tabs show, the
/// same hotspots and the same click map, and splits clicks by viewport
/// class.
#[tokio::test(flavor = "multi_thread")]
async fn the_pages_tool_shows_what_the_heatmap_shows_and_splits_by_viewport() {
    let h = harness();
    let mut events = Vec::new();
    for i in 0..5 {
        let (who, session) = (format!("u{i}"), format!("s{i}"));
        events.push(serde_json::json!({"event": "$pageview", "distinct_id": who, "session_id": session, "properties": {"$pathname": "/pricing"}}));
        // A phone: the narrow layout's "Pay" button, raged once.
        events.push(serde_json::json!({"event": "$click", "distinct_id": who, "session_id": session, "properties": {
            "$pathname": "/pricing", "$tag": "button", "$text": "Pay", "$x": 0.5, "$y": 900, "$vw": 390, "$rage": i == 0}}));
        // A desktop: "Compare plans", clicked twice.
        for y in [200, 220] {
            events.push(serde_json::json!({"event": "$click", "distinct_id": who, "session_id": session, "properties": {
                "$pathname": "/pricing", "$tag": "a", "$text": "Compare plans", "$x": 0.2, "$y": y, "$vw": 1440}}));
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
    let (_, token) = h
        .state
        .meta
        .create_api_token("read", None, "agent", openlens_meta::OWNER)
        .unwrap();
    let cookie = login_cookie(&h).await;

    // The list: the page's hotspots are the labels the heatmap ranks.
    let list = over_mcp(&h, &token, "pages", serde_json::json!({})).await;
    let page = list["pages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["path"] == "/pricing")
        .cloned()
        .unwrap();
    let hotspots = page["hotspots"].as_array().unwrap();
    assert!(!hotspots.is_empty(), "{page}");
    let html = body_text(
        get(
            &h,
            "/p/default/heatmap?path=%2Fpricing",
            Some(&cookie),
            false,
        )
        .await,
    )
    .await;
    for spot in hotspots {
        let label = spot["label"].as_str().unwrap();
        assert!(html.contains(label), "the heatmap ranks `{label}`");
    }
    let raged: i64 = hotspots.iter().map(|s| s["rage"].as_i64().unwrap()).sum();
    assert!(raged > 0, "the raged button shows as raged: {page}");

    // The click map: the cells and clicks the heatmap draws.
    let json = get(
        &h,
        "/p/default/heatmap.json?path=%2Fpricing",
        Some(&cookie),
        false,
    )
    .await;
    let drawn: serde_json::Value = serde_json::from_str(&body_text(json).await).unwrap();
    let map = over_mcp(&h, &token, "pages", serde_json::json!({"path": "/pricing"})).await;
    assert_eq!(map["cells"], drawn["map"]["cells"], "{map}");
    assert_eq!(map["clicks"], drawn["map"]["clicks"]);
    assert_eq!(map["columns"], drawn["columns"]);
    let elements = map["elements"].as_array().unwrap();
    assert!(
        elements.iter().any(|e| e["label"] == "Pay")
            && elements.iter().any(|e| e["label"] == "Compare plans"),
        "{map}"
    );
    // Every click with a width is in one class, and the classes add up.
    let per_class = |name: &str| {
        map["viewports"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["viewport"] == name)
            .and_then(|v| v["clicks"].as_i64())
            .unwrap()
    };
    let all = map["clicks"].as_i64().unwrap();
    assert!(per_class("mobile") > 0 && per_class("desktop") > per_class("mobile"));
    assert_eq!(
        per_class("mobile") + per_class("tablet") + per_class("desktop"),
        all
    );

    // One class: fewer clicks, only that layout's elements.
    let phone = over_mcp(
        &h,
        &token,
        "pages",
        serde_json::json!({"path": "/pricing", "viewport": "mobile"}),
    )
    .await;
    assert!(phone["clicks"].as_i64().unwrap() < all, "{phone}");
    assert_eq!(phone["clicks"].as_i64(), Some(per_class("mobile")));
    let labels: Vec<&str> = phone["elements"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["label"].as_str())
        .collect();
    assert!(
        labels.contains(&"Pay") && !labels.contains(&"Compare plans"),
        "{phone}"
    );
    assert!(phone["note"].is_string(), "the split says what it counts");
}

/// #961: the `session_digest` tool answers what `replays.digest` returns,
/// merging the session's events with its recording: the click the SDK
/// named, the rage burst, the button nothing answered, the corrected
/// field, the error, and never what the recorder masked.
#[tokio::test(flavor = "multi_thread")]
async fn the_session_digest_merges_events_and_recording_without_masked_text() {
    let h = harness();
    let t0 = chrono::Utc::now() - chrono::Duration::seconds(120);
    let ms0 = t0.timestamp_millis();
    let at = |ms: i64| {
        (t0 + chrono::Duration::milliseconds(ms))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    };
    let (who, session) = ("u1", "sd-1");
    let ev = |name: &str, ms: i64, props: serde_json::Value| serde_json::json!({"event": name, "distinct_id": who, "session_id": session, "timestamp": at(ms), "properties": props});
    let save = |ms: i64, rage: bool| {
        ev(
            "$click",
            ms,
            serde_json::json!({"$pathname": "/notes", "$tag": "button", "$text": "Save", "$feature": "notes.save", "$rage": rage}),
        )
    };
    let events = vec![
        ev("$pageview", 100, serde_json::json!({"$pathname": "/notes"})),
        save(12_000, false),
        ev(
            "$error",
            12_500,
            serde_json::json!({"$pathname": "/notes", "$kind": "error", "$message": "Save failed 422"}),
        ),
        save(14_000, false),
        save(14_200, true),
        save(14_400, true),
    ];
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

    // The recording: a page with a save button (masked text inside), a
    // help link and a title field; the field typed then shortened, the
    // button answered by the page, the link answered by nothing.
    let el = |id: i64, tag: &str, attrs: serde_json::Value, kids: Vec<serde_json::Value>| serde_json::json!({"type": 2, "id": id, "tagName": tag, "attributes": attrs, "childNodes": kids});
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
        {"type": 3, "timestamp": ms0 + 2_000, "data": {"source": 5, "id": 6, "text": "*****", "isChecked": false, "userTriggered": true}},
        {"type": 3, "timestamp": ms0 + 2_500, "data": {"source": 5, "id": 6, "text": "***", "isChecked": false, "userTriggered": true}},
        {"type": 3, "timestamp": ms0 + 12_000, "data": {"source": 2, "type": 2, "id": 5, "x": 5, "y": 5}},
        {"type": 3, "timestamp": ms0 + 12_300, "data": {"source": 0, "texts": [{"id": 5, "value": "More Masked"}], "attributes": [], "removes": [], "adds": []}},
        {"type": 3, "timestamp": ms0 + 30_000, "data": {"source": 2, "type": 2, "id": 7, "x": 5, "y": 50}},
        {"type": 3, "timestamp": ms0 + 31_500, "data": {"source": 1, "positions": [{"x": 1, "y": 1, "id": 3, "timeOffset": 0}]}}
    ]);
    let chunk = serde_json::json!({"key": h.key, "session_id": session, "distinct_id": who, "seq": 0, "events": rec});
    let (status, _) = post(&h, "/r", chunk.to_string().into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);

    let (_, token) = h
        .state
        .meta
        .create_api_token("read", None, "agent", openlens_meta::OWNER)
        .unwrap();
    let input = openlens_engine::commands::replays::DigestInput {
        project: "default".into(),
        session: session.into(),
        from: None,
        to: None,
    };
    let engine =
        openlens_engine::commands::replays::Digest::run(&*h.state, &Caller::default(), input)
            .await
            .unwrap();
    let engine = serde_json::to_value(engine).unwrap();
    let mcp = over_mcp(
        &h,
        &token,
        "session_digest",
        serde_json::json!({"session": session}),
    )
    .await;
    assert_eq!(mcp, engine, "session_digest");

    let moments = mcp["moments"].as_array().unwrap();
    let first = |kind: &str| moments.iter().find(|m| m["kind"] == kind).cloned();
    let rage = first("rage").expect("the burst on Save");
    // Labelled as `pages` labels it (D-154): the feature first, then the text.
    assert_eq!(rage["label"], rage["feature"], "{mcp}");
    assert!(rage["count"].as_i64().unwrap() >= 3);
    let dead = first("dead_click").expect("the help link nothing answered");
    assert!(dead["label"].as_str().unwrap().contains("help"), "{dead}");
    assert!(dead["ms"].as_i64() > rage["ms"].as_i64());
    let fixed = first("correction").expect("the shortened title");
    assert_eq!(fixed["field"], "title");
    assert!(first("error").is_some() && first("page").is_some(), "{mcp}");
    assert!(
        first("idle").is_some(),
        "a long pause before the dead click: {mcp}"
    );
    assert_eq!(
        moments.last().map(|m| m["kind"].clone()),
        Some(serde_json::json!("end"))
    );
    for m in moments {
        let link = m["link"].as_str().unwrap();
        assert!(link.contains("/replays/sd-1?t="), "{link}");
    }
    let text = mcp.to_string();
    for masked in ["Masked", "SECRET", "*****"] {
        assert!(!text.contains(masked), "{masked} leaked: {text}");
    }

    // A stretch, and refusals: a bad id, an unknown session.
    let part = over_mcp(
        &h,
        &token,
        "session_digest",
        serde_json::json!({"session": session, "from": 25, "to": 40}),
    )
    .await;
    let part = part["moments"].as_array().unwrap();
    assert!(!part.is_empty() && part.len() < moments.len());
    assert!(
        part.iter()
            .all(|m| (25_000..41_000).contains(&m["ms"].as_i64().unwrap()))
    );
    for bad in ["../x", "nope"] {
        let input = openlens_engine::commands::replays::DigestInput {
            project: "default".into(),
            session: bad.into(),
            from: None,
            to: None,
        };
        let r =
            openlens_engine::commands::replays::Digest::run(&*h.state, &Caller::default(), input)
                .await;
        assert!(
            matches!(r, Err(openlens_engine::commands::Error::Invalid(_))),
            "{bad}"
        );
    }
}
