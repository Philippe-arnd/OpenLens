//! The agent tools' views are engine commands (#690, rule 10): each MCP
//! tool answers what its command returns, over the same fixture.

use openlens_engine::commands::{Caller, Command, views};
use openlens_engine::{Filters, Window};

use super::*;

/// What `tool` answers over `POST /mcp` with `args`, as JSON.
async fn over_mcp(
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
    // windows, the board's release window, days in UTC (D-137).
    let map_filters = Filters::default();
    let board_filters = Filters {
        window: Window::Release,
        ..map_filters.clone()
    };
    let caller = Caller::default();
    let filtered = |filters: &Filters| views::FilteredInput {
        project: "default".into(),
        filters: filters.clone(),
    };

    let engine = views::MapOverview::run(&h.state, &caller, filtered(&map_filters))
        .await
        .unwrap();
    let mcp = over_mcp(&h, &token, "map_overview", serde_json::json!({})).await;
    assert_eq!(mcp, engine, "map_overview");
    assert!(engine["features"].is_array(), "{engine}");

    let input = views::SuggestionsInput {
        project: "default".into(),
        filters: map_filters.clone(),
        limit: Some(2),
    };
    let engine = views::MapSuggestions::run(&h.state, &caller, input)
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
        };
        let engine = views::MapRelations::run(&h.state, &caller, input)
            .await
            .unwrap();
        let args = feature.map_or_else(
            || serde_json::json!({}),
            |f| serde_json::json!({"feature": f}),
        );
        let mcp = over_mcp(&h, &token, "feature_relations", args).await;
        assert_eq!(mcp, engine, "feature_relations {feature:?}");
    }

    let engine = views::Insights::run(&h.state, &caller, filtered(&board_filters))
        .await
        .unwrap();
    let mcp = over_mcp(&h, &token, "insights", serde_json::json!({})).await;
    assert_eq!(mcp, engine, "insights");

    for by in [None, Some("role")] {
        let input = views::KpiInput {
            project: "default".into(),
            filters: board_filters.clone(),
            by: by.map(str::to_owned),
        };
        let engine = views::KpiReport::run(&h.state, &caller, input)
            .await
            .unwrap();
        let args = by.map_or_else(|| serde_json::json!({}), |b| serde_json::json!({"by": b}));
        let mcp = over_mcp(&h, &token, "kpi_report", args).await;
        assert_eq!(mcp, engine, "kpi_report by {by:?}");
        assert_eq!(engine["breakdown"].is_null(), by.is_none(), "{engine}");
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
