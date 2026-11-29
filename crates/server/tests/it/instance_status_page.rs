//! The instance status page (#803): off is a 404 with no body; on, it
//! shows the selected projects as sections, the worst state overall and
//! their announcements labelled; a project that is not selected, or whose
//! own page is off, never appears; and one address is limited.

use super::*;

async fn send(
    h: &Harness,
    method: &str,
    uri: &str,
    body: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let r = router(h.state.clone())
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header("authorization", "Bearer adm_test")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let s = r.status();
    let b = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
    (s, serde_json::from_slice(&b).unwrap_or_default())
}

async fn anonymous(h: &Harness, uri: &str, from: Option<&str>) -> axum::response::Response {
    let mut req = Request::get(uri);
    if let Some(ip) = from {
        req = req.header("x-forwarded-for", ip);
    }
    router(h.state.clone())
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

/// A project's own page, on, with production under `name`.
async fn own_page(h: &Harness, project: &str, slug: &str, name: &str) {
    let (s, v) = send(
        h,
        "PUT",
        &format!("/api/projects/{project}/status-page"),
        serde_json::json!({"slug": slug, "enabled": true,
            "components": [{"environment": "production", "name": name}]}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

async fn announce(h: &Harness, project: &str, title: &str, level: &str) {
    let (s, v) = send(
        h,
        "POST",
        &format!("/api/projects/{project}/announcements"),
        serde_json::json!({"title": title, "level": level}),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
}

/// Three projects with their own page on: the default one working,
/// "billing" down (an open incident), and "hidden" that is never
/// selected. Returns the ids of billing and hidden.
async fn three(h: &Harness) -> (String, String) {
    let m = &h.state.meta;
    let now = chrono::Utc::now().timestamp();
    m.rename_project("default", "Acme Shop").unwrap();
    for k in 0..10 {
        m.record_check("default", now - 60 * k, true, Some(200), Some(80), None)
            .unwrap();
    }
    let billing = m.create_project("zq billing 4471", None).unwrap();
    m.record_check(&billing.id, now - 30, false, None, None, Some("refused"))
        .unwrap();
    m.start_incident(&billing.id, "down", now - 600, "HTTP 502 from 10.1.2.3")
        .unwrap();
    let hidden = m.create_project("zq hidden 9902", None).unwrap();
    own_page(h, "default", "acme", "Shop").await;
    own_page(h, &billing.id, "billing", "Payments").await;
    own_page(h, &hidden.id, "hidden-one", "Secret").await;
    announce(h, "default", "Faster search", "information").await;
    announce(h, &billing.id, "Card payments fail", "outage").await;
    announce(h, &hidden.id, "Never on the instance page", "degraded").await;
    (billing.id, hidden.id)
}

#[tokio::test]
async fn the_page_is_off_by_default_and_a_404_with_no_body() {
    let h = harness();
    three(&h).await;
    for uri in [
        "/status",
        "/status.json",
        "/status/badge.svg",
        "/status/feed.atom",
    ] {
        let r = anonymous(&h, uri, None).await;
        assert_eq!(r.status(), StatusCode::NOT_FOUND, "{uri}");
        assert!(body_text(r).await.is_empty(), "{uri}: no body");
    }
    // A project's own page is untouched by the fixed paths around it.
    let r = anonymous(&h, "/status/acme", None).await;
    assert_eq!(r.status(), StatusCode::OK);
}

#[tokio::test]
async fn two_selected_projects_are_sections_merged_labelled_and_the_worst_state() {
    let h = harness();
    let (billing, hidden) = three(&h).await;
    // A project whose own page is off cannot be added.
    let off = h.state.meta.create_project("zq off 1", None).unwrap();
    let (s, _) = send(
        &h,
        "PUT",
        "/api/status-page",
        serde_json::json!({"projects": [{"project": off.id}]}),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    let (s, v) = send(
        &h,
        "PUT",
        "/api/status-page",
        serde_json::json!({"enabled": true, "title": "Acme services", "projects": [
            {"project": "default", "name": "Shop"},
            {"project": billing, "name": "Billing"}
        ]}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["path"], "/status");

    let r = anonymous(&h, "/status", None).await;
    assert_eq!(r.status(), StatusCode::OK);
    assert!(r.headers().get("set-cookie").is_none(), "no cookie");
    let html = body_text(r).await;
    assert!(html.contains("Acme services"));
    assert!(html.contains("Shop") && html.contains("Billing"));
    assert!(html.contains("Faster search") && html.contains("Card payments fail"));
    assert!(html.contains("http-equiv=\"refresh\""));
    assert!(!html.contains("<script") && !html.contains("<form"));

    let r = anonymous(&h, "/status.json", None).await;
    assert_eq!(r.status(), StatusCode::OK);
    let json = body_text(r).await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    let sections = v["sections"].as_array().unwrap();
    assert_eq!(sections.len(), 2);
    assert_eq!(sections[0]["name"], "Shop", "the admin's order");
    assert_ne!(sections[0]["state"], sections[1]["state"]);
    assert_eq!(v["state"], sections[1]["state"], "the worst section's");
    let labelled = v["announcements"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["project"] == "Billing" && a["title"] == "Card payments fail");
    assert!(labelled, "{json}");

    // Nothing of the unselected project, nor any id or cause.
    for page in [&html, &json] {
        for inside in [
            "Never on the instance page",
            "Secret",
            hidden.as_str(),
            billing.as_str(),
            "zq ",
            "10.1.2.3",
            "HTTP 502",
            "hidden-one",
        ] {
            assert!(!page.contains(inside), "{inside:?} leaked");
        }
    }

    // The badge and the feed agree with the page.
    let r = anonymous(&h, "/status/badge.svg", None).await;
    assert_eq!(r.status(), StatusCode::OK);
    assert!(body_text(r).await.contains(v["state"].as_str().unwrap()));
    let r = anonymous(&h, "/status/badge.svg?window=24h", None).await;
    assert_eq!(r.status(), StatusCode::BAD_REQUEST);
    let r = anonymous(&h, "/status/feed.atom", None).await;
    assert_eq!(r.status(), StatusCode::OK);
    let feed = body_text(r).await;
    assert!(feed.contains("Billing: Card payments fail"));
    assert!(!feed.contains("Never on the instance page"));

    // Billing's own page off: it leaves the instance page at once.
    let (s, _) = send(
        &h,
        "PUT",
        &format!("/api/projects/{billing}/status-page"),
        serde_json::json!({"enabled": false}),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let r = anonymous(&h, "/status.json", None).await;
    let json = body_text(r).await;
    assert!(!json.contains("Billing") && !json.contains("Card payments fail"));
    let (_, v) = send(&h, "GET", "/api/status-page", serde_json::json!({})).await;
    assert_eq!(v["hidden"][0], billing.as_str(), "kept, not shown: {v}");

    // The instance page off: gone at once.
    send(
        &h,
        "PUT",
        "/api/status-page",
        serde_json::json!({"enabled": false}),
    )
    .await;
    let r = anonymous(&h, "/status", None).await;
    assert_eq!(r.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_flood_from_one_address_is_limited() {
    let h = harness();
    three(&h).await;
    send(
        &h,
        "PUT",
        "/api/status-page",
        serde_json::json!({"enabled": true, "projects": [{"project": "default"}]}),
    )
    .await;
    let app = router(h.state.clone());
    let (mut ok, mut limited) = (0u32, 0u32);
    for _ in 0..1_000 {
        let r = app
            .clone()
            .oneshot(
                Request::get("/status")
                    .header("x-forwarded-for", "203.0.113.9")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        match r.status() {
            StatusCode::OK => ok += 1,
            StatusCode::TOO_MANY_REQUESTS => limited += 1,
            s => panic!("unexpected {s}"),
        }
    }
    assert!(limited > ok, "{ok} served, {limited} limited");
    let r = anonymous(&h, "/status", Some("198.51.100.4")).await;
    assert_eq!(r.status(), StatusCode::OK);
}
