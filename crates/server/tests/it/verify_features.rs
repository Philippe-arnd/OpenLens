//! `openlens_agentkit::verify_report` against the real engine: the events
//! it counts per feature are those the board counts, and it knows an app
//! that measures people anonymously (#1236).

use super::*;

use openlens_agentkit::{Api, Body as Sent};

/// The router, called from a blocking thread as `/mcp` does. It takes no
/// test events: the check that sends them would wait for their link.
struct InProcess {
    rt: tokio::runtime::Handle,
    app: axum::Router,
}

impl Api for InProcess {
    fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<Sent>,
    ) -> Result<(u16, serde_json::Value), String> {
        if path == "/capture" {
            return Ok((503, serde_json::Value::Null));
        }
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", "Bearer adm_test");
        let body = match body {
            Some(Sent::Json(v)) => {
                req = req.header("content-type", "application/json");
                Body::from(v.to_string())
            }
            Some(Sent::Text(t) | Sent::Raw(t)) => Body::from(t),
            None => Body::empty(),
        };
        let req = req.body(body).unwrap();
        self.rt.block_on(async {
            let resp = self.app.clone().oneshot(req).await.unwrap();
            let status = resp.status().as_u16();
            let text = body_text(resp).await;
            Ok((status, serde_json::from_str(&text).unwrap_or_default()))
        })
    }
}

async fn push_map(h: &Harness, map: &'static str) {
    let put = router(h.state.clone())
        .oneshot(
            Request::put("/api/projects/default/feature-map")
                .header("authorization", "Bearer adm_test")
                .body(Body::from(map))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(put.status(), StatusCode::OK);
}

async fn capture(h: &Harness, events: serde_json::Value) {
    let batch = serde_json::json!({ "key": h.key, "batch": events });
    let (status, _) = post(h, "/capture", batch.to_string().into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
}

async fn verify(h: &Harness) -> serde_json::Value {
    let api = InProcess {
        rt: tokio::runtime::Handle::current(),
        app: router(h.state.clone()),
    };
    tokio::task::spawn_blocking(move || openlens_agentkit::verify_report(&api, "default"))
        .await
        .unwrap()
        .unwrap()
}

#[tokio::test]
async fn verify_counts_former_keys_success_events_and_routes() {
    let h = harness();
    let map = "features:\n  - key: share\n    name: Share\n    renamed_from: [export]\n    success: link_copied\n    entry: { routes: ['/share/:id'] }\n  - key: reports\n    name: Reports\n    entry: { routes: ['/reports'] }\n";
    push_map(&h, map).await;
    let events = serde_json::json!([
        {"event": "opened", "distinct_id": "u1", "properties": {"$feature": "share"}},
        {"event": "opened", "distinct_id": "u1", "properties": {"$feature": "export"}},
        {"event": "link_copied", "distinct_id": "u1", "properties": {}},
        {"event": "$pageview", "distinct_id": "u1", "properties": {"$pathname": "/share/42"}},
        {"event": "$pageview", "distinct_id": "u1", "properties": {"$pathname": "/elsewhere"}},
    ]);
    capture(&h, events).await;
    let report = verify(&h).await;
    assert_eq!(
        report["features"],
        serde_json::json!([
            { "key": "share", "events_last_day": 4 },
            { "key": "reports", "events_last_day": 0 },
        ]),
        "{report}"
    );
    assert_eq!(report["features_partial"], false);
}

/// #1236, D-332: wired by the guide in the anonymous mode, an app is ready
/// with nobody identified, on every list of its setup. A visitor alone, or
/// what an earlier `verify` sent, says nothing of who signs in.
#[tokio::test]
async fn an_app_that_measures_people_anonymously_is_wired_with_nobody_identified() {
    let h = harness();
    push_map(
        &h,
        "features:\n  - key: home\n    name: Home\n    entry: { routes: ['/'] }\n",
    )
    .await;
    let view = |who: &str| serde_json::json!({"event": "$pageview", "distinct_id": who, "session_id": "$cookieless", "properties": {"$pathname": "/", "$release": "v1"}});
    let earlier = serde_json::json!({"event": "$identify", "distinct_id": "verify-person-1", "properties": {"$verify": true, "$internal": true, "$environment": "development"}});
    capture(&h, serde_json::json!([view("$cookieless"), earlier])).await;
    let before = verify(&h).await;
    assert_eq!(before["ok"], false, "{before}");
    assert_eq!(before["checks"][1]["ok"], false, "{before}");
    assert!(before["checks"].to_string().contains("openlens.identify("));
    let step = |report: &serde_json::Value| {
        let steps = report["setup"]["steps"].as_array().cloned().unwrap();
        steps.into_iter().find(|s| s["key"] == "roles").unwrap()
    };
    assert_eq!(step(&before)["done"], false, "{before}");
    let cookie = login_cookie(&h).await;
    let seen = "Events of people signed in, measured anonymously";
    let page = get(&h, "/p/default/settings/install", Some(&cookie), false).await;
    let page = body_text(page).await;
    assert!(
        page.contains("Logins (identify)") && !page.contains(seen),
        "{page}"
    );

    capture(&h, serde_json::json!([view("$cookieless_user")])).await;
    let report = verify(&h).await;
    assert_eq!(report["ok"], true, "{report}");
    assert!(!report["checks"].to_string().contains("identify("));
    let step = step(&report);
    assert_eq!(step["done"], true, "{step}");
    assert!(step["detail"].as_str().unwrap().contains("anonymously"));
    let page = get(&h, "/p/default/setup", Some(&cookie), false).await;
    let page = body_text(page).await;
    assert!(!page.contains("identify("), "{page}");
    let page = get(&h, "/p/default/settings/install", Some(&cookie), false).await;
    let page = body_text(page).await;
    assert!(page.contains(seen), "{page}");
}
