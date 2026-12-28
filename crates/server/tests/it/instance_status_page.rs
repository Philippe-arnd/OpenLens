//! The instance status page (#803): off is a 404 with no body; on, it
//! shows the selected projects as sections, how many are down and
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
async fn two_selected_projects_are_sections_merged_and_labelled() {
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
    assert_eq!(sections[1]["state"], "down");
    assert_eq!(v["state"], "degraded", "one app down of two (#1160)");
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

/// #1160, D-198: the page, its JSON and its badge say the same thing in
/// each case, and the banner names the apps concerned.
#[tokio::test]
async fn the_page_the_json_and_the_badge_agree_on_how_many_apps_are_down() {
    let h = harness();
    let m = h.state.meta.clone();
    let billing = m.create_project("zq billing 4471", None).unwrap().id;
    own_page(&h, "default", "acme", "App").await;
    own_page(&h, &billing, "billing", "App").await;
    let now = chrono::Utc::now().timestamp();
    let agree = async |state: &str, text: &str| {
        // Saving clears the cached page.
        let (s, v) = send(
            &h,
            "PUT",
            "/api/status-page",
            serde_json::json!({"enabled": true, "projects": [
                {"project": "default", "name": "Shop"},
                {"project": billing, "name": "Billing"}
            ]}),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let html = body_text(anonymous(&h, "/status", None).await).await;
        assert!(html.contains(text), "{text}: {html}");
        let json = body_text(anonymous(&h, "/status.json", None).await).await;
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["state"], state, "{v}");
        assert_eq!(v["summary"]["text"], text, "{v}");
        let badge = body_text(anonymous(&h, "/status/badge.svg", None).await).await;
        assert!(badge.contains(&format!("status: {state}")), "{badge}");
        assert!(!html.contains(&billing) && !json.contains(&billing));
        html
    };
    agree("unknown", "Not checked yet").await;
    for p in ["default", billing.as_str()] {
        m.record_check(p, now, true, Some(200), Some(80), None)
            .unwrap();
    }
    let html = agree("operational", "All apps are working").await;
    assert!(!html.contains("Since "), "{html}");
    m.start_incident(&billing, "failing", now - 60, "x")
        .unwrap();
    agree("degraded", "1 of 2 apps is degraded: Billing").await;
    m.start_incident(&billing, "down", now - 60, "x").unwrap();
    let html = agree("degraded", "1 of 2 apps is down: Billing").await;
    assert_eq!(
        html.matches("Since ").count(),
        1,
        "on Billing's own section: {html}"
    );
    m.start_incident("default", "down", now - 60, "x").unwrap();
    agree("down", "All apps are down").await;
    for p in ["default", billing.as_str()] {
        m.add_maintenance(
            p,
            &openlens_meta::maintenance::NewWindow {
                starts_at: now - 120,
                ends_at: now + 3600,
                components: &["production".to_owned()],
                text: "Upgrade",
                created_by: "test",
                now,
            },
        )
        .unwrap();
    }
    agree("maintenance", "Planned maintenance on 2 apps").await;
}

/// #1156: from five apps, one row each, open for an app that has a
/// problem or that the address names; four keep the full layout.
#[tokio::test]
async fn five_apps_are_rows_and_only_those_with_a_problem_or_asked_for_are_open() {
    let h = harness();
    let m = h.state.meta.clone();
    let now = chrono::Utc::now().timestamp();
    let mut ids = Vec::new();
    for k in 1..=5 {
        let id = m.create_project(&format!("zq inner {k}"), None).unwrap().id;
        own_page(&h, &id, &format!("own-slug-{k}"), &format!("Part {k}")).await;
        m.record_check(&id, now, true, Some(200), Some(80), None)
            .unwrap();
        ids.push(id);
    }
    m.start_incident(&ids[1], "down", now - 60, "x").unwrap();
    let show = async |n: usize| {
        let projects: Vec<_> = ids[..n]
            .iter()
            .enumerate()
            .map(|(k, id)| serde_json::json!({"project": id, "name": format!("App {}", k + 1)}))
            .collect();
        let body = serde_json::json!({"enabled": true, "projects": projects});
        let (s, v) = send(&h, "PUT", "/api/status-page", body).await;
        assert_eq!(s, StatusCode::OK, "{v}");
    };
    let page = async |query: &str| {
        let r = anonymous(&h, &format!("/status{query}"), None).await;
        assert_eq!(r.status(), StatusCode::OK, "{query}");
        body_text(r).await
    };
    let rows = |html: &str| html.matches("status-row").count();
    // The parts shown are the open apps'.
    let open = |html: &str| -> Vec<usize> {
        (1..=5)
            .filter(|k| html.contains(&format!("<h2>Part {k}</h2>")))
            .collect()
    };

    show(5).await;
    let html = page("").await;
    assert_eq!(rows(&html), 5);
    assert_eq!(open(&html), [2], "the app that is down");
    let html = page("?app=4").await;
    assert_eq!(open(&html), [2, 4]);
    assert!(
        html.contains("http-equiv=\"refresh\" content=\"60\""),
        "the refresh keeps the address, so the row: {html}"
    );
    assert!(html.contains("href=\"/status?app=3#app-3\""), "{html}");
    let hostile = format!("?app={}", ids[2]);
    for odd in [
        "?app=0",
        "?app=6",
        "?app=-1",
        "?app=",
        "?app=99999999999999999999999",
        "?app=%3Cscript%3E",
        hostile.as_str(),
    ] {
        let html = page(odd).await;
        assert_eq!((rows(&html), open(&html)), (5, vec![2]), "{odd}");
        assert!(!html.contains("<script"), "{odd}");
        for (k, id) in ids.iter().enumerate() {
            assert!(!html.contains(id.as_str()), "{odd}: a project id");
            assert!(!html.contains(&format!("own-slug-{}", k + 1)), "{odd}");
        }
    }
    show(4).await;
    let html = page("?app=1").await;
    assert_eq!(rows(&html), 0, "four apps keep the full layout");
    assert_eq!(open(&html), [1, 2, 3, 4]);
}

/// D-147: each section's icon is served by its place on the page, never
/// for a project that is not shown; a section name links to the app only
/// when "Link to the app" is on and the project has an app address.
#[tokio::test]
async fn icons_only_for_shown_sections_and_links_only_when_chosen() {
    let h = harness();
    let (billing, hidden) = three(&h).await;
    let m = &h.state.meta;
    m.set_project_setting("default", "app_url", "https://shop.example.com")
        .unwrap();
    m.set_project_setting(&hidden, "app_url", "https://secret.example.com")
        .unwrap();
    let (s, v) = send(
        &h,
        "PUT",
        "/api/status-page",
        serde_json::json!({"enabled": true, "projects": [
            {"project": "default", "name": "Shop"},
            {"project": billing, "name": "Billing", "link": true}
        ]}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");

    // Off by default; billing asks for a link but has no address.
    let html = body_text(anonymous(&h, "/status", None).await).await;
    assert!(html.contains("/status/app.icon?n=1") && html.contains("/status/app.icon?n=2"));
    assert!(html.contains("/assets/favicon.svg"), "the page's own icon");
    assert!(!html.contains("shop.example.com"), "not linked: {html}");
    let json = body_text(anonymous(&h, "/status.json", None).await).await;
    assert!(!json.contains("\"url\""), "{json}");

    for ok in ["/status/app.icon?n=1", "/status/app.icon?n=2"] {
        let r = anonymous(&h, ok, None).await;
        assert_eq!(r.status(), StatusCode::OK, "{ok}");
        assert!(r.headers().get("content-type").is_some(), "{ok}");
    }
    let by_hidden = format!("/status/app.icon?n={hidden}");
    let by_billing = format!("/status/app.icon?n={billing}");
    for refused in [
        "/status/app.icon?n=3",
        "/status/app.icon?n=0",
        "/status/app.icon?n=-1",
        "/status/app.icon",
        by_hidden.as_str(),
        by_billing.as_str(),
    ] {
        let r = anonymous(&h, refused, None).await;
        assert_eq!(r.status(), StatusCode::NOT_FOUND, "{refused}");
        assert!(body_text(r).await.is_empty(), "{refused}: no body");
    }
    // A project's own page and icon are untouched by the fixed path.
    let r = anonymous(&h, "/status/acme/icon", None).await;
    assert_eq!(r.status(), StatusCode::OK);

    // Linked with an address: the page and the JSON carry it, at once.
    send(
        &h,
        "PUT",
        "/api/status-page",
        serde_json::json!({"projects": [
            {"project": "default", "name": "Shop", "link": true},
            {"project": billing, "name": "Billing", "link": true}
        ]}),
    )
    .await;
    let html = body_text(anonymous(&h, "/status", None).await).await;
    let link = html
        .split("href=\"https://shop.example.com\"")
        .nth(1)
        .and_then(|rest| rest.split("</a>").next())
        .unwrap_or_default();
    assert!(
        link.contains("/status/app.icon?n=1") && link.contains("Shop"),
        "the icon and the name in one link: {html}"
    );
    assert!(!html.contains("secret.example.com"));
    let json = body_text(anonymous(&h, "/status.json", None).await).await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["sections"][0]["url"], "https://shop.example.com");
    assert!(v["sections"][1].get("url").is_none(), "no address: {json}");

    // The instance page off: its icons go too.
    send(
        &h,
        "PUT",
        "/api/status-page",
        serde_json::json!({"enabled": false}),
    )
    .await;
    let r = anonymous(&h, "/status/app.icon?n=1", None).await;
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
