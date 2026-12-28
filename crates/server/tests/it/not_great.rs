//! #1124: the share of *Not great* answers is a goal KPI (D-187). Once
//! answers come, `not_great` and `not_great:<feature>` (the answers on
//! the feature's pages) are suggested with their value. A goal on one is
//! tracked under its own label, lower being better, and a feature whose
//! pages got no answer is refused with why.

use serde_json::json;

use super::*;

async fn goals(h: &Harness) -> serde_json::Value {
    let r = get(h, "/api/projects/default/goals", None, true).await;
    assert_eq!(r.status(), StatusCode::OK);
    serde_json::from_str(&body_text(r).await).unwrap()
}

async fn set_goal(h: &Harness, body: serde_json::Value) -> (StatusCode, String) {
    let r = router(h.state.clone())
        .oneshot(
            Request::post("/api/projects/default/goals")
                .header("authorization", "Bearer adm_test")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = r.status();
    (status, body_text(r).await)
}

#[tokio::test]
async fn not_great_answers_are_a_goal_kpi_per_feature() {
    let h = harness();
    let r = router(h.state.clone())
        .oneshot(
            Request::put("/api/projects/default/feature-map")
                .header("authorization", "Bearer adm_test")
                .body(Body::from(
                    "features:\n  - key: export\n    name: Export\n    entry: { routes: ['/export'] }\n  - key: share\n    name: Share\n    entry: { routes: ['/share'] }\n",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    // Four answers on the export page, two of them *Not great*, and one
    // *Great* elsewhere: 2 of 5 for the app, 2 of 4 on export. Nobody
    // answered on the share page.
    let mut events = Vec::new();
    for (i, (level, path)) in [
        (1, "/export"),
        (1, "/export"),
        (2, "/export"),
        (3, "/export"),
        (3, "/"),
    ]
    .into_iter()
    .enumerate()
    {
        events.push(json!({"event": "$mood", "distinct_id": format!("p{i}"),
            "properties": {"$level": level, "$pathname": path}}));
    }
    let body = json!({ "key": h.key, "batch": events })
        .to_string()
        .into_bytes();
    let (status, _) = post(&h, "/capture", body, false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();

    let v = goals(&h).await;
    let suggested = |kpi: &str| {
        v["suggestions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["kpi"] == kpi)
            .cloned()
    };
    let app = suggested("not_great").expect("the app's share is suggested");
    assert!(
        (app["current"].as_f64().unwrap() - 0.4).abs() < 1e-9,
        "{app}"
    );
    assert_eq!(app["higher_is_better"], false, "{app}");
    assert_eq!(app["share"], true, "{app}");
    assert_eq!(app["label"], "Not great answers", "{app}");
    let export = suggested("not_great:export").expect("export's share is suggested");
    assert!(
        (export["current"].as_f64().unwrap() - 0.5).abs() < 1e-9,
        "{export}"
    );
    assert!(
        suggested("not_great:share").is_none(),
        "no answer on its pages: {v}"
    );

    let deadline = (chrono::Utc::now() + chrono::Duration::days(60))
        .format("%Y-%m-%d")
        .to_string();
    let (s, body) = set_goal(
        &h,
        json!({"kpi": "not_great:export", "target": 0.3, "deadline": deadline}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    let set: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(set["goal"]["up"], false, "lower is better: {set}");
    let v = goals(&h).await;
    let row = &v["goals"][0];
    assert_eq!(row["label"], "Not great answers on export", "{row}");
    assert!(
        (row["current"].as_f64().unwrap() - 0.5).abs() < 1e-9,
        "{row}"
    );

    let (s, body) = set_goal(
        &h,
        json!({"kpi": "not_great:share", "target": 0.1, "deadline": deadline}),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert!(body.contains("has no value yet"), "{body}");
}
