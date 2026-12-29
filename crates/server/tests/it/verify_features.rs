//! `openlens_agentkit::verify_report` against the real engine: the events
//! it counts per feature are those the board counts.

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

#[tokio::test]
async fn verify_counts_former_keys_success_events_and_routes() {
    let h = harness();
    let map = "features:\n  - key: share\n    name: Share\n    renamed_from: [export]\n    success: link_copied\n    entry: { routes: ['/share/:id'] }\n  - key: reports\n    name: Reports\n    entry: { routes: ['/reports'] }\n";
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
    let batch = serde_json::json!({ "key": h.key, "batch": [
        {"event": "opened", "distinct_id": "u1", "properties": {"$feature": "share"}},
        {"event": "opened", "distinct_id": "u1", "properties": {"$feature": "export"}},
        {"event": "link_copied", "distinct_id": "u1", "properties": {}},
        {"event": "$pageview", "distinct_id": "u1", "properties": {"$pathname": "/share/42"}},
        {"event": "$pageview", "distinct_id": "u1", "properties": {"$pathname": "/elsewhere"}},
    ]});
    let (status, _) = post(&h, "/capture", batch.to_string().into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();

    let api = InProcess {
        rt: tokio::runtime::Handle::current(),
        app: router(h.state.clone()),
    };
    let report =
        tokio::task::spawn_blocking(move || openlens_agentkit::verify_report(&api, "default"))
            .await
            .unwrap()
            .unwrap();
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
