//! Each tab of a feature's page reads only what it shows (#1193), and shows
//! what it showed when the page read everything for every tab.

use axum::http::StatusCode;
use openlens_engine::feature_health::{Measures, describe};
use openlens_engine::maphealth::{PARTS, feature_context_of};
use openlens_engine::{FeatureContext, Filters, History};
use openlens_ui::{FeatureMeasure, FeatureOverview, FeaturePage, ProjectInfo, TABS, tab_parts};
use serde_json::json;

use super::{
    Body, Harness, Request, ServiceExt, body_text, get, harness, login_cookie, post, router,
};

const MAP: &str = "features:\n  - key: reading\n    name: Reading\n    success: doc_read\n    entry: { routes: ['/docs/*'] }\n  - key: edit\n    name: Edit\n    requires: [reading]\n    entry: { routes: ['/edit/*'] }\n";

/// Four people who use *reading* in the release 1.2.0 with a flag on. Two of
/// them reach its success, and one meets an error.
pub(super) async fn seeded() -> Harness {
    let h = harness();
    h.state.meta.save_feature_map("default", MAP).unwrap();
    let mut events = Vec::new();
    for i in 0..4 {
        // Each at their own time: the latest sessions are in one order.
        let at = (chrono::Utc::now() - chrono::Duration::minutes(10 + i)).to_rfc3339();
        let mut add = |event: &str, more: serde_json::Value| {
            let mut props =
                json!({"$pathname": "/docs/1", "$flags": "beta-x", "$release": "1.2.0"});
            for (k, v) in more.as_object().unwrap() {
                props[k] = v.clone();
            }
            events.push(json!({"event": event, "distinct_id": format!("u{i}"), "session_id": format!("s{i}"), "timestamp": at, "properties": props}));
        };
        add("$identify", json!({}));
        add("$pageview", json!({}));
        add("$click", json!({}));
        if i < 2 {
            add("doc_read", json!({}));
        }
        if i == 0 {
            add("$error", json!({"$message": "Boom"}));
        }
    }
    let body = json!({ "key": h.key, "batch": events }).to_string();
    let (status, _) = post(&h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    h
}

/// The context of *reading*, with these parts only.
async fn context(h: &Harness, parts: &[&str]) -> FeatureContext {
    let map = openlens_featuremap::parse(MAP).map.unwrap();
    let history = History::load(&h.state.meta, "default", "production");
    let (q, f) = (&h.state.query, Filters::default());
    let ctx = feature_context_of(q, "default", &map, &history, &f, "reading", parts).await;
    ctx.unwrap().unwrap()
}

/// `tab` of the page, made of `ctx`, without the numbers of its tooltips:
/// they go on from one page to the next.
fn render(ctx: &FeatureContext, tab: &str) -> String {
    let map = openlens_featuremap::parse(MAP).map.unwrap();
    let sessions: Vec<_> = ctx.sessions.iter().collect();
    let health = describe("reading", "Reading", "production", Measures::default());
    let bar = openlens_engine::Board::default();
    let first = FeatureOverview {
        bar: &bar,
        shown: FeatureMeasure::Used,
        trend: None,
        compared: false,
        at_most: None,
        health: Some(&health),
        waiting: Some(0),
    };
    let page = openlens_ui::feature_page(&FeaturePage {
        p: &ProjectInfo {
            id: "default",
            name: "Default",
            key: "k",
        },
        feature: &map.features[0],
        ctx,
        tab,
        filters: &Filters::default(),
        replays: &sessions,
        versions: &[],
        prev: None,
        next: None,
        paths: None,
        task_time: None,
        overview: Some(&first),
        searches: None,
        ai: None,
    })
    .into_string();
    let digit = |c: char| c.is_ascii_digit();
    let pieces = page.split("col-").map(|x| x.trim_start_matches(digit));
    pieces.collect::<Vec<_>>().join("col-")
}

#[tokio::test]
async fn a_tab_reads_only_what_it_shows_and_shows_what_it_did() {
    let h = seeded().await;
    let whole = context(&h, &PARTS).await;
    assert!(whole.unread.is_empty(), "{:?}", whole.unread);
    for tab in TABS {
        let parts = tab_parts(tab);
        let shown = render(&whole, tab);
        assert_eq!(render(&context(&h, parts).await, tab), shown, "{tab}");
        // Each of its parts is on it: this test would see one missing.
        for part in parts {
            let others: Vec<&str> = parts.iter().copied().filter(|p| p != part).collect();
            let without = render(&context(&h, &others).await, tab);
            assert_ne!(without, shown, "{tab} does not show {part}");
        }
    }

    // The page itself, with its numbers: 4 people, 2 of them succeeded.
    let owner = login_cookie(&h).await;
    for (tab, needles) in [
        (
            "overview",
            &["More about Reading", ">100%<", "Finished"][..],
        ),
        ("use", &["fall back to", "Paths to its success"]),
        ("errors", &["Boom"]),
        ("flags", &["beta-x", "100% of its users", "50%"]),
        ("releases", &["1.2.0", "50%"]),
    ] {
        let uri = format!("/p/default/features/reading?tab={tab}");
        let page = get(&h, &uri, Some(&owner), false).await;
        assert_eq!(page.status(), StatusCode::OK, "{tab}");
        let page = body_text(page).await;
        for needle in needles {
            assert!(page.contains(needle), "{tab}: no {needle}: {page}");
        }
    }
}

/// The map has its own address (D-396): the one it had opens it with what
/// was asked, a page opened before still saves, and a feature may be named
/// `map`.
#[tokio::test]
async fn the_old_address_of_the_map_opens_it_and_still_saves() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let yaml = "features:\n  - key: map\n    name: City map\n    entry: { routes: ['/city'] }\n";
    let form = format!("action=save&yaml={}", openlens_ui::url_enc(yaml));
    for from in ["features", "map"] {
        let saved = router(h.state.clone())
            .oneshot(
                Request::post(format!("/p/default/{from}"))
                    .header("cookie", &owner)
                    .header("origin", "http://localhost:8686")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from(form.clone()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(saved.status(), StatusCode::SEE_OTHER, "{from}");
        let to = saved.headers()["location"].to_str().unwrap();
        assert!(to.starts_with("/p/default/map?done="), "{from}: {to}");
    }
    for (old, new) in [
        ("/p/default/features?v=1", "/p/default/map?v=1"),
        ("/p/default/features?done=1", "/p/default/map?done=1"),
    ] {
        let r = get(&h, old, Some(&owner), false).await;
        assert!(r.status().is_redirection(), "{old}");
        assert_eq!(r.headers()["location"], new, "{old}");
        let page = body_text(get(&h, new, Some(&owner), false).await).await;
        assert!(page.contains("<h1>Feature map</h1>"), "{new}: {page}");
        assert!(page.contains("action=\"/p/default/map\""), "{new}: {page}");
    }
    // The feature with that key, not the map.
    let r = get(&h, "/p/default/features/map", Some(&owner), false).await;
    assert_eq!(r.status(), StatusCode::OK);
    let page = body_text(r).await;
    assert!(page.contains("City map"), "{page}");
    assert!(!page.contains("<h1>Feature map</h1>"), "{page}");
}
