//! Searches with no result and help asked for (#1104, D-220): counted by
//! page and feature, friction groups in the recorded sessions, their texts
//! for admins only and gone after 90 days; an app that sends none sees
//! nothing new.

use super::agent_views::over_mcp;
use super::*;

const MAP: &str = "features:
  - key: orders
    name: Orders
    entry: { routes: ['/orders'] }
  - key: billing
    name: Billing
    entry: { routes: ['/billing'] }
help: ['/help', 'https://docs.example.com']
";

async fn capture(h: &Harness, events: Vec<serde_json::Value>) {
    let body = serde_json::json!({ "key": h.key, "batch": events }).to_string();
    let (status, _) = post(h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
}

async fn read(h: &Harness, uri: &str) -> serde_json::Value {
    let r = get(h, uri, None, true).await;
    assert_eq!(r.status(), StatusCode::OK, "{uri}");
    serde_json::from_str(&body_text(r).await).unwrap()
}

/// One event of `who` on `path`, `secs` ago, in the session `s-<who>`.
fn ev(name: &str, who: &str, path: &str, secs: i64, extra: serde_json::Value) -> serde_json::Value {
    let mut props = extra;
    props["$pathname"] = serde_json::json!(path);
    let at = chrono::Utc::now() - chrono::Duration::seconds(secs);
    serde_json::json!({"event": name, "distinct_id": who, "session_id": format!("s-{who}"),
        "timestamp": at.to_rfc3339(), "properties": props})
}

#[tokio::test(flavor = "multi_thread")]
async fn searches_that_found_nothing_are_counted_and_only_admins_read_them() {
    let h = harness();
    h.state.meta.save_feature_map("default", MAP).unwrap();
    let said = "refund an order";
    let none = |q: &str| serde_json::json!({"$results": 0, "$text": q});
    capture(
        &h,
        vec![
            ev("$search", "u1", "/orders", 60, none(said)),
            ev("$search", "u2", "/orders", 50, none("Refund an Order")),
            // Found: counted, its text never kept, wherever it was put.
            ev(
                "$search",
                "u2",
                "/orders",
                40,
                serde_json::json!({"results": 4, "query": "Jane's order"}),
            ),
            ev("$search", "u3", "/billing", 30, none("vat number")),
            // Help: an element the app marks, a link the map lists, and a
            // link that only looks like one.
            ev(
                "$click",
                "u1",
                "/orders",
                20,
                serde_json::json!({"$tag": "button", "$help": true}),
            ),
            ev(
                "$click",
                "u1",
                "/billing",
                15,
                serde_json::json!({"$tag": "a", "$href": "/help/vat"}),
            ),
            ev(
                "$click",
                "u1",
                "/billing",
                10,
                serde_json::json!({"$tag": "a", "$href": "/helpers"}),
            ),
        ],
    )
    .await;

    let all = read(&h, "/api/projects/default/searches").await;
    assert_eq!(all["searches"], 4, "{all}");
    assert_eq!(all["no_result"], 3, "{all}");
    assert_eq!(all["people"], 3, "{all}");
    assert_eq!(all["help"], 2, "{all}");
    assert_eq!(all["texts"], true, "{all}");
    assert_eq!(all["places"][0]["page"], "/orders", "{all}");
    assert_eq!(all["places"][0]["feature"], "orders", "{all}");
    assert_eq!(all["top"][0]["searches"], 2, "{all}");
    assert_eq!(all["top"][0]["people"], 2, "{all}");
    assert!(!all.to_string().contains("Jane"), "{all}");

    let billing = read(&h, "/api/projects/default/searches?feature=billing").await;
    assert_eq!(billing["no_result"], 1, "{billing}");
    assert_eq!(billing["help"], 1, "{billing}");
    assert_eq!(billing["top"][0]["text"], "vat number", "{billing}");

    // The bounds are checked.
    for bad in ["days=0", "days=91", "limit=0", "limit=201"] {
        let uri = format!("/api/projects/default/searches?{bad}");
        let r = get(&h, &uri, None, true).await;
        assert_eq!(r.status(), StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }

    // The MCP tool answers the same.
    let (_, token) = h
        .state
        .meta
        .create_api_token("read", None, "agent", openlens_meta::OWNER)
        .unwrap();
    let mcp = over_mcp(&h, &token, "searches", serde_json::json!({})).await;
    assert_eq!(mcp, all);

    // The pages: texts for an admin, counts for a viewer.
    let owner = login_cookie(&h).await;
    let email = format!("viewer{}example.com", '@');
    let viewer = invite(
        &h,
        serde_json::json!({"email": email, "role": "viewer", "projects": ["default"]}),
    )
    .await;
    for uri in ["/p/default/pages", "/p/default/features/orders?tab=use"] {
        let page = body_text(get(&h, uri, Some(&owner), false).await).await;
        assert!(page.contains("Searches with no result"), "{uri}");
        assert!(page.to_lowercase().contains(said), "{uri}");
        let page = body_text(get(&h, uri, Some(&viewer), false).await).await;
        assert!(page.contains("Searches with no result"), "{uri}");
        assert!(
            page.contains("Only admins read what users searched"),
            "{uri}"
        );
        assert!(!page.to_lowercase().contains(said), "{uri}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_app_that_sends_no_search_sees_nothing_new() {
    let h = harness();
    h.state.meta.save_feature_map("default", MAP).unwrap();
    capture(
        &h,
        vec![ev("$pageview", "u1", "/orders", 60, serde_json::json!({}))],
    )
    .await;
    let all = read(&h, "/api/projects/default/searches").await;
    assert_eq!(all["searches"], 0, "{all}");
    assert_eq!(all["places"], serde_json::json!([]), "{all}");
    let owner = login_cookie(&h).await;
    for uri in ["/p/default/pages", "/p/default/features/orders?tab=use"] {
        let page = body_text(get(&h, uri, Some(&owner), false).await).await;
        assert!(!page.contains("Searches with no result"), "{uri}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn recorded_sessions_group_them_as_frictions_without_the_text() {
    let h = harness();
    h.state.meta.save_feature_map("default", MAP).unwrap();
    let t0 = chrono::Utc::now() - chrono::Duration::seconds(300);
    let ms0 = t0.timestamp_millis();
    capture(
        &h,
        vec![
            ev("$pageview", "u1", "/orders", 299, serde_json::json!({})),
            ev(
                "$search",
                "u1",
                "/orders",
                290,
                serde_json::json!({"$results": 0, "$text": "refund an order"}),
            ),
            ev(
                "$click",
                "u1",
                "/orders",
                280,
                serde_json::json!({"$tag": "a", "$text": "Guide", "$href": "/help"}),
            ),
        ],
    )
    .await;
    let rec = serde_json::json!([
        {"type": 4, "timestamp": ms0, "data": {"href": "https://app.test/orders", "width": 1280, "height": 800}},
        {"type": 2, "timestamp": ms0 + 10, "data": {"node": {"type": 0, "id": 1, "childNodes": [
            {"type": 2, "id": 2, "tagName": "html", "attributes": {}, "childNodes": []}]},
            "initialOffset": {"left": 0, "top": 0}}}
    ]);
    let chunk = serde_json::json!({"key": h.key, "session_id": "s-u1", "distinct_id": "u1", "seq": 0, "events": rec});
    let (status, _) = post(&h, "/r", chunk.to_string().into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);

    let r = read(&h, "/api/projects/default/frictions?feature=orders").await;
    let of = |kind: &str| {
        r["groups"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["kind"] == kind)
            .cloned()
            .unwrap_or_default()
    };
    assert_eq!(of("search_no_result")["page"], "/orders", "{r}");
    assert_eq!(of("search_no_result")["sessions"], 1, "{r}");
    assert_eq!(of("help")["element"], "Guide", "{r}");
    assert!(!r.to_string().contains("refund"), "{r}");
    // They count in the feature health's struggle signal.
    let health = read(&h, "/api/projects/default/features/orders/health").await;
    let kinds = health["frictions"].to_string();
    assert!(kinds.contains("search_no_result"), "{health}");
}
