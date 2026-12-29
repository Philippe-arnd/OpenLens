//! MCP over Streamable HTTP (#780): `POST /mcp`, API tokens only, the
//! REST API's rules for every tool call.

use super::*;

async fn rpc(
    h: &Harness,
    uri: &str,
    token: &str,
    origin: Option<&str>,
    body: String,
) -> (StatusCode, serde_json::Value) {
    let mut req = Request::post(uri)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .header("host", "localhost:8686");
    if let Some(o) = origin {
        req = req.header("origin", o);
    }
    let r = router(h.state.clone())
        .oneshot(req.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    let status = r.status();
    let text = body_text(r).await;
    (
        status,
        serde_json::from_str(&text).unwrap_or(serde_json::Value::Null),
    )
}

fn msg(id: u64, method: &str, params: serde_json::Value) -> String {
    serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

fn tool_names(v: &serde_json::Value) -> Vec<String> {
    v["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str().map(str::to_owned))
        .collect()
}

/// The JSON of a tool result, error or not, out of its untrusted-data
/// envelope (SEC-E).
fn result_json(v: &serde_json::Value) -> serde_json::Value {
    let text = v["result"]["content"][0]["text"].as_str().unwrap();
    serde_json::from_str(openlens_mcp::unwrap_envelope(text).unwrap()).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_uses_the_tools_over_http_with_its_token() {
    let h = harness();
    let (t, read) = h
        .state
        .meta
        .create_api_token("read", None, "agent", openlens_meta::OWNER)
        .unwrap();
    let init = msg(
        1,
        "initialize",
        serde_json::json!({"protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "claude-code", "version": "2.1"}}),
    );
    let (s, v) = rpc(&h, "/mcp", &read, Some("http://localhost:8686"), init).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(
        v["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("onboarding")
    );
    let row = h
        .state
        .meta
        .api_tokens()
        .unwrap()
        .into_iter()
        .find(|x| x.id == t.id)
        .unwrap();
    assert_eq!(
        row.last_client.as_deref(),
        Some("claude-code/2.1 (mcp http)")
    );

    let (_, list) = rpc(
        &h,
        "/mcp",
        &read,
        None,
        msg(2, "tools/list", serde_json::json!({})),
    )
    .await;
    let names = tool_names(&list);
    assert!(names.contains(&"projects".to_owned()) && names.contains(&"onboarding".to_owned()));
    assert!(
        !names.contains(&"set_alerts".to_owned()),
        "the product profile by default"
    );

    let call = |id, name: &str, args: serde_json::Value| {
        msg(
            id,
            "tools/call",
            serde_json::json!({"name": name, "arguments": args}),
        )
    };
    let (_, v) = rpc(
        &h,
        "/mcp",
        &read,
        None,
        call(3, "projects", serde_json::json!({})),
    )
    .await;
    assert_eq!(v["result"]["isError"], false, "{v}");
    assert!(
        v["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("default")
    );

    // A write with a read token: the API's refusal, as a tool error.
    let (_, v) = rpc(
        &h,
        "/mcp",
        &read,
        None,
        call(4, "init", serde_json::json!({"name": "Read-only attempt"})),
    )
    .await;
    assert_eq!(v["result"]["isError"], true, "{v}");
    assert!(
        result_json(&v)["error"].as_str().unwrap().contains("403"),
        "{v}"
    );

    // No file access: a path is refused, the map's text is linted alone.
    let (_, v) = rpc(
        &h,
        "/mcp",
        &read,
        None,
        call(
            5,
            "lint_feature_map",
            serde_json::json!({"file": "/etc/passwd"}),
        ),
    )
    .await;
    assert_eq!(v["result"]["isError"], true, "{v}");
    assert!(
        result_json(&v)["error"]
            .as_str()
            .unwrap()
            .contains("`content`"),
        "{v}"
    );
    let map = "features:\n  - key: home\n    name: Home\n    entry: { routes: ['/'] }\n";
    let (_, v) = rpc(
        &h,
        "/mcp",
        &read,
        None,
        call(6, "lint_feature_map", serde_json::json!({"content": map})),
    )
    .await;
    let text = v["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("\"code_checked\": false") || text.contains("\"code_checked\":false"),
        "{text}"
    );

    // The ops profile serves the ops tools.
    let (_, ops) = rpc(
        &h,
        "/mcp?profile=ops",
        &read,
        None,
        msg(7, "tools/list", serde_json::json!({})),
    )
    .await;
    let names = tool_names(&ops);
    assert!(names.contains(&"set_alerts".to_owned()) && !names.contains(&"board".to_owned()));

    // A notification gets no answer.
    let note =
        serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string();
    let (s, _) = rpc(&h, "/mcp", &read, None, note).await;
    assert_eq!(s, StatusCode::ACCEPTED);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_endpoint_refuses_what_it_must() {
    let h = harness();
    let (_, read) = h
        .state
        .meta
        .create_api_token("read", None, "agent", openlens_meta::OWNER)
        .unwrap();
    let list = || msg(1, "tools/list", serde_json::json!({}));
    // The admin token, an unknown token, no token: 401.
    for token in ["adm_test", "olt_nope", ""] {
        let (s, _) = rpc(&h, "/mcp", token, None, list()).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{token}");
    }
    // Another site's page.
    let (s, _) = rpc(&h, "/mcp", &read, Some("https://evil.example"), list()).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    // Over 4 MB, not JSON, a batch.
    let big = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\",\"pad\":\"{}\"}}",
        "x".repeat(5 * 1024 * 1024)
    );
    let (_, v) = rpc(&h, "/mcp", &read, None, big).await;
    assert_eq!(v["error"]["code"], -32600, "{v}");
    let (_, v) = rpc(&h, "/mcp", &read, None, "nope".into()).await;
    assert_eq!(v["error"]["code"], -32700);
    let (_, v) = rpc(&h, "/mcp", &read, None, format!("[{}]", list())).await;
    assert_eq!(v["error"]["code"], -32600);
    // No stream.
    let r = router(h.state.clone())
        .oneshot(
            Request::get("/mcp")
                .header("authorization", format!("Bearer {read}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::METHOD_NOT_ALLOWED);
}

/// A store that cannot say whether a token is known does not make it a wrong
/// one: the agent is told to try again, and its address is not locked out.
#[tokio::test(flavor = "multi_thread")]
async fn a_token_that_could_not_be_checked_is_not_a_wrong_one() {
    let h = harness();
    let (_, read) = h
        .state
        .meta
        .create_api_token("read", None, "agent", openlens_meta::OWNER)
        .unwrap();
    let call = |uri: &'static str, token: String| {
        let list = msg(1, "tools/list", serde_json::json!({}));
        let req = if uri == "/mcp" {
            Request::post(uri).header("content-type", "application/json")
        } else {
            Request::get(uri)
        };
        let req = req
            .header("authorization", format!("Bearer {token}"))
            .header("x-forwarded-for", "198.51.100.61")
            .body(Body::from(list))
            .unwrap();
        router(h.state.clone()).oneshot(req)
    };
    h.state.meta.lose_table_for_tests("api_tokens").unwrap();
    // More than the wrong tokens one address may send.
    for _ in 0..20 {
        for uri in ["/mcp", "/api/projects"] {
            let r = call(uri, read.clone()).await.unwrap();
            assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE, "{uri}");
            let said = body_text(r).await;
            assert!(!said.contains(&read) && !said.contains("no such table"));
        }
    }
    h.state.meta.find_table_for_tests("api_tokens").unwrap();
    for uri in ["/mcp", "/api/projects"] {
        let good = call(uri, read.clone()).await.unwrap();
        assert_eq!(good.status(), StatusCode::OK, "{uri}");
        let wrong = call(uri, "olt_nope".to_owned()).await.unwrap();
        assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED, "{uri}");
    }
}

/// The ops profile's `tokens` lists what `GET /api/tokens` (the page's
/// command) lists (#807), and a disabled owner's token is refused here too.
#[tokio::test(flavor = "multi_thread")]
async fn mcp_lists_the_tokens_the_api_lists_and_follows_the_owner() {
    let h = harness();
    let meta = &h.state.meta;
    let (_, admin) = meta
        .create_api_token("admin", None, "ops agent", openlens_meta::OWNER)
        .unwrap();
    meta.upsert_user("boss@example.org", "admin", None).unwrap();
    let ann = meta.upsert_user("ann@example.org", "admin", None).unwrap();
    let (_, hers) = meta
        .create_api_token("read", None, "hers", &ann.id)
        .unwrap();
    let call = msg(
        1,
        "tools/call",
        serde_json::json!({"name": "tokens", "arguments": {}}),
    );
    let (s, v) = rpc(&h, "/mcp?profile=ops", &admin, None, call).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["result"]["isError"], false, "{v}");
    let text = v["result"]["content"][0]["text"].as_str().unwrap();
    let over_mcp: serde_json::Value =
        serde_json::from_str(openlens_mcp::unwrap_envelope(text).unwrap()).unwrap();
    let ids = |v: &serde_json::Value| -> Vec<String> {
        v["tokens"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["id"].as_str().unwrap().to_owned())
            .collect()
    };
    let r = router(h.state.clone())
        .oneshot(
            Request::get("/api/tokens")
                .header("authorization", "Bearer adm_test")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let over_api: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    assert_eq!(ids(&over_mcp), ids(&over_api));
    assert!(ids(&over_api).len() > 1);

    meta.set_user_disabled(&ann.id, true).unwrap();
    let init = msg(2, "tools/list", serde_json::json!({}));
    let (s, _) = rpc(&h, "/mcp", &hers, None, init).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

/// The links in an answer are those of the address the client uses, not of
/// the hop behind the proxy.
#[tokio::test(flavor = "multi_thread")]
async fn answers_link_to_the_address_the_proxy_gives() {
    let h = harness();
    let (_, write) = h
        .state
        .meta
        .create_api_token("write", None, "agent", openlens_meta::OWNER)
        .unwrap();
    let call = msg(
        1,
        "tools/call",
        serde_json::json!({"name": "init", "arguments": {"name": "Shop"}}),
    );
    let r = router(h.state.clone())
        .oneshot(
            Request::post("/mcp")
                .header("authorization", format!("Bearer {write}"))
                .header("host", "inner:8686")
                .header("x-forwarded-host", "lens.example")
                .header("x-forwarded-proto", "https")
                .body(Body::from(call))
                .unwrap(),
        )
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    assert_eq!(
        result_json(&v)["guide"],
        "https://lens.example/agents.md",
        "{v}"
    );
}

/// More calls at once than the blocking pool has threads: each needs a
/// second thread to finish, and they all do.
#[test]
fn many_calls_at_once_are_all_answered() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(40)
        .enable_all()
        .build()
        .unwrap();
    let done = rt.block_on(async {
        let h = harness();
        let (_, read) = h
            .state
            .meta
            .create_api_token("read", None, "agent", openlens_meta::OWNER)
            .unwrap();
        let call = msg(
            1,
            "tools/call",
            serde_json::json!({"name": "projects", "arguments": {}}),
        );
        let mut calls = tokio::task::JoinSet::new();
        for _ in 0..100 {
            let app = router(h.state.clone());
            let req = Request::post("/mcp")
                .header("authorization", format!("Bearer {read}"))
                .body(Body::from(call.clone()))
                .unwrap();
            calls.spawn(async move { app.oneshot(req).await.unwrap().status() });
        }
        tokio::time::timeout(std::time::Duration::from_secs(60), calls.join_all()).await
    });
    rt.shutdown_background();
    let done = done.expect("the calls wait for each other");
    assert!(done.iter().all(|s| *s == StatusCode::OK), "{done:?}");
}

/// Both tools that change a flag send the mark the agent read (D-351).
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_does_not_undo_a_change_of_a_flag_it_did_not_read() {
    let h = harness();
    let (_, write) = h
        .state
        .meta
        .create_api_token("write", None, "agent", openlens_meta::OWNER)
        .unwrap();
    let call = |name: &'static str, args: serde_json::Value| {
        let params = serde_json::json!({"name": name, "arguments": args});
        rpc(&h, "/mcp", &write, None, msg(1, "tools/call", params))
    };
    let (_, v) = call(
        "set_flag",
        serde_json::json!({"key": "editor", "rollout": 10}),
    )
    .await;
    assert_eq!(v["result"]["isError"], false, "{v}");
    let (_, v) = call("flags", serde_json::json!({})).await;
    let read = result_json(&v)["flags"][0]["mark"].clone();
    assert!(read.is_string(), "{v}");
    let (_, v) = call(
        "update_flag",
        serde_json::json!({"key": "editor", "rollout": 50}),
    )
    .await;
    assert_eq!(v["result"]["isError"], false, "without a mark: {v}");
    for name in ["set_flag", "update_flag"] {
        let change = serde_json::json!({"key": "editor", "rollout": 20, "seen": read});
        let (_, v) = call(name, change).await;
        assert_eq!(v["result"]["isError"], true, "{name}: {v}");
        assert!(v.to_string().contains("changed since you read it"), "{v}");
    }
    let stored = h.state.meta.flags("default").unwrap();
    assert!(stored[0].contains("\"rollout\":50"), "{stored:?}");
}
