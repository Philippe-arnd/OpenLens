//! #1149: `insights` returns every comparison made, with its numbers and
//! no verdict; the caller filters, a cut answer says how many it leaves
//! out, and no account is ever named.

use super::agent_views::over_mcp;
use super::next_actions_frictions::dead_help_links;
use super::*;

/// The largest answer an MCP tool should send.
const MAX_ANSWER: usize = 50 * 1024;

#[tokio::test(flavor = "multi_thread")]
async fn insights_gives_what_was_compared_and_the_caller_filters() {
    let h = harness();
    dead_help_links(&h).await;
    // One person of an account of one: never named.
    let ev = |name: &str| {
        serde_json::json!({"event": name, "distinct_id": "solo-ada", "session_id": "tiny-1",
        "properties": {"$account": "tinyco", "$pathname": "/notes"}})
    };
    let body = serde_json::json!({ "key": h.key, "batch": [ev("$pageview"), ev("$click")] });
    let (status, _) = post(&h, "/capture", body.to_string().into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let (_, token) = h
        .state
        .meta
        .create_api_token("read", None, "agent", openlens_meta::OWNER)
        .unwrap();

    let all = over_mcp(&h, &token, "insights", serde_json::json!({})).await;
    let list = all["candidates"].as_array().unwrap();
    let count = |v: &serde_json::Value, k: &str| v[k].as_u64().unwrap() as usize;
    assert!(!list.is_empty(), "{all}");
    assert_eq!(count(&all, "matched"), count(&all, "compared"), "{all}");
    assert_eq!(
        count(&all, "left_out"),
        count(&all, "matched") - list.len(),
        "{all}"
    );
    for c in list {
        for told in ["title", "next_step", "score"] {
            assert!(c.get(told).is_none(), "a number, not a conclusion: {c}");
        }
        assert!(c["a"]["n"].is_i64() || c["a"]["n"].is_u64(), "{c}");
        // A friction with no recording in the days before has no change.
        let alone = c["kind"] == "friction" && c["b"]["n"] == 0;
        assert_eq!(c["difference"].is_null(), alone, "{c}");
        assert!(c.get("interval").is_some() && c.get("p").is_some(), "{c}");
    }
    assert!(all.to_string().len() < MAX_ANSWER);

    // Cut to one: it says how many it left out.
    let one = over_mcp(&h, &token, "insights", serde_json::json!({"limit": 1})).await;
    assert_eq!(one["candidates"].as_array().unwrap().len(), 1, "{one}");
    assert_eq!(count(&one, "left_out"), count(&all, "matched") - 1);

    // One kind, then a size nothing has.
    let args = serde_json::json!({"kind": "friction", "limit": 100});
    let frictions = over_mcp(&h, &token, "insights", args).await;
    let kept = frictions["candidates"].as_array().unwrap();
    assert!(!kept.is_empty(), "{frictions}");
    assert!(kept.iter().all(|c| c["kind"] == "friction"), "{frictions}");
    let args = serde_json::json!({"min_size": 100_000});
    let none = over_mcp(&h, &token, "insights", args).await;
    assert_eq!(count(&none, "matched"), 0, "{none}");
    assert_eq!(count(&none, "compared"), count(&all, "compared"), "{none}");
    assert_eq!(none["limits"]["min_size"], 100_000, "{none}");

    // No filter names an account.
    for args in [
        serde_json::json!({"min_size": 0, "limit": 100}),
        serde_json::json!({"sort": "size", "limit": 100}),
        serde_json::json!({"min_difference": 0, "sort": "difference", "limit": 100}),
    ] {
        let v = over_mcp(&h, &token, "insights", args).await;
        assert!(!v.to_string().contains("tinyco"), "{v}");
    }

    // What is not a limit is refused, never ignored.
    for bad in [
        "kind=nope",
        "limit=0",
        "limit=101",
        "min_size=many",
        "min_size=-1",
        "min_difference=-0.1",
        "min_difference=nan",
        "sort=best",
    ] {
        let path = format!("/api/projects/default/insights?{bad}");
        let r = get(&h, &path, None, true).await;
        assert_eq!(r.status(), StatusCode::BAD_REQUEST, "{bad}");
    }
}
