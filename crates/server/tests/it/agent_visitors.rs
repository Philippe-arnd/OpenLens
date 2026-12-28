//! #1094 (D-233): an automated browser's events are filed apart at
//! ingestion, a claimed signature names nobody, and the read tells them.

use super::agent_views::over_mcp;
use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn planted_agents_are_filed_apart_and_named_by_no_one_but_a_signature() {
    let h = harness();
    let at = (chrono::Utc::now() - chrono::Duration::minutes(10)).to_rfc3339();
    let view = |user: &str, props: serde_json::Value| {
        serde_json::json!({"event": "$pageview", "distinct_id": user,
            "session_id": format!("s-{user}"), "timestamp": at, "properties": props})
    };
    let batch = [
        view("person", serde_json::json!({"$pathname": "/"})),
        view(
            "robot",
            serde_json::json!({"$pathname": "/", "$agent": "unknown"}),
        ),
        // Nobody names themselves.
        view(
            "liar",
            serde_json::json!({"$pathname": "/", "$agent": "agent.example",
            "$agent_by": "signature"}),
        ),
    ];
    let body = serde_json::json!({ "key": h.key, "batch": batch }).to_string();
    let (status, _) = post(&h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    // It says it is signed, with nothing to verify: a claim.
    let one = serde_json::json!({ "key": h.key,
        "batch": [view("claims", serde_json::json!({"$pathname": "/"}))] });
    let r = router(h.state.clone())
        .oneshot(
            Request::post("/capture")
                .header("content-type", "application/json")
                .header("signature-agent", "\"https://agent.example\"")
                .body(Body::from(one.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();

    let r = get(&h, "/api/projects/default/agent-visitors", None, true).await;
    assert_eq!(r.status(), StatusCode::OK);
    let v: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    assert_eq!(v["sessions"], 3, "{v}");
    let rows = v["agents"].as_array().unwrap();
    assert!(rows.iter().all(|r| r["agent"] == "unknown"), "{v}");
    let by = |k: &str| rows.iter().find(|r| r["by"] == k).unwrap()["sessions"].clone();
    assert_eq!((by("automation"), by("claim")), (2.into(), 1.into()), "{v}");
    let r = get(
        &h,
        "/api/projects/default/agent-visitors?days=99",
        None,
        true,
    )
    .await;
    assert!(r.status().is_client_error());

    // The same answer over MCP.
    let (_, token) = h
        .state
        .meta
        .create_api_token("read", None, "agent", openlens_meta::OWNER)
        .unwrap();
    let m = over_mcp(&h, &token, "agent_visitors", serde_json::json!({})).await;
    assert_eq!(m["sessions"], 3, "{m}");
}
