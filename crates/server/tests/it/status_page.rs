//! The public status page (#561): off is a 404 with no body, on it shows
//! incidents and 90 bars without anything from inside the project, the
//! badge and the JSON agree with the page, and a flood from one address
//! is limited without touching ingestion.

use super::*;

async fn put(h: &Harness, body: serde_json::Value) -> (StatusCode, serde_json::Value) {
    let r = router(h.state.clone())
        .oneshot(
            Request::put("/api/projects/default/status-page")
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

/// The default project, renamed, with an address, a health path, failed
/// checks with error texts and a closed incident with its cause.
fn seed(h: &Harness) {
    let m = &h.state.meta;
    m.rename_project("default", "Acme Shop").unwrap();
    m.set_project_setting("default", "app_url", "https://app.internal.example")
        .unwrap();
    m.set_project_setting("default", "alerts", r#"{"health_path":"/secret-health"}"#)
        .unwrap();
    let now = chrono::Utc::now().timestamp();
    // A day of checks: enough for the 24-hour figure (D-145).
    for k in 0..1440 {
        let ok = k % 7 != 2;
        let err = (!ok).then_some("connect to 10.1.2.3:8080 refused");
        m.record_check(
            "default",
            now - 60 * k,
            ok,
            ok.then_some(200),
            Some(90 + k),
            err,
        )
        .unwrap();
    }
    let inc = m
        .start_incident(
            "default",
            "down",
            now - 5400,
            "HTTP 502 from https://app.internal.example/secret-health",
        )
        .unwrap();
    m.end_incident(inc, now - 4300).unwrap();
}

fn turn_on() -> serde_json::Value {
    serde_json::json!({
        "slug": "acme",
        "enabled": true,
        "components": [{"environment": "production", "name": "Web app", "response_time": true}]
    })
}

#[tokio::test]
async fn a_page_that_is_off_or_unknown_is_a_404_with_no_body() {
    let h = harness();
    let r = anonymous(&h, "/status/acme", None).await;
    assert_eq!(r.status(), StatusCode::NOT_FOUND);
    assert!(body_text(r).await.is_empty());
    let (s, _) = put(&h, serde_json::json!({"slug": "acme", "enabled": false})).await;
    assert_eq!(s, StatusCode::OK);
    for uri in [
        "/status/acme",
        "/status/acme.json",
        "/status/acme/badge.svg",
        "/status/acme/feed.atom",
        "/status/acme/icon",
    ] {
        let r = anonymous(&h, uri, None).await;
        assert_eq!(r.status(), StatusCode::NOT_FOUND, "{uri}");
        assert!(body_text(r).await.is_empty(), "{uri}");
    }
    for slug in openlens_testkit::hostile_slugs()
        .into_iter()
        .filter(|s| !s.is_empty())
    {
        let r = anonymous(&h, &format!("/status/{}", url_encode(&slug)), None).await;
        assert_eq!(r.status(), StatusCode::NOT_FOUND, "{slug:?}");
        assert!(body_text(r).await.is_empty(), "{slug:?}");
    }
    // Saving a hostile slug is refused, never stored.
    let (s, _) = put(&h, serde_json::json!({"slug": "../admin", "enabled": true})).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn the_page_shows_the_incident_and_the_bars_and_nothing_from_inside() {
    let h = harness();
    seed(&h);
    let (s, a) = call_api(
        &h,
        "/api/projects/default/announcements",
        serde_json::json!({"title": "Slower exports", "level": "degraded",
            "body": "<script>alert(1)</script> we are on it"}),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{a}");
    let (s, v) = put(&h, turn_on()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["path"], "/status/acme");

    let r = anonymous(&h, "/status/acme", None).await;
    assert_eq!(r.status(), StatusCode::OK);
    assert!(r.headers().get("set-cookie").is_none(), "no cookie");
    let html = body_text(r).await;
    assert!(html.contains("Acme Shop") && html.contains("Web app"));
    assert!(html.contains("http-equiv=\"refresh\""));
    assert_eq!(html.matches("class=\"uptime-day ").count(), 90);
    // An up day keeps its green here: the grey one is Uptime's (#1373).
    assert!(!html.contains("calm"));
    assert!(html.contains("Detected incidents"), "the seeded incident");
    // The last 24 hours, in slots, with their outage in words (#1153).
    assert!(html.contains("Last 24 hours") && html.contains("class=\"slot down\""));
    assert!(html.contains("Down 19 min between"), "{html}");
    assert!(html.contains("Last 12 months"), "the calendar (#1155)");
    assert!(!html.contains(" style="), "no inline style");
    assert!(html.contains("Slower exports"));
    assert!(!html.contains("<script"), "no script, posted or ours");
    assert!(!html.contains("/p/"), "no link into the dashboard");

    let r = anonymous(&h, "/status/acme.json", None).await;
    assert_eq!(r.status(), StatusCode::OK);
    let json = body_text(r).await;
    for page in [&html, &json] {
        for inside in [
            "internal.example",
            "secret-health",
            "10.1.2.3",
            "refused",
            "HTTP 502",
        ] {
            assert!(!page.contains(inside), "{inside:?} leaked");
        }
    }
    assert!(!json.contains("default"), "the project id leaked: {json}");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();

    // The badge and the JSON agree with the page.
    let a = v["components"][0]["availability"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["window"] == "24h")
        .and_then(|f| f["availability"].as_f64())
        .unwrap();
    // Each of the four figures is the JSON's (#1157).
    for (window, words) in [
        ("24h", "24 hours"),
        ("7d", "7 days"),
        ("30d", "30 days"),
        ("90d", "90 days"),
    ] {
        let figures = v["components"][0]["availability"].as_array().unwrap();
        let f = figures.iter().find(|f| f["window"] == window).unwrap();
        let shown = f["availability"]
            .as_f64()
            .map_or_else(|| "—".to_owned(), |a| format!("{:.2}%", a * 100.0));
        let row = format!("<dt>{words}</dt><dd>{shown}</dd>");
        assert!(html.contains(&row), "{row}: {html}");
    }
    assert!(html.contains("min down</li>"), "the day in words: {html}");
    assert!(html.contains("Last checked "), "{html}");
    let shown = format!("{:.2}%", a * 100.0);
    assert!(html.contains(&shown), "{shown} on the page");
    let r = anonymous(&h, "/status/acme/badge.svg?window=24h", None).await;
    assert_eq!(r.status(), StatusCode::OK);
    let badge = body_text(r).await;
    assert!(badge.contains(&shown));
    // A number wears the colour of no state.
    for state in ["#2b7a3d", "#9a6700", "#1d64b0", "#b3263e"] {
        assert!(!badge.contains(state), "{badge}");
    }
    let r = anonymous(&h, "/status/acme/badge.svg", None).await;
    assert!(body_text(r).await.contains(v["state"].as_str().unwrap()));
    let r = anonymous(&h, "/status/acme/badge.svg?window=1y", None).await;
    assert_eq!(r.status(), StatusCode::BAD_REQUEST);

    let r = anonymous(&h, "/status/acme/feed.atom", None).await;
    assert_eq!(r.status(), StatusCode::OK);
    let feed = body_text(r).await;
    assert!(feed.contains("Slower exports"));
    assert!(feed.contains("&lt;script&gt;") && !feed.contains("<script"));

    // Turned off, it is gone at once (the cache is cleared).
    put(&h, serde_json::json!({"enabled": false})).await;
    let r = anonymous(&h, "/status/acme", None).await;
    assert_eq!(r.status(), StatusCode::NOT_FOUND);
}

/// #1157: a component without a recent check says so, and the state is a
/// dot with its word.
#[tokio::test]
async fn a_component_without_a_recent_check_says_so() {
    let h = harness();
    let m = h.state.meta.clone();
    put(&h, turn_on()).await;
    let html = body_text(anonymous(&h, "/status/acme", None).await).await;
    assert!(html.contains("No recent check."), "{html}");
    let old = chrono::Utc::now().timestamp() - 7200;
    m.record_check("default", old, true, Some(200), Some(80), None)
        .unwrap();
    // Saving clears the cached page.
    put(&h, turn_on()).await;
    let html = body_text(anonymous(&h, "/status/acme", None).await).await;
    assert!(html.contains("No recent check: the last one was"), "{html}");
    assert!(!html.contains("Last checked"), "{html}");
    let mark = "<span class=\"status-state unknown\"><span class=\"state-dot\"";
    assert!(html.contains(mark), "{html}");
}

/// #1157: maintenance and an incident never share a colour.
#[tokio::test]
async fn the_badge_of_maintenance_has_its_own_colour() {
    let h = harness();
    let m = h.state.meta.clone();
    let now = chrono::Utc::now().timestamp();
    m.record_check("default", now, true, Some(200), Some(80), None)
        .unwrap();
    let mut colours = std::collections::BTreeSet::new();
    let fill = async |state: &str| {
        put(&h, turn_on()).await;
        let svg = body_text(anonymous(&h, "/status/acme/badge.svg", None).await).await;
        assert!(svg.contains(&format!("status: {state}")), "{svg}");
        svg.split("fill=\"")
            .nth(2)
            .map(|s| s[..7].to_owned())
            .unwrap()
    };
    colours.insert(fill("operational").await);
    m.start_incident("default", "failing", now - 60, "x")
        .unwrap();
    colours.insert(fill("degraded").await);
    m.start_incident("default", "down", now - 60, "x").unwrap();
    colours.insert(fill("down").await);
    m.add_maintenance(
        "default",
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
    colours.insert(fill("maintenance").await);
    assert_eq!(colours.len(), 4, "{colours:?}");
}

/// #1154: the response time chart shows only when the admin chose it, its
/// periods are plain links, and an unknown period is the default.
#[tokio::test]
async fn the_response_time_chart_needs_the_admins_choice_and_takes_a_period() {
    let h = harness();
    seed(&h);
    put(&h, turn_on()).await;
    let page = async |query: &str| {
        body_text(anonymous(&h, &format!("/status/acme{query}"), None).await).await
    };
    let current = |html: &str| {
        html.split("aria-current=\"page\">")
            .nth(1)
            .and_then(|rest| rest.split('<').next())
            .unwrap_or_default()
            .to_owned()
    };
    let html = page("").await;
    assert!(html.contains("Measured from the OpenLens server"), "{html}");
    let first = current(&html);
    let week = page("?range=7d").await;
    assert_ne!(current(&week), first);
    assert!(week.contains("href=\"/status/acme?range=30d\""), "{week}");
    for odd in [
        "?range=1y",
        "?range=%3Cscript%3E",
        "?range=7d&range=",
        "?range",
    ] {
        let html = page(odd).await;
        assert_eq!(current(&html), first, "{odd}");
        assert!(!html.contains("<script"), "{odd}");
    }
    let hide = serde_json::json!({"components":
        [{"environment": "production", "name": "Web app", "response_time": false}]});
    put(&h, hide).await;
    assert!(!page("").await.contains("Response time"));
    let json = page(".json").await;
    assert!(!json.contains("response_times"), "{json}");
    assert!(!json.contains("p50_ms"), "{json}");
}

/// #1152, D-197: off, neither the page nor its JSON holds the address; on,
/// one link holds the icon and the name, at once, and the change is
/// audited.
#[tokio::test]
async fn the_icon_and_the_name_open_the_app_only_when_chosen() {
    let h = harness();
    let m = h.state.meta.clone();
    m.set_project_setting("default", "app_url", "https://shop.example.com/login")
        .unwrap();
    put(&h, turn_on()).await;
    for uri in ["/status/acme", "/status/acme.json"] {
        let page = body_text(anonymous(&h, uri, None).await).await;
        assert!(!page.contains("shop.example.com"), "{uri}: {page}");
    }
    let (s, v) = put(&h, serde_json::json!({"link": true})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["link"], true);
    let html = body_text(anonymous(&h, "/status/acme", None).await).await;
    let link = html
        .split("href=\"https://shop.example.com\"")
        .nth(1)
        .and_then(|rest| rest.split("</a>").next())
        .unwrap_or_default();
    assert!(
        link.contains("/status/acme/icon")
            && link.contains(&m.project("default").unwrap().unwrap().name),
        "the icon and the name in one link: {html}"
    );
    let json = body_text(anonymous(&h, "/status/acme.json", None).await).await;
    assert!(json.contains("https://shop.example.com"), "{json}");
    let log = m.audit_log(5).unwrap();
    assert!(
        log.iter()
            .any(|e| e.3 == "status_page.set" && e.4.contains("linked to the app")),
        "{log:?}"
    );
    // No address: no link, and the settings say so.
    m.set_project_setting("default", "app_url", "").unwrap();
    put(&h, serde_json::json!({"enabled": true})).await;
    let html = body_text(anonymous(&h, "/status/acme", None).await).await;
    assert!(!html.contains("<a class=\"status-app\""), "{html}");
    let admin = login_cookie(&h).await;
    let settings =
        body_text(get(&h, "/p/default/settings/sharing", Some(&admin), false).await).await;
    assert!(settings.contains("no link shows"), "{settings}");
    assert!(settings.contains("/p/default/settings#project"));
}

/// Missing traffic says nothing about the app (#1151, D-196): the page, its
/// JSON, its badge and the project's status all say the app works, even
/// with an incident of the former traffic alert still open.
#[tokio::test]
async fn an_open_traffic_incident_does_not_take_the_app_down() {
    let h = harness();
    let m = h.state.meta.clone();
    let now = chrono::Utc::now().timestamp();
    for k in 0..10 {
        m.record_check("default", now - 60 * k, true, Some(200), Some(80), None)
            .unwrap();
    }
    m.start_incident("default", "traffic", now - 7200, "no event for 60 min")
        .unwrap();
    let (s, _) = put(&h, turn_on()).await;
    assert_eq!(s, StatusCode::OK);
    let json = body_text(anonymous(&h, "/status/acme.json", None).await).await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["state"], "operational", "{json}");
    assert_eq!(v["incidents"].as_array().map(Vec::len), Some(0), "{json}");
    let html = body_text(anonymous(&h, "/status/acme", None).await).await;
    assert!(html.contains("Everything is working"), "{html}");
    let badge = body_text(anonymous(&h, "/status/acme/badge.svg", None).await).await;
    assert!(badge.contains("operational"), "{badge}");
    let inside = body_text(get(&h, "/api/projects/default/status", None, true).await).await;
    assert!(inside.contains(r#""state":"up""#), "{inside}");
    // The upgrade that stopped this alert closes what it left open (#1143).
    let done = openlens_meta::alert_rules::JUDGED_STOPPED;
    m.set_setting(done, "").unwrap();
    assert!(openlens_server::stop_judged_alerts(&h.state).await);
    assert!(m.open_incident("default", "traffic").unwrap().is_none());
}

async fn call_api(
    h: &Harness,
    uri: &str,
    body: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let r = router(h.state.clone())
        .oneshot(
            Request::post(uri)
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

#[tokio::test]
async fn a_flood_from_one_address_is_limited_and_ingestion_still_answers() {
    let h = harness();
    seed(&h);
    put(&h, turn_on()).await;
    let app = router(h.state.clone());
    let (mut ok, mut limited) = (0u32, 0u32);
    for _ in 0..1_000 {
        let r = app
            .clone()
            .oneshot(
                Request::get("/status/acme")
                    .header("x-forwarded-for", "203.0.113.7")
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
    // Another address still gets the page.
    let r = anonymous(&h, "/status/acme", Some("198.51.100.4")).await;
    assert_eq!(r.status(), StatusCode::OK);
    // The same address still sends events: the buckets are apart.
    let r = router(h.state.clone())
        .oneshot(
            Request::post("/capture")
                .header("content-type", "application/json")
                .header("x-forwarded-for", "203.0.113.7")
                .body(Body::from(batch(&h.key)))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
}
