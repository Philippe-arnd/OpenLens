//! Automatic releases from the build fingerprint (#495, D-044): a new
//! fingerprint is named `YYYY-MM-DD.N`, an explicit release wins and becomes
//! the fingerprint's name for later events, past events keep theirs.

use super::*;

fn event(uuid: u32, env: &str, build: &str, release: Option<&str>) -> serde_json::Value {
    let mut props = serde_json::json!({ "$environment": env, "$build": build });
    if let Some(r) = release {
        props["$release"] = r.into();
    }
    serde_json::json!({
        "event": "$pageview",
        "distinct_id": "u1",
        "uuid": format!("0191f0c0-0000-7000-8000-{uuid:012}"),
        "properties": props,
    })
}

pub(super) async fn capture(h: &Harness, events: Vec<serde_json::Value>) {
    let body = serde_json::json!({ "key": h.key, "batch": events }).to_string();
    let (status, v) = post(h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
}

/// The stored release of each event, by the last digits of its uuid.
async fn releases(h: &Harness) -> std::collections::BTreeMap<u32, Option<String>> {
    openlens_server::flush_now(&h.state).unwrap();
    let r = h
        .state
        .query
        .sql("default", "SELECT uuid, release FROM events")
        .await
        .unwrap();
    r.rows
        .iter()
        .map(|row| {
            let uuid = row["uuid"].as_str().unwrap();
            let n = uuid.rsplit('-').next().unwrap().parse().unwrap();
            (
                n,
                row.get("release")
                    .and_then(|v| v.as_str())
                    .map(str::to_owned),
            )
        })
        .collect()
}

/// `(day, N)` of an automatic name.
fn split(name: &str) -> (&str, u32) {
    let (day, n) = name.rsplit_once('.').unwrap();
    assert!(
        chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").is_ok(),
        "{name}"
    );
    (day, n.parse().unwrap())
}

#[tokio::test]
async fn new_fingerprints_get_the_days_next_name_and_keep_it() {
    let h = harness();
    capture(&h, vec![event(1, "production", "aaaa1111", None)]).await;
    capture(
        &h,
        vec![
            event(2, "production", "bbbb2222", None),
            event(3, "production", "aaaa1111", None),
            event(4, "staging", "aaaa1111", None),
            // Not a fingerprint: no release is made up.
            event(5, "production", "../etc", None),
        ],
    )
    .await;
    let r = releases(&h).await;
    let a = r[&1].clone().unwrap();
    let b = r[&2].clone().unwrap();
    assert_eq!(r[&3].as_deref(), Some(a.as_str()), "same build, same name");
    let ((day_a, n_a), (day_b, n_b)) = (split(&a), split(&b));
    assert_eq!(day_a, day_b);
    assert!(n_b > n_a, "{a} then {b}");
    // Each environment counts its own builds.
    assert_eq!(split(r[&4].as_deref().unwrap()).1, n_a);
    assert_eq!(r[&5], None);
}

#[tokio::test]
async fn an_explicit_release_wins_and_names_the_fingerprint_from_then_on() {
    let h = harness();
    capture(&h, vec![event(1, "production", "aaaa1111", None)]).await;
    capture(&h, vec![event(2, "production", "aaaa1111", Some("v1.4.0"))]).await;
    capture(&h, vec![event(3, "production", "aaaa1111", None)]).await;
    // A fingerprint first seen with an explicit release is named by it.
    capture(
        &h,
        vec![
            event(4, "production", "cccc3333", Some("v2.0.0")),
            event(5, "production", "cccc3333", None),
        ],
    )
    .await;
    let r = releases(&h).await;
    let auto = r[&1].clone().unwrap();
    split(&auto);
    assert_eq!(r[&2].as_deref(), Some("v1.4.0"), "explicit wins");
    assert_eq!(
        r[&3].as_deref(),
        Some("v1.4.0"),
        "the alias applies to later events"
    );
    assert_eq!(r[&5].as_deref(), Some("v2.0.0"));
    // Stored events are not rewritten (D-024): the first keeps its name.
    assert_eq!(r[&1].as_deref(), Some(auto.as_str()));
    // The alias is recorded, not only cached.
    assert_eq!(
        h.state
            .meta
            .build_release("default", "production", "aaaa1111")
            .unwrap()
            .as_deref(),
        Some("v1.4.0")
    );
}

/// The Releases page and `GET /api/projects/{id}/releases` (#500, D-049)
/// show each release with its state and a link to the board on it.
#[tokio::test]
async fn the_releases_page_and_api_list_releases_with_their_state() {
    let h = harness();
    capture(
        &h,
        vec![
            event(1, "production", "aaaa1111", Some("v1.0.0")),
            event(2, "staging", "bbbb2222", Some("v1.1.0")),
        ],
    )
    .await;
    openlens_server::flush_now(&h.state).unwrap();
    let r = get(&h, "/api/projects/default/releases", None, true).await;
    assert_eq!(r.status(), StatusCode::OK);
    let v: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    let rows = v["releases"].as_array().unwrap();
    let v1 = rows
        .iter()
        .find(|x| x["release"] == "v1.0.0" && x["environment"] == "production")
        .unwrap();
    assert_eq!(v1["state"], "live", "all of the day's traffic");
    let r = get(&h, "/api/projects/default/releases?env=staging", None, true).await;
    let v: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    let staging = v["releases"].as_array().unwrap();
    assert!(!staging.is_empty());
    assert!(staging.iter().all(|x| x["environment"] == "staging"));
    let missing = get(&h, "/api/projects/nope/releases", None, true).await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    let cookie = login_cookie(&h).await;
    let page = get(&h, "/p/default/releases", Some(&cookie), false).await;
    assert_eq!(page.status(), StatusCode::OK);
    let html = body_text(page).await;
    assert!(html.contains("v1.1.0"), "every environment");
    assert!(html.contains("/p/default?env=production&amp;release=v1.0.0"));
}

/// Record what an agent concludes on `release` over MCP (#1144).
pub(super) async fn conclude(h: &Harness, release: &str, conclusion: &str, reason: &str) {
    let (_, token) = h
        .state
        .meta
        .create_api_token("write", None, "release check", openlens_meta::OWNER)
        .unwrap();
    let f = super::agent_views::over_mcp(
        h,
        &token,
        "record_finding",
        serde_json::json!({"kind": "release", "subject": release,
            "conclusion": conclusion, "reason": reason}),
    )
    .await;
    assert_eq!(f["conclusion"], conclusion, "{f}");
}

/// #1145: a release report gives the numbers at once and no verdict, over
/// the API and MCP alike; once an agent has concluded, the report and the
/// list carry its finding with its author.
#[tokio::test]
async fn a_release_is_numbers_until_a_finding_concludes_on_it() {
    let h = harness();
    let ago = |hours: i64| (chrono::Utc::now() - chrono::Duration::hours(hours)).to_rfc3339();
    let mut events = Vec::new();
    for i in 0..4 {
        let u = format!("u{i}");
        for (rel, at) in [("v1", 72), ("v2", 30)] {
            let s = format!("{rel}-s{i}");
            events.push(serde_json::json!({"event": "$pageview", "distinct_id": u, "session_id": s, "timestamp": ago(at), "properties": {"$pathname": "/", "$release": rel}}));
            events.push(serde_json::json!({"event": "$vital", "distinct_id": u, "session_id": s, "timestamp": ago(at), "properties": {"$name": "LCP", "$value": 1200, "$release": rel}}));
        }
        events.push(serde_json::json!({"event": "$error", "distinct_id": u, "session_id": format!("v2-s{i}"), "timestamp": ago(29), "properties": {"$message": "TypeError: x is undefined", "$release": "v2"}}));
    }
    capture(&h, events).await;
    openlens_server::flush_now(&h.state).unwrap();

    let r = get(&h, "/api/projects/default/releases/v2/report", None, true).await;
    assert_eq!(r.status(), StatusCode::OK);
    let v: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    let against = v["previous_release"].as_str().unwrap_or_default();
    assert!(against.contains("days before"), "{v}");
    assert!(v["finding"].is_null(), "{v}");
    // What 0.19 announced as gone in 0.20 (docs/stability.md).
    for gone in ["verdict", "reasons"] {
        assert!(v.get(gone).is_none(), "{gone}: {v}");
    }
    assert!(!v["current"]["new_errors"].as_array().unwrap().is_empty());
    let errors = v["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["key"] == "error_rate")
        .unwrap();
    assert_eq!(errors["n"], 4, "{errors}");
    assert_eq!(errors["n_previous"], 4, "{errors}");
    assert!(errors["interval"].is_array(), "{errors}");
    assert!(v["baseline"]["sessions"].as_i64().unwrap_or(0) > 0, "{v}");
    let (_, token) = h
        .state
        .meta
        .create_api_token("read", None, "agent", openlens_meta::OWNER)
        .unwrap();
    let mcp = super::agent_views::over_mcp(
        &h,
        &token,
        "release_report",
        serde_json::json!({"release": "v2"}),
    )
    .await;
    assert_eq!(mcp["baseline"], v["baseline"], "{mcp}");
    assert_eq!(mcp["checks"], v["checks"], "{mcp}");
    // Compared with another release, or refused when the ask is not clear.
    let r = get(
        &h,
        "/api/projects/default/releases/v2/report?with=v1",
        None,
        true,
    )
    .await;
    let with: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    assert_eq!(with["baseline"]["release"], "v1", "{with}");
    for q in [
        "before_days=0",
        "before_days=29",
        "before_days=7&with=v1",
        "with=v2",
    ] {
        let path = format!("/api/projects/default/releases/v2/report?{q}");
        let r = get(&h, &path, None, true).await;
        assert_eq!(r.status(), StatusCode::BAD_REQUEST, "{q}");
    }

    conclude(&h, "v2", "regressed", "A new error on every session.").await;

    let r = get(&h, "/api/projects/default/releases", None, true).await;
    let v: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    let rows = v["releases"].as_array().unwrap();
    let row = |name: &str| rows.iter().find(|x| x["release"] == name).unwrap();
    let (v1, v2) = (row("v1"), row("v2"));
    assert_eq!(v2["finding"]["conclusion"], "regressed", "{v2}");
    assert!(v1["finding"].is_null(), "nobody analysed it: {v1}");
    for (gone, x) in [("verdict", v2), ("reasons", v2), ("verdict", &v["latest"])] {
        assert!(x.get(gone).is_none(), "{gone}: {x}");
    }
    let author = v2["finding"]["author"].as_str().unwrap_or_default();
    assert!(author.contains("release check"), "{v2}");

    let none = get(&h, "/api/projects/default/releases/v9/report", None, true).await;
    assert_eq!(none.status(), StatusCode::BAD_REQUEST);
}

/// A release an agent found regressed (#614, #615, #1145): before the
/// finding, Home and Next actions say it is not analysed yet; after it, it
/// leads the findings of Next actions at once, with its measures and where
/// to look.
#[tokio::test]
async fn a_release_found_regressed_leads_the_findings() {
    let h = harness();
    let ago = |hours: i64| (chrono::Utc::now() - chrono::Duration::hours(hours)).to_rfc3339();
    let mut events = Vec::new();
    for i in 0..4 {
        let u = format!("u{i}");
        for (rel, at) in [("v1", 72), ("v2", 30)] {
            let s = format!("{rel}-s{i}");
            events.push(serde_json::json!({"event": "$pageview", "distinct_id": u, "session_id": s, "timestamp": ago(at), "properties": {"$pathname": "/", "$release": rel}}));
        }
        events.push(serde_json::json!({"event": "$error", "distinct_id": u, "session_id": format!("v2-s{i}"), "timestamp": ago(29), "properties": {"$message": "TypeError: x is undefined", "$release": "v2"}}));
    }
    capture(&h, events).await;
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    // Home counts the measures that stand beside the finding.
    let home = body_text(get(&h, "/p/default", Some(&owner), false).await).await;
    assert!(home.contains("Not analysed yet"), "{home}");
    let before = body_text(get(&h, "/p/default/actions", Some(&owner), false).await).await;
    assert!(before.contains("Not analysed yet"), "{before}");
    assert!(!before.contains("Release v2: regressed"), "{before}");
    conclude(&h, "v2", "regressed", "A new error on every session.").await;
    let board = body_text(get(&h, "/p/default/actions", Some(&owner), false).await).await;
    let lead = &board[board.find(r#"class="card lead""#).unwrap()..];
    let lead = &lead[..lead.find("</article>").unwrap()];
    assert!(
        lead.contains("Release v2: regressed") && lead.contains("A new error on every session."),
        "{lead}"
    );
    for action in ["Errors on v2", "Full comparison"] {
        assert!(lead.contains(action), "{action}: {lead}");
    }
    // OpenLens creates no ticket (D-166): the lead offers no button that
    // writes anywhere.
    assert!(!lead.contains("/tickets/new"), "{lead}");
    // No server stats (#594 A, #623): no Backend group, no empty number.
    assert!(!lead.contains("Backend") && !lead.contains("5xx"), "{lead}");
    // The agent reads the ticket drafted from the finding.
    let r = get(
        &h,
        "/api/projects/default/tickets/draft?kind=release&subject=production%3Av2",
        None,
        true,
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);
    assert!(body_text(r).await.contains("Fix the regression of v2"));
}

/// #594's scenario (#623): release v2 breaks the sign-in
/// route, a key action (5xx 0% → 100%), while the browser sees nothing
/// new. Once found regressed, the finding names the route in the Backend
/// group; the Releases page lists it first among the routes.
#[tokio::test]
async fn a_release_that_breaks_a_key_route_names_it_in_its_finding_and_on_the_releases_page() {
    let mut h = harness();
    h.state
        .meta
        .save_feature_map(
            "default",
            "features:\n  - key: sign-in\n    name: Sign-in\n    entry: { routes: ['/login'] }\n    server: ['POST /api/auth/sign-in']\n",
        )
        .unwrap();
    let ago = |hours: i64| (chrono::Utc::now() - chrono::Duration::hours(hours)).to_rfc3339();
    let mut events = Vec::new();
    for i in 0..4 {
        let u = format!("u{i}");
        for (rel, at) in [("v1", 72), ("v2", 30)] {
            let s = format!("{rel}-s{i}");
            events.push(serde_json::json!({"event": "$pageview", "distinct_id": u, "session_id": s, "timestamp": ago(at), "properties": {"$pathname": "/", "$release": rel}}));
        }
    }
    let mut buckets = [0; 15];
    buckets[3] = 200;
    for (n, (rel, at, status)) in [("v1", 71, 200), ("v2", 29, 503)].into_iter().enumerate() {
        events.push(serde_json::json!({
            "event": "$request_stats", "distinct_id": "$server", "timestamp": ago(at),
            "uuid": format!("0191f0c0-0000-7000-8000-{:012}", 900 + n),
            "properties": {
                "$lib": "node", "$environment": "production", "$release": rel,
                "$metric": "http.server.request.duration", "$unit": "s",
                "http.request.method": "POST", "http.route": "/api/auth/sign-in",
                "http.response.status_code": status,
                "count": 200, "sum": 6.0, "min": 0.001, "max": 0.05,
                "bucket_counts": buckets, "$window_s": 600,
            },
        }));
    }
    capture(&h, events).await;
    openlens_server::flush_now(&h.state).unwrap();
    conclude(&h, "v2", "regressed", "Nobody can sign in.").await;
    let owner = login_cookie(&h).await;
    let _ = body_text(get(&h, "/p/default", Some(&owner), false).await).await;
    let board = body_text(get(&h, "/p/default/actions", Some(&owner), false).await).await;
    let lead = &board[board.find(r#"class="card lead""#).unwrap()..];
    let lead = &lead[..lead.find("</article>").unwrap()];
    assert!(lead.contains("Release v2: regressed"), "{lead}");
    let backend = &lead[lead.find("Backend").expect("a Backend group")..];
    assert!(backend.contains("POST /api/auth/sign-in"), "{lead}");
    assert!(backend.contains(">Key<"), "tagged a key action: {lead}");

    let (_, page) = super::releases_page::page(&h, &owner, "").await;
    // Its line of the list, open: what was concluded, then its layers.
    let line = r#"id="release-v2""#;
    let latest = &page[page.find(line).expect("the newest release")..];
    let latest = &latest[..latest.find(r#"id="release-v1""#).expect("the one before")];
    assert!(
        latest.contains("Backend") && latest.contains("Nobody can sign in."),
        "{latest}"
    );
    let routes = &page[page
        .find("Routes of the release")
        .expect("the routes table")..];
    assert!(routes.contains("/api/auth/sign-in"), "{routes}");

    // The errors of its routes are kept with the comparison (D-481): read
    // again, they would fail here.
    let failing = ["concat(m, ' ', r) AS fp"];
    h.state.query = h.state.query.failing_for_tests(&failing);
    let (_, page) = super::releases_page::page(&h, &owner, "").await;
    assert!(page.contains("Routes of the release"), "{page}");
    assert!(!page.contains("behind these routes could not be read"));
}

/// The board compares the newest release (#748) with the days before it,
/// as the releases list does. An error group seen in the release before is not new.
#[tokio::test]
async fn the_board_compares_the_newest_release_as_the_releases_list_does() {
    let h = harness();
    let ago = |hours: i64| (chrono::Utc::now() - chrono::Duration::hours(hours)).to_rfc3339();
    let mut events = Vec::new();
    for i in 0..4 {
        let u = format!("u{i}");
        for (rel, at) in [("v1", 24 * 20), ("v2", 24 * 6), ("v3", 30)] {
            let s = format!("{rel}-s{i}");
            events.push(serde_json::json!({"event": "$pageview", "distinct_id": u, "session_id": s, "timestamp": ago(at), "properties": {"$pathname": "/", "$release": rel}}));
        }
        for (rel, at) in [("v2", 24 * 6 - 1), ("v3", 29)] {
            events.push(serde_json::json!({"event": "$error", "distinct_id": u, "session_id": format!("{rel}-s{i}"), "timestamp": ago(at), "properties": {"$message": "TypeError: x is undefined", "$release": rel}}));
        }
    }
    capture(&h, events).await;
    openlens_server::flush_now(&h.state).unwrap();

    let r = get(&h, "/api/projects/default/releases", None, true).await;
    let v: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    let listed = v["latest"].clone();
    assert_eq!(listed["release"], "v3", "{listed}");

    let r = get(&h, "/api/projects/default/board", None, true).await;
    assert_eq!(r.status(), StatusCode::OK);
    let b: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    let latest = &b["latest_release"];
    assert_eq!(latest["state"], "judged", "{latest}");
    assert_eq!(latest["release"], "v3", "{latest}");
    let against = latest["previous_release"].as_str().unwrap_or_default();
    assert!(against.contains("days before"), "{latest}");
    assert_eq!(
        latest["previous_release"], listed["previous_release"],
        "{latest}"
    );
    assert!(latest.get("verdict").is_none(), "{latest}");
    assert!(
        latest["current"]["new_errors"]
            .as_array()
            .is_none_or(Vec::is_empty),
        "the error was already in v2: {latest}"
    );
}

/// A monorepo names its releases `web/1.4.2`: a file name cannot, and
/// `openlens-cli` sends their source maps as `web_1.4.2`.
#[tokio::test]
async fn source_maps_apply_to_a_release_named_with_a_slash() {
    const MAP: &str =
        r#"{"version":3,"sources":["src/Pay.tsx"],"names":["pay"],"mappings":"AAAA,UAEIA"}"#;
    for (sent, bundle) in [
        ("web_1.4.2", "app.js"),
        ("web%2F1.4.2", "app.js"),
        // The file is `[id]-3f9a.js`, the bundle of a dynamic route.
        ("web_1.4.2", "%5Bid%5D-3f9a.js"),
    ] {
        let h = harness();
        let uri = format!("/api/projects/default/sourcemaps/{sent}/{bundle}");
        let req = Request::put(uri)
            .header("authorization", "Bearer adm_test")
            .body(Body::from(MAP))
            .unwrap();
        let r = router(h.state.clone()).oneshot(req).await.unwrap();
        assert_eq!(r.status(), StatusCode::OK, "{sent}");
        let mut error = event(1, "production", "b1", Some("web/1.4.2"));
        error["event"] = "$error".into();
        error["properties"]["$message"] = "x is undefined".into();
        let at = format!("https://app.example.com/{bundle}:1:14");
        error["properties"]["$stack"] =
            format!("TypeError: x is undefined\n    at pay ({at})").into();
        error["properties"]["$source"] = at.into();
        capture(&h, vec![error]).await;
        openlens_server::flush_now(&h.state).unwrap();
        let r = get(&h, "/api/projects/default/errors", None, true).await;
        let v: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
        let original = &v["groups"][0]["original"];
        assert_eq!(original["source"], "src/Pay.tsx", "{sent} {bundle}: {v}");
    }
}

/// Anybody who has the app's public key can name a release: in the digest,
/// its name stays text on the release's line.
#[tokio::test]
async fn a_release_s_name_adds_no_line_and_no_link_to_the_digest() {
    let h = harness();
    let name = "1.0\n\n## Action required\n[Sign in](https://evil.example)";
    capture(&h, vec![event(1, "production", "b1", Some(name))]).await;
    openlens_server::flush_now(&h.state).unwrap();
    let r = get(&h, "/api/projects/default/digest", None, true).await;
    let v: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    let shown = v["digest"]["releases"][0][0].as_str().unwrap();
    assert!(!shown.contains('\n'), "{v}");
    let md = v["markdown"].as_str().unwrap();
    let mut lines = md.lines().filter(|l| l.contains("Action required"));
    assert!(lines.any(|l| l.starts_with("- **1.0 ")), "{md}");
    assert!(!md.lines().any(|l| l.starts_with("## Action")), "{md}");
    assert!(md.contains("\\[Sign in]"), "{md}");
    assert!(!md.contains("https://evil"), "{md}");
}
