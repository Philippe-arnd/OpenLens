//! Users and visitors in the digest (#950, D-150), and a person's story (#1063).

use super::*;

/// Users are people (#950, D-150): one identified person and five
/// anonymous ids with a single page view each make one user among six
/// visitors, and a link previewer is neither.
#[tokio::test]
async fn the_digest_counts_people_as_users_and_robots_as_nobody() {
    let h = harness();
    openlens_server::identity::backfill(&h.state, "default")
        .await
        .unwrap();
    let send = |ua: &'static str, batch: serde_json::Value| {
        let state = h.state.clone();
        let body = serde_json::json!({"key": h.key, "batch": batch}).to_string();
        async move {
            router(state)
                .oneshot(
                    Request::post("/capture")
                        .header("content-type", "application/json")
                        .header("user-agent", ua)
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap()
                .status()
        }
    };
    let browser = "Mozilla/5.0 (X11; Linux x86_64; rv:132.0) Gecko/20100101 Firefox/132.0";
    let mut people = vec![
        serde_json::json!({"event": "$identify", "distinct_id": "owner", "properties": {"$role": "owner"}}),
        serde_json::json!({"event": "$pageview", "distinct_id": "owner", "properties": {"$pathname": "/app"}}),
    ];
    for i in 0..5 {
        people.push(serde_json::json!({"event": "$pageview", "distinct_id": format!("anon-{i}"), "properties": {"$pathname": "/"}}));
    }
    assert_eq!(
        send(browser, serde_json::Value::Array(people)).await,
        StatusCode::OK
    );
    let preview = serde_json::json!([{"event": "$pageview", "distinct_id": "preview", "properties": {"$pathname": "/"}}]);
    assert_eq!(
        send("Slackbot-LinkExpanding 1.0", preview).await,
        StatusCode::OK
    );
    openlens_server::flush_now(&h.state).unwrap();
    let v: serde_json::Value = serde_json::from_str(
        &body_text(get(&h, "/api/projects/default/digest", None, true).await).await,
    )
    .unwrap();
    let digest = &v["digest"];
    assert_eq!(digest["users"]["now"], 1, "{v}");
    assert_eq!(
        digest["visitors"]["now"], 6,
        "the previewer is no visitor: {v}"
    );
    let md = v["markdown"].as_str().unwrap();
    assert!(
        md.contains("**Active users:** 1 ") && md.contains("**All visitors:** 6 "),
        "{md}"
    );
}

/// A person's timeline carries their story (#1063): someone just active
/// is neither at risk nor gone, and has a stage in words.
#[tokio::test]
async fn a_persons_timeline_tells_whether_they_are_leaving() {
    let h = harness();
    post(&h, "/capture", batch(&h.key), false).await;
    openlens_server::flush_now(&h.state).unwrap();
    let resp = get(&h, "/api/projects/default/people/u1", None, true).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["story"]["risk"], "steady", "{}", v["story"]);
    assert!(v["story"]["stage_label"].is_string());
}
