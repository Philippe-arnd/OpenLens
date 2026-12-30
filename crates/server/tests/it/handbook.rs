//! #1081: the product handbook (`features.handbook`, D-174): every feature
//! of the map by area, the health read in the background then kept, the
//! same through the API, the page, the Markdown and MCP; an owner shown by
//! their display name, never a feedback text.

use super::agent_views::over_mcp;
use super::*;

const MAP: &str = "features:
  - key: checkout
    name: Checkout
    area: Buying
    owner: ana@example.com
    purpose: Pay for the cart
    entry: { routes: ['/checkout'] }
  - key: export
    name: Export
    owner: product
    entry: { routes: ['/export'] }
";

/// What someone wrote in a feedback: never in the handbook.
const SAID: &str = "the card form ate my address";

async fn api(h: &Harness) -> (StatusCode, serde_json::Value) {
    let r = get(h, "/api/projects/default/handbook", None, true).await;
    let status = r.status();
    let v = serde_json::from_str(&body_text(r).await).unwrap_or_default();
    (status, v)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_handbook_lists_every_feature_then_its_health() {
    let h = harness();
    // No map yet: refused, and the page says why.
    assert_eq!(api(&h).await.0, StatusCode::UNPROCESSABLE_ENTITY);

    h.state.meta.save_feature_map("default", MAP).unwrap();
    let ana = h
        .state
        .meta
        .upsert_user("ana@example.com", "viewer", None)
        .unwrap();
    h.state
        .meta
        .update_user(&ana.id, Some("Ana Lima"), "ana@example.com", "viewer", None)
        .unwrap();
    let at = (chrono::Utc::now() - chrono::Duration::minutes(10)).to_rfc3339();
    let mut events = Vec::new();
    for i in 0..6 {
        let who = format!("b{i}");
        events.push(serde_json::json!({"event": "$pageview", "distinct_id": who, "session_id": format!("s-{who}"),
            "timestamp": at, "properties": {"$pathname": "/checkout"}}));
        events.push(serde_json::json!({"event": "$feedback", "distinct_id": who, "session_id": format!("s-{who}"),
            "timestamp": at, "properties": {"$text": SAID, "$about": "checkout", "$rating": 4}}));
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

    // The first read answers at once: every feature, by area, and the
    // health said to be being read.
    let (status, first) = api(&h).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first["features"], 2, "{first}");
    assert_eq!(first["areas"][0]["name"], "Buying", "{first}");
    assert_eq!(first["areas"][1]["name"], serde_json::Value::Null);
    let checkout = &first["areas"][0]["features"][0];
    assert_eq!(checkout["key"], "checkout");
    assert_eq!(checkout["owner"]["member"], "Ana Lima", "{first}");
    // No weekly digest is sent here (#1113).
    assert_eq!(checkout["owner_news"], "named in alerts only", "{first}");
    assert_eq!(
        first["areas"][1]["features"][0]["owner"]["not_routed"],
        "no team member has this email or display name"
    );
    if first["health_read_at"].is_null() {
        assert!(
            first["notes"][0].as_str().unwrap().contains("being read"),
            "{first}"
        );
    }

    // Then the health arrives, the feature page's own.
    let mut read = first;
    for _ in 0..200 {
        if !read["health_read_at"].is_null() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        read = api(&h).await.1;
    }
    assert!(!read["health_read_at"].is_null(), "never read: {read}");
    let health = &read["areas"][0]["features"][0]["health"];
    let page = get(
        &h,
        "/api/projects/default/features/checkout/health",
        None,
        true,
    )
    .await;
    let page: serde_json::Value = serde_json::from_str(&body_text(page).await).unwrap();
    assert_eq!(health["summary"], page["summary"], "{read}");
    assert_eq!(health["feedback"][0], 6, "{read}");
    assert_eq!(read["areas"][1]["features"][0]["health"]["users"], 0);
    // Who uses each feature is what Home says (#1442).
    let home = get(&h, "/api/projects/default/board", None, true).await;
    let home: serde_json::Value = serde_json::from_str(&body_text(home).await).unwrap();
    assert_eq!(read["use_period"], home["window"]["label"], "{read}");
    for (area, key) in [(0, "checkout"), (1, "export")] {
        let used = &read["areas"][area]["features"][0]["use"];
        let all = home["features"].as_array().unwrap();
        let on_home = all.iter().find(|x| x["key"] == key).unwrap();
        for k in ["users", "share"] {
            assert_eq!(used[k], on_home[k], "{key} {k}: {used}");
        }
        // Neither has a success event: that is not 0% of its users.
        assert!(used.get("finished").is_none(), "{used}");
    }
    let markdown = read["markdown"].as_str().unwrap();
    assert!(markdown.starts_with("# Product handbook"), "{markdown}");
    assert!(markdown.contains("### Checkout (`checkout`)"), "{markdown}");
    // Counts and the mean, never what people wrote.
    assert!(!read.to_string().contains(SAID), "{read}");

    // The page and the Markdown say the same; MCP answers the same.
    let cookie = login_cookie(&h).await;
    let page = body_text(get(&h, "/p/default/handbook", Some(&cookie), false).await).await;
    for s in [
        "Handbook",
        "Checkout",
        "Export",
        "Ana Lima",
        "Pay for the cart",
    ] {
        assert!(page.contains(s), "{s} missing");
    }
    assert!(!page.contains(SAID));
    let md = get(&h, "/p/default/handbook.md", Some(&cookie), false).await;
    assert_eq!(md.status(), StatusCode::OK);
    assert!(
        md.headers()["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/markdown")
    );
    let md = body_text(md).await;
    assert!(md.starts_with("# Product handbook"));
    // The page holds that text, whole, for *Copy for your agent* (#1443).
    let block = page.split_once(r#"id="handbook-text""#).unwrap().1;
    let block = block.split_once("<code>").unwrap().1;
    let block = block.split_once("</code></pre>").unwrap().0;
    let block = [
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&amp;", "&"),
    ]
    .iter()
    .fold(block.to_owned(), |text, (from, to)| text.replace(from, to));
    assert_eq!(block, md);
    let (_, token) = h
        .state
        .meta
        .create_api_token("read", None, "agent", openlens_meta::OWNER)
        .unwrap();
    let mcp = over_mcp(&h, &token, "handbook", serde_json::json!({})).await;
    assert_eq!(mcp["features"], 2, "{mcp}");
    assert_eq!(mcp["health_read_at"], read["health_read_at"], "{mcp}");
}
