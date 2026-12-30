//! Cookieless visitors, experiments, alerts, map health, goals and churn. Moved out of main.rs as is (#307).

use super::*;

#[tokio::test]
async fn cookieless_visitors_get_a_daily_id_and_no_durable_link() {
    let h = harness();
    let send = |batch: serde_json::Value| {
        let state = h.state.clone();
        let body = serde_json::json!({"key": h.key, "batch": batch}).to_string();
        async move {
            router(state)
                .oneshot(
                    Request::post("/capture")
                        .header("content-type", "application/json")
                        .header("x-forwarded-for", "198.51.100.23")
                        .header(
                            "user-agent",
                            "Mozilla/5.0 (X11; Linux x86_64) Firefox/132.0",
                        )
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap()
                .status()
        }
    };
    let view = |who: &str, page: &str| serde_json::json!({"event": "$pageview", "distinct_id": who, "session_id": "$cookieless", "properties": {"$pathname": page}});
    let login = serde_json::json!({"event": "$identify", "distinct_id": "ana", "session_id": "$cookieless", "properties": {"$anon_distinct_id": "$cookieless"}});
    for batch in [
        // A visitor, then the page that says who is signed in.
        serde_json::json!([view("$cookieless", "/")]),
        serde_json::json!([view("$cookieless", "/b"), login, view("ana", "/c")]),
        // She goes on, then signs out.
        serde_json::json!([view("ana", "/d")]),
        serde_json::json!([view("$cookieless", "/bye")]),
    ] {
        assert_eq!(send(batch).await, StatusCode::OK);
    }
    openlens_server::flush_now(&h.state).unwrap();
    let r = h
        .state
        .query
        .sql(
            "default",
            "SELECT distinct_id, session_id, path, properties FROM raw_events ORDER BY timestamp",
        )
        .await
        .unwrap();
    let all = serde_json::to_string(&r.rows).unwrap();
    assert!(
        !all.contains("$cookieless") && !all.contains("198.51.100.23"),
        "{all}"
    );
    assert!(
        !all.contains("anon_distinct_id"),
        "the daily id is never linked to the login"
    );
    let different = |rows: &[&serde_json::Map<String, serde_json::Value>], column: &str| {
        rows.iter()
            .filter_map(|x| x[column].as_str().map(str::to_owned))
            .collect::<std::collections::BTreeSet<String>>()
    };
    let (hers, visitor): (Vec<_>, Vec<_>) = r.rows.iter().partition(|x| x["distinct_id"] == "ana");
    assert_eq!((hers.len(), visitor.len()), (4, 2), "{all}");
    let paths = different(&visitor, "path");
    assert!(paths.contains("/") && paths.contains("/bye"), "{all}");
    let ids = different(&visitor, "distinct_id");
    assert_eq!(ids.len(), 1, "one visitor for the day: {ids:?}");
    // One session each while active, and none that is of both: it would say
    // which visitor she was.
    let (mine, theirs) = (
        different(&hers, "session_id"),
        different(&visitor, "session_id"),
    );
    assert_eq!((mine.len(), theirs.len()), (1, 1), "{all}");
    assert!(mine.is_disjoint(&theirs), "{all}");
}

#[tokio::test]
async fn experiment_flags_hand_out_variants_and_show_each_arm() {
    let h = harness();
    let owner = login_cookie(&h).await;
    assert_eq!(
        post_form(
            &h,
            "/p/default/flags-edit",
            &owner,
            "key=checkout&rollout=100&enabled=on&variants=control%3A50%2C+short%3A40"
        )
        .await,
        StatusCode::BAD_REQUEST,
        "weights must add up to 100"
    );
    assert_eq!(
        post_form(
            &h,
            "/p/default/flags-edit",
            &owner,
            "key=checkout&rollout=100&enabled=on&variants=control%3A50%2C+short%3A50"
        )
        .await,
        StatusCode::SEE_OTHER
    );
    let r = router(h.state.clone())
        .oneshot(
            Request::get(format!("/flags?key={}&distinct_id=u1", h.key))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    let arm = v["variants"]["checkout"].as_str().unwrap().to_owned();
    assert!(arm == "control" || arm == "short", "{v}");
    let body = serde_json::json!({
        "key": h.key,
        "batch": [
            {"event": "$pageview", "distinct_id": "u1", "session_id": "s1", "properties": {"$pathname": "/", "$flags": "checkout", "$variants": format!("checkout={arm}")}},
            {"event": "$pageview", "distinct_id": "u2", "session_id": "s2", "properties": {"$pathname": "/", "$flags": "checkout", "$variants": "other=x,checkout=short"}}
        ]
    })
    .to_string();
    let (status, _) = post(&h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let page = body_text(
        get(
            &h,
            "/p/default/flags-edit?key=checkout",
            Some(&owner),
            false,
        )
        .await,
    )
    .await;
    assert!(
        page.contains("Variants, last 30 days")
            && page.contains("<code>short</code>")
            && !page.contains(" style="),
        "{page}"
    );
}

#[tokio::test]
async fn quiet_hours_hold_non_urgent_alerts_and_down_shows_on_the_board() {
    use chrono::Timelike;
    let h = harness();
    let owner = login_cookie(&h).await;
    let now = chrono::Utc::now().hour();
    // Two hours: the next one may start while the test runs.
    let (a, b) = (now, (now + 2) % 24);
    assert_eq!(
        post_form(
            &h,
            "/p/default/settings/alerts",
            &owner,
            &format!("down=on&down_wait=2&health_path=%2F&quiet_start={a}&quiet_end={b}")
        )
        .await,
        StatusCode::SEE_OTHER
    );
    let body = serde_json::json!({
        "key": h.key,
        "batch": [
            {"event": "$error", "distinct_id": "u1", "session_id": "s1", "properties": {"$message": "RangeError: boom", "$pathname": "/"}},
            {"event": "$error", "distinct_id": "u2", "session_id": "s2", "properties": {"$message": "RangeError: boom", "$pathname": "/"}}
        ]
    })
    .to_string();
    let (status, _) = post(&h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    // The rule that watches new errors (#1143).
    let (s, v) = crate::alert_rules::call(
        &h,
        "PUT",
        "/api/projects/default/alert-rules/new-errors",
        "adm_test",
        serde_json::json!({"measure": "new_error", "value": 1, "reason": "two people is a lot here"}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    openlens_server::alert_tick(&h.state, 3).await;
    let queue = h
        .state
        .meta
        .project_setting("default", "alert_queue")
        .unwrap()
        .unwrap_or_default();
    assert!(
        queue.contains("RangeError"),
        "held during quiet hours: {queue}"
    );
    // Quiet hours off: the held alert goes out (nowhere to go here) and the queue empties.
    post_form(
        &h,
        "/p/default/settings/alerts",
        &owner,
        "down=on&down_wait=2&health_path=%2F",
    )
    .await;
    openlens_server::alert_tick(&h.state, 3).await;
    assert!(
        h.state
            .meta
            .project_setting("default", "alert_queue")
            .unwrap()
            .is_none_or(|q| q.is_empty())
    );
    // Two failed probes: the board says the app is down.
    h.state
        .meta
        .set_project_setting("default", "app_url", "http://127.0.0.1:9")
        .unwrap();
    openlens_server::alert_tick(&h.state, 4).await;
    openlens_server::alert_tick(&h.state, 6).await;
    let board = body_text(get(&h, "/p/default", Some(&owner), false).await).await;
    // The status strip's App cell says it in words (#614).
    let strip = &board[board.find(r#"aria-label="Production right now""#).unwrap()..];
    assert!(
        strip.contains("<strong class=\"v\">Down</strong>") && strip.contains("Down since"),
        "the strip on the board: {strip}"
    );
}

#[tokio::test]
async fn map_health_finds_planted_defects_and_versions_keep_author_and_message() {
    let h = harness();
    let put = |uri: &'static str, body: &'static str| {
        let st = h.state.clone();
        async move {
            let resp = router(st)
                .oneshot(
                    Request::put(uri)
                        .header("authorization", "Bearer adm_test")
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap();
            let status = resp.status();
            let v: serde_json::Value = serde_json::from_slice(
                &axum::body::to_bytes(resp.into_body(), 1 << 20)
                    .await
                    .unwrap(),
            )
            .unwrap();
            (status, v)
        }
    };
    let (status, _) = put(
        "/api/projects/default/feature-map",
        "features:\n  - key: docs\n    name: Docs\n    entry: { routes: ['/docs/*'] }\n",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, v) = put(
        "/api/projects/default/feature-map?message=split%20docs%20and%20edit",
        "features:\n  - key: reading\n    name: Reading\n    area: Docs\n    renamed_from: [docs, ghost]\n    success: doc_read\n    entry: { routes: ['/docs/*'] }\n  - key: edit\n    name: Edit\n    area: Docs\n    requires: [reading]\n    success: doc_saved\n    entry: { routes: ['/docs/:id/edit'] }\n  - key: gone\n    name: Gone\n    entry: { routes: ['/gone'] }\n",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(
        v["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["path"] == "features[0].renamed_from[1]"),
        "ghost was never a feature: {v}"
    );
    let mut events = vec![
        serde_json::json!({"event": "$pageview", "distinct_id": "u1", "properties": {"$pathname": "/docs/1/edit"}}),
        // One session that used `reading`, with flags, a release and an error (#411).
        serde_json::json!({"event": "$click", "distinct_id": "u9", "session_id": "s-feat", "properties": {"$pathname": "/docs/3", "$feature": "reading", "$flags": "beta-x,new-nav", "$release": "1.2.0"}}),
        serde_json::json!({"event": "$error", "distinct_id": "u9", "session_id": "s-feat", "properties": {"$pathname": "/docs/3", "$message": "Boom \"quoted\" here", "$release": "1.2.0"}}),
    ];
    for i in 0..5 {
        events.push(serde_json::json!({"event": "$pageview", "distinct_id": format!("p{i}"), "properties": {"$pathname": format!("/billing/{i}")}}));
        events.push(serde_json::json!({"event": "$click", "distinct_id": "u1", "properties": {"$pathname": "/docs/2", "$feature": "docs"}}));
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

    assert_eq!(
        get(&h, "/api/projects/default/feature-map/health", None, false)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let health: serde_json::Value = serde_json::from_str(
        &body_text(get(&h, "/api/projects/default/feature-map/health", None, true).await).await,
    )
    .unwrap();
    let kinds: Vec<&str> = health["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["kind"].as_str())
        .collect();
    for k in ["coverage", "overlap", "dead"] {
        assert!(kinds.contains(&k), "{k} missing: {health}");
    }
    // Numbers and no score (D-253): the share covered and the warnings.
    assert!(health.get("score").is_none() && health["coverage"].as_f64() < Some(1.0));
    assert!(health["warnings"].as_u64() >= Some(3), "{health}");
    let gap = health["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["kind"] == "coverage")
        .unwrap();
    assert_eq!(gap["level"], "warning");
    assert_eq!(gap["numbers"]["n"], 5, "{gap}");
    assert!(gap["numbers"]["share_range"]["high"].is_f64(), "{gap}");
    let reading = &health["features"][0];
    assert_eq!(reading["key"], "reading");
    assert!(
        reading["uses"].as_i64().unwrap() >= 5,
        "old `docs` tags count for `reading`: {health}"
    );
    assert!(
        health["areas"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["area"] == "Docs" && a["features"] == 2),
        "{health}"
    );
    assert_eq!(health["ladder"][0]["to"], "edit");

    let ctx: serde_json::Value = serde_json::from_str(
        &body_text(
            get(
                &h,
                "/api/projects/default/feature-map/features/docs",
                None,
                true,
            )
            .await,
        )
        .await,
    )
    .unwrap();
    assert_eq!(
        ctx["definition"]["key"], "reading",
        "a former key finds the feature"
    );
    assert_eq!(ctx["required_by"][0], "edit");
    // #411: per release, errors in its sessions, flags while used.
    assert!(
        ctx["releases"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["release"] == "1.2.0"),
        "{ctx}"
    );
    assert_eq!(ctx["errors"][0]["message"], "Boom \"quoted\" here", "{ctx}");
    assert_eq!(ctx["errors"][0]["last_session"], "s-feat");
    let flags: Vec<&str> = ctx["flags"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["flag"].as_str())
        .collect();
    assert!(
        flags.contains(&"beta-x") && flags.contains(&"new-nav"),
        "{ctx}"
    );
    assert!(
        ctx["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["session_id"] == "s-feat"),
        "{ctx}"
    );
    assert_eq!(ctx["area_peers"][0], "edit");
    assert_eq!(
        get(
            &h,
            "/api/projects/default/feature-map/features/nope",
            None,
            true
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );
    // The feature's own page (#411): breadcrumb, tabs, a former key redirects.
    let owner = login_cookie(&h).await;
    let page = body_text(get(&h, "/p/default/features/reading", Some(&owner), false).await).await;
    assert!(page.contains("aria-label=\"Breadcrumb\""), "{page}");
    assert!(
        page.contains("href=\"/p/default/features\">Features"),
        "{page}"
    );
    assert!(page.contains("More about Reading"), "{page}");
    let used = "/p/default/features/reading?tab=use";
    let used = body_text(get(&h, used, Some(&owner), false).await).await;
    assert!(
        used.contains("href=\"/p/default/features/edit\""),
        "a related feature links"
    );
    let hist = body_text(
        get(
            &h,
            "/p/default/features/reading?tab=history",
            Some(&owner),
            false,
        )
        .await,
    )
    .await;
    assert!(hist.contains("‹ Back to Reading") && hist.contains("Map versions"));
    // Every tab carries the filters and has its own view (#411).
    assert!(
        page.contains("/p/default/features/reading?tab=errors&amp;env="),
        "{page}"
    );
    for (tab, needle) in [
        ("errors", "Boom"),
        ("replays", "Recorded sessions that used it"),
        ("flags", "beta-x"),
        ("releases", "1.2.0"),
    ] {
        let r = get(
            &h,
            &format!("/p/default/features/reading?tab={tab}"),
            Some(&owner),
            false,
        )
        .await;
        assert_eq!(r.status(), StatusCode::OK, "{tab}");
        let body = body_text(r).await;
        assert!(body.contains(needle), "{tab}: {body}");
    }
    let old = get(&h, "/p/default/features/docs", Some(&owner), false).await;
    assert!(old.status().is_redirection());
    // The tab and the filters go with it.
    let asked = "?tab=errors&env=staging&release=1.4.0";
    let old = format!("/p/default/features/docs{asked}");
    let old = get(&h, &old, Some(&owner), false).await;
    let to = format!("/p/default/features/reading{asked}");
    assert_eq!(old.headers()["location"], to.as_str());
    let gone = get(&h, "/p/default/features/nope", Some(&owner), false).await;
    assert_eq!(gone.status(), StatusCode::NOT_FOUND);
    assert!(body_text(gone).await.contains("Back to the feature map"));
    // The downloads keep their URLs.
    let yaml = get(&h, "/p/default/features/map.yaml", Some(&owner), false).await;
    assert_eq!(yaml.status(), StatusCode::OK);
    // The map lists each feature as a link to its page.
    let map = body_text(get(&h, "/p/default/map", Some(&owner), false).await).await;
    assert!(map.contains("href=\"/p/default/features/reading\""));

    let versions: serde_json::Value = serde_json::from_str(
        &body_text(get(&h, "/api/projects/default/feature-map/versions", None, true).await).await,
    )
    .unwrap();
    assert_eq!(versions["versions"][0]["version"], 2);
    assert_eq!(versions["versions"][0]["message"], "split docs and edit");
    assert_eq!(versions["versions"][0]["author"], "api (admin token)");

    let owner = login_cookie(&h).await;
    let page = body_text(get(&h, "/p/default/map", Some(&owner), false).await).await;
    assert!(
        page.contains("Map health, last 30 days")
            && page.contains("Adoption ladder")
            && page.contains("split docs and edit")
            && !page.contains(" style="),
    );
}

#[tokio::test]
async fn flag_rules_target_plan_and_custom_properties() {
    let h = harness();
    let resp = router(h.state.clone())
        .oneshot(
            Request::put("/api/projects/default/flags/pro-export")
                .header("authorization", "Bearer adm_test")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"key":"pro-export","enabled":true,"rollout":100,"rules":[{"property":"plan","op":"in","values":["pro","team"]},{"property":"seats","op":"not_in","values":["1"]}]}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let flags = |q: &'static str| {
        let (st, key) = (h.state.clone(), h.key.clone());
        async move {
            let resp = router(st)
                .oneshot(
                    Request::get(format!("/flags?key={key}&distinct_id=u1{q}"))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            let v: serde_json::Value = serde_json::from_slice(
                &axum::body::to_bytes(resp.into_body(), 1 << 20)
                    .await
                    .unwrap(),
            )
            .unwrap();
            v["flags"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f == "pro-export")
        }
    };
    assert!(flags("&plan=pro&p.seats=12").await);
    assert!(
        flags("&p.plan=Team&p.seats=3").await,
        "p.plan works too, any case"
    );
    assert!(!flags("&plan=free&p.seats=12").await);
    assert!(!flags("&plan=pro&p.seats=1").await);
    assert!(!flags("&plan=pro").await, "seats not sent: out");
    // A bad rule is refused.
    let resp = router(h.state.clone())
        .oneshot(
            Request::put("/api/projects/default/flags/bad")
                .header("authorization", "Bearer adm_test")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"key":"bad","enabled":true,"rollout":100,"rules":[{"property":"Bad Key","op":"in","values":["x"]}]}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(resp.status().is_client_error());
}

/// #665: changing an existing flag through `PATCH` (what the MCP
/// `set_flag` tool sends) keeps what it was not given, including the
/// fields it cannot send: an experiment's users and holdout.
#[tokio::test]
async fn patching_a_flag_keeps_its_users_and_holdout() {
    let h = harness();
    let send = |method: &'static str, body: &'static str| {
        let st = h.state.clone();
        async move {
            let resp = router(st)
                .oneshot(
                    Request::builder()
                        .method(method)
                        .uri("/api/projects/default/flags/winback")
                        .header("authorization", "Bearer adm_test")
                        .header("content-type", "application/json")
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap();
            let status = resp.status();
            let v: serde_json::Value = serde_json::from_slice(
                &axum::body::to_bytes(resp.into_body(), 1 << 20)
                    .await
                    .unwrap(),
            )
            .unwrap();
            (status, v)
        }
    };
    let (status, _) = send(
        "PUT",
        r#"{"key":"winback","enabled":true,"rollout":20,"users":["u1","u2"],"holdout":20,"description":"at-risk users"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, v) = send(
        "PATCH",
        r#"{"rollout":100,"roles":["admin"],"rules":[{"property":"plan","op":"in","values":["pro"]}]}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let f = &v["flag"];
    assert_eq!(
        f["roles"],
        serde_json::json!(["admin"]),
        "a passed field changes"
    );
    assert!(f["rules"].as_array().is_some_and(|r| !r.is_empty()));
    assert_eq!(f["users"], serde_json::json!(["u1", "u2"]), "users kept");
    assert_eq!(f["holdout"], 20, "holdout kept");
    assert_eq!(f["description"], "at-risk users", "description kept");
}

#[tokio::test]
async fn goals_part_two_guardrails_objectives_and_the_api() {
    let h = harness();
    let (status, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    // A goal stored before #272 (no guardrails, no releases) still loads.
    h.state
        .meta
        .set_project_setting(
            "default",
            "goals",
            r#"[{"id":"old1","kpi":"error_rate","target":0.0,"up":false,"deadline":"2099-01-01","owner":"","baseline":0.0,"created":"2026-01-01"}]"#,
        )
        .unwrap();
    let set = |body: serde_json::Value| {
        let st = h.state.clone();
        async move {
            let resp = router(st)
                .oneshot(
                    Request::post("/api/projects/default/goals")
                        .header("authorization", "Bearer adm_test")
                        .header("content-type", "application/json")
                        .body(Body::from(body.to_string()))
                        .unwrap(),
                )
                .await
                .unwrap();
            let s = resp.status();
            let v: serde_json::Value = serde_json::from_slice(
                &axum::body::to_bytes(resp.into_body(), 1 << 20)
                    .await
                    .unwrap(),
            )
            .unwrap_or_default();
            (s, v)
        }
    };
    let deadline = (chrono::Utc::now() + chrono::Duration::days(60))
        .format("%Y-%m-%d")
        .to_string();
    let (s, v) = set(serde_json::json!({
        "kpi": "bounce_rate", "target": 0.1, "deadline": deadline,
        "guardrails": [{"kpi": "avg_secs", "limit": 1000.0}, {"kpi": "error_rate"}]
    }))
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["goal"]["guardrails"].as_array().unwrap().len(), 2);
    let gid = v["goal"]["id"].as_str().unwrap().to_owned();
    let (s, v) =
        set(serde_json::json!({ "kpi": "bounce_rate", "target": 0.1, "releases": 3 })).await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "no releases seen yet: {v}"
    );
    let (s, _) =
        set(serde_json::json!({ "kpi": "bounce_rate", "target": 3.0, "deadline": deadline })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "a share above 1");

    let owner = login_cookie(&h).await;
    let tomorrow = (chrono::Utc::now() + chrono::Duration::days(1))
        .format("%Y-%m-%d")
        .to_string();
    assert_eq!(
        post_form(
            &h,
            "/p/default/objectives",
            &owner,
            &format!("title=Calmer+sessions&goal1={gid}&end={tomorrow}")
        )
        .await,
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        post_form(
            &h,
            "/p/default/objectives",
            &owner,
            &format!("title=x&goal1=nope&end={tomorrow}")
        )
        .await,
        StatusCode::BAD_REQUEST
    );
    let page = body_text(get(&h, "/p/default/goals", Some(&owner), false).await).await;
    assert!(
        page.contains("Calmer sessions")
            && page.contains("guardrail breached")
            && !page.contains(" style="),
        "avg_secs is under its 1000 s floor"
    );
    // The period ends: the hourly pass archives it and alerts on the guardrail.
    let mut objectives: serde_json::Value = serde_json::from_str(
        &h.state
            .meta
            .project_setting("default", "objectives")
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    objectives[0]["end"] = serde_json::json!("2020-01-01");
    h.state
        .meta
        .set_project_setting("default", "objectives", &objectives.to_string())
        .unwrap();
    openlens_server::alert_tick(&h.state, 3).await;
    let objectives: serde_json::Value = serde_json::from_str(
        &h.state
            .meta
            .project_setting("default", "objectives")
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        objectives[0]["archived"]["results"][0][0],
        gid.as_str(),
        "{objectives}"
    );
    let incidents = h.state.meta.incidents("default", 0).unwrap();
    assert!(
        incidents
            .iter()
            .any(|i| i.0 == format!("guardrail:{gid}:avg_secs")),
        "{incidents:?}"
    );
    let api: serde_json::Value = serde_json::from_str(
        &body_text(get(&h, "/api/projects/default/goals", None, true).await).await,
    )
    .unwrap();
    assert_eq!(api["goals"].as_array().unwrap().len(), 2, "{api}");
    assert!(
        api["goals"][1]["guardrails"][0]["breached"] == true,
        "{api}"
    );
    let page = body_text(get(&h, "/p/default/goals", Some(&owner), false).await).await;
    assert!(page.contains("Past objectives"));
    let digest = body_text(get(&h, "/api/projects/default/digest", None, true).await).await;
    assert!(digest.contains("## Goals"), "{digest}");
}

/// #1188: who came back is counted under the roles the map names, as the
/// churn report counts them.
#[tokio::test]
async fn win_back_flags_follow_the_roles_of_the_map() {
    let h = harness();
    let meta = &h.state.meta;
    let map = "roles:\n  - key: staff\n    match: [owner]\nfeatures:\n  - key: notes\n    name: Notes\n    entry: { routes: ['/notes'] }\n";
    meta.save_feature_map("default", map).unwrap();
    let back = r#"{"key":"back","enabled":true,"rollout":100,"users":["u1"]}"#;
    meta.save_flag("default", "back", back).unwrap();
    let body = serde_json::json!({ "key": h.key, "batch": [
        {"event": "$pageview", "distinct_id": "u1", "properties": {"$pathname": "/notes", "$role": "owner"}}
    ]});
    post(&h, "/capture", body.to_string().into_bytes(), false).await;
    openlens_server::flush_now(&h.state).unwrap();
    for (role, active) in [("staff", 1), ("owner", 0)] {
        let uri = format!("/api/projects/default/churn/flags?role={role}");
        let text = body_text(get(&h, &uri, None, true).await).await;
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["flags"][0]["treated_active"], active, "{role}: {text}");
    }
}

#[tokio::test]
async fn churn_part_two_cancels_exports_and_win_back_flags() {
    let h = harness();
    // Identity read from the metadata store from the start, as on a
    // running server (`backfill_all` at start-up). Without it, the first
    // batch starts the backfill in the background, and until it ends the
    // engine reads identity derived from the files, kept up to 30 s: a
    // copy taken while the batch was being written hid `quitter` from
    // `persons` in about half the runs (#761).
    openlens_server::identity::backfill(&h.state, "default")
        .await
        .unwrap();
    h.state
        .meta
        .save_feature_map(
            "default",
            "churn_event: plan_cancelled\nfeatures:\n  - key: notes\n    name: Notes\n    success: note_saved\n    entry: { routes: ['/notes'] }\n",
        )
        .unwrap();
    let ts = |days: i64| (chrono::Utc::now() - chrono::Duration::days(days)).to_rfc3339();
    let mut batch = Vec::new();
    // "=evil": quiet for 10 of 14 days and slowing down.
    for d in [27, 26, 25, 20, 18, 10] {
        batch.push(serde_json::json!({"event": "$pageview", "distinct_id": "=evil,\"x\"", "timestamp": ts(d), "properties": {"$pathname": "/notes", "$role": "owner"}}));
    }
    batch.push(serde_json::json!({"event": "$identify", "distinct_id": "=evil,\"x\"", "timestamp": ts(27), "properties": {"$role": "owner"}}));
    // "quitter" cancels explicitly, yesterday.
    batch.push(serde_json::json!({"event": "$identify", "distinct_id": "quitter", "timestamp": ts(3), "properties": {"$role": "owner"}}));
    batch.push(serde_json::json!({"event": "$pageview", "distinct_id": "quitter", "timestamp": ts(2), "properties": {"$pathname": "/notes"}}));
    batch.push(serde_json::json!({"event": "plan_cancelled", "distinct_id": "quitter", "timestamp": ts(1)}));
    let (status, _) = post(
        &h,
        "/capture",
        serde_json::json!({ "key": h.key, "batch": batch })
            .to_string()
            .into_bytes(),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let api: serde_json::Value = serde_json::from_str(
        &body_text(get(&h, "/api/projects/default/churn", None, true).await).await,
    )
    .unwrap();
    assert_eq!(api["cancelled"], 1, "{api}");
    assert_eq!(api["quiet"][0]["distinct_id"], "=evil,\"x\"", "{api}");
    assert!(api.get("reasons").is_none(), "{api}");
    // The caller's limits decide who is listed (#1147).
    let quiet = |query: &'static str| {
        let h = &h;
        async move {
            let uri = format!("/api/projects/default/churn?{query}");
            let text = body_text(get(h, &uri, None, true).await).await;
            serde_json::from_str::<serde_json::Value>(&text).unwrap()["quiet_matched"].clone()
        }
    };
    assert_eq!(quiet("idle_days=8&min_drop=1").await, 1);
    assert_eq!(quiet("idle_days=12").await, 0);
    let owner = login_cookie(&h).await;
    let page = body_text(get(&h, "/p/default/churn?idle_days=8", Some(&owner), false).await).await;
    assert!(
        page.contains("What differs from those who stayed")
            && page.contains("Exit survey")
            && page.contains("plan_cancelled")
            && page.contains("Make the flag")
            && !page.contains(" style="),
    );
    let csv = body_text(get(&h, "/p/default/churn/quiet.csv", Some(&owner), false).await).await;
    assert!(
        csv.starts_with("distinct_id,role,") && csv.contains("\"'=evil,\"\"x\"\"\""),
        "quoted, and no formula: {csv}"
    );
    // The export and the flag are about the users the page listed: this
    // one is an owner, in production.
    for other in ["role=viewer", "env=staging"] {
        let uri = format!("/p/default/churn/quiet.csv?{other}");
        let csv = body_text(get(&h, &uri, Some(&owner), false).await).await;
        assert!(!csv.contains("evil"), "{other}: {csv}");
        assert_eq!(
            post_form(
                &h,
                "/p/default/churn/audience",
                &owner,
                &format!("holdout=30&idle_days=8&{other}")
            )
            .await,
            StatusCode::BAD_REQUEST,
            "{other}"
        );
    }
    assert_eq!(
        get(&h, "/p/default/churn/quiet.csv", None, false)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    // Without a limit there is nobody to list: OpenLens has no rule.
    assert_eq!(
        post_form(&h, "/p/default/churn/audience", &owner, "holdout=30").await,
        StatusCode::BAD_REQUEST
    );
    let limited = "holdout=30&idle_days=8&min_drop=";
    assert_eq!(
        post_form(&h, "/p/default/churn/audience", &owner, limited).await,
        StatusCode::SEE_OTHER
    );
    let flags = openlens_server::flags_for_tests(&h.state, "default").await;
    let f = flags
        .iter()
        .find(|f| f.key.starts_with("win-back-"))
        .unwrap();
    assert_eq!((f.enabled, f.holdout, f.users.len()), (false, 30, 1));
    let page = body_text(get(&h, "/p/default/churn?idle_days=8", Some(&owner), false).await).await;
    assert!(page.contains("Win-back flags"));
    // #1188: the API's flag lists the users its report lists, filter by
    // filter.
    for (k, v, listed) in [
        ("role", "owner", 1),
        ("role", "viewer", 0),
        ("env", "staging", 0),
    ] {
        let uri = format!("/api/projects/default/churn?idle_days=8&{k}={v}");
        let text = body_text(get(&h, &uri, None, true).await).await;
        let report: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(report["quiet_matched"], listed, "{k}={v}: {text}");
        let mut body = serde_json::json!({ "idle_days": 8 });
        body[k] = v.into();
        let r = router(h.state.clone())
            .oneshot(
                Request::post("/api/projects/default/churn/flags")
                    .header("authorization", "Bearer adm_test")
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        if listed == 0 {
            assert_eq!(r.status(), StatusCode::UNPROCESSABLE_ENTITY, "{k}={v}");
            continue;
        }
        assert_eq!(r.status(), StatusCode::OK, "{k}={v}");
        let made: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
        let flags = openlens_server::flags_for_tests(&h.state, "default").await;
        let f = flags.iter().find(|f| made["flag"] == f.key.as_str());
        assert_eq!(f.unwrap().users, ["=evil,\"x\""], "{k}={v}");
    }
    // Who came back counts under the filters asked for: this person was
    // active this week, in production only.
    let back = r#"{"key":"back","enabled":true,"rollout":100,"users":["quitter"]}"#;
    h.state.meta.save_flag("default", "back", back).unwrap();
    for (query, active) in [("", 1), ("?env=production", 1), ("?env=staging", 0)] {
        let uri = format!("/api/projects/default/churn/flags{query}");
        let text = body_text(get(&h, &uri, None, true).await).await;
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        let mut flags = v["flags"].as_array().unwrap().iter();
        let f = flags.find(|f| f["flag"] == "back").unwrap();
        assert_eq!(f["treated_active"], active, "{query}: {text}");
    }
}

/// The users of an account the flag is always on for got the nudge: they
/// are no part of its control group.
#[tokio::test]
async fn an_always_on_account_is_not_in_the_control_group() {
    let h = harness();
    let ids: Vec<String> = (0..12).map(|i| format!("n{i}")).collect();
    let batch: Vec<serde_json::Value> = ids
        .iter()
        .map(|id| serde_json::json!({"event": "$identify", "distinct_id": id, "properties": {"$account": "acme"}}))
        .collect();
    let body = serde_json::json!({ "key": h.key, "batch": batch }).to_string();
    let (status, _) = post(&h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    for (accounts, treated) in [(vec!["acme"], true), (vec!["other"], false)] {
        let flag = serde_json::json!({"key": "nudge", "enabled": true, "rollout": 100,
            "users": ids, "holdout": 50, "accounts": accounts});
        let json = flag.to_string();
        h.state.meta.save_flag("default", "nudge", &json).unwrap();
        let text = body_text(get(&h, "/api/projects/default/churn/flags", None, true).await).await;
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["flags"][0]["held"] == 0, treated, "{text}");
    }
}

/// A check added since a map was stored refuses the next push of it, never
/// the map in use.
#[tokio::test]
async fn a_map_stored_before_a_check_is_still_the_projects_map() {
    let h = harness();
    let yaml = "features:\n  - key: files\n    name: Files\n    success: file_opened\n    entry: { routes: ['/files', '/files/*.pdf'] }\n";
    h.state.meta.save_feature_map("default", yaml).unwrap();

    let health = get(&h, "/api/projects/default/feature-map/health", None, true).await;
    assert_eq!(health.status(), StatusCode::OK);
    let owner = login_cookie(&h).await;
    let page = body_text(get(&h, "/p/default/map", Some(&owner), false).await).await;
    assert!(page.contains("/p/default/features/files"), "{page}");
    assert!(page.contains("features[0].entry.routes[1]"), "{page}");
    let one = get(&h, "/p/default/features/files", Some(&owner), false).await;
    assert_eq!(one.status(), StatusCode::OK);

    let pushed = router(h.state.clone())
        .oneshot(
            Request::put("/api/projects/default/feature-map")
                .header("authorization", "Bearer adm_test")
                .body(Body::from(yaml))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(pushed.status(), StatusCode::UNPROCESSABLE_ENTITY);
}
