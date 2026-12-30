//! Capture, health and the SDK. Moved out of main.rs as is (#307).

use super::*;

#[tokio::test]
async fn healthz_answers_ok_and_unknown_routes_do_not() {
    let h = harness();
    let ok = router(h.state.clone())
        .oneshot(Request::get("/healthz").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(ok.status(), StatusCode::OK);
    let v = router(h.state.clone())
        .oneshot(Request::get("/version").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(v.status(), StatusCode::OK);
    let body: serde_json::Value =
        serde_json::from_slice(&axum::body::to_bytes(v.into_body(), 1 << 16).await.unwrap())
            .unwrap();
    assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));
    let missing = router(h.state.clone())
        .oneshot(Request::get("/nope").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert!(missing.status().is_client_error());
}

#[tokio::test]
async fn captured_events_are_stored_and_identify_updates_the_person() {
    let h = harness();
    let (status, body) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["accepted"], 2);
    assert_eq!(body["rejected"].as_array().unwrap().len(), 1);

    openlens_server::flush_now(&h.state).unwrap();
    assert_eq!(count_rows(&h.state.data_dir, "default").unwrap(), 2);
    let person = h.state.meta.person("default", "u1").unwrap().unwrap();
    assert_eq!(person.role.as_deref(), Some("owner"));
}

#[tokio::test]
async fn gzip_bodies_are_accepted_and_bombs_are_refused() {
    let h = harness();
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    enc.write_all(&batch(&h.key)).unwrap();
    let (status, _) = post(&h, "/e", enc.finish().unwrap(), true).await;
    assert_eq!(status, StatusCode::OK);

    // 20 MB of zeros compresses to a few kB: must be refused, not inflated.
    let mut bomb = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    bomb.write_all(&vec![b' '; 20 * 1024 * 1024]).unwrap();
    let (status, _) = post(&h, "/capture", bomb.finish().unwrap(), true).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn wrong_or_missing_keys_are_unauthorized() {
    let h = harness();
    let (status, _) = post(&h, "/capture", batch("pk_wrong"), false).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = post(&h, "/capture", br#"{"batch":[]}"#.to_vec(), false).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn hostile_bodies_get_client_errors_not_crashes() {
    let h = harness();
    for body in openlens_testkit::hostile_capture_bodies() {
        let (status, _) = post(&h, &format!("/capture?key={}", h.key), body, false).await;
        assert!(
            status.is_client_error() || status == StatusCode::OK,
            "unexpected {status}"
        );
    }
}

#[tokio::test]
async fn sdk_is_served_as_cacheable_javascript() {
    let h = harness();
    let resp = router(h.state.clone())
        .oneshot(Request::get("/c.js").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let ct = resp.headers()["content-type"].to_str().unwrap().to_owned();
    assert!(ct.starts_with("application/javascript"));
    let body = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    assert!(body.len() > 1000);
    let rec = get(&h, "/r.js", None, false).await;
    assert_eq!(rec.status(), StatusCode::OK);
    let body = axum::body::to_bytes(rec.into_body(), 1 << 22)
        .await
        .unwrap();
    assert!(body.len() > 10_000);
}

/// `replay_rate` from `/flags` (#327).
async fn replay_rate(h: &Harness) -> f64 {
    rates(h).await.0
}

/// `replay_rate` and `sample_rate` (#702) from `/flags`.
async fn rates(h: &Harness) -> (f64, f64) {
    let r = get(
        h,
        &format!("/flags?key={}&distinct_id=u1", h.key),
        None,
        false,
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);
    let v: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    (
        v["replay_rate"].as_f64().unwrap(),
        v["sample_rate"].as_f64().unwrap(),
    )
}

#[tokio::test]
async fn the_replay_rate_follows_yesterdays_active_users() {
    // No data yet: every session is recorded.
    let empty = harness();
    let everything = replay_rate(&empty).await;

    let h = harness();
    let yesterday = (chrono::Utc::now() - chrono::Duration::days(1)).to_rfc3339();
    let today = chrono::Utc::now().to_rfc3339();
    let ev = |who: String, ts: &str, env: &str| {
        serde_json::json!({"event": "$pageview", "distinct_id": who, "timestamp": ts,
            "properties": {"$pathname": "/", "$environment": env}})
    };
    let active = 400;
    let mut batch: Vec<_> = (0..active)
        .map(|i| ev(format!("u{i}"), &yesterday, "production"))
        .collect();
    // Twice: a person counts once.
    batch.push(ev("u0".into(), &yesterday, "production"));
    // Today and staging are not yesterday's production users.
    batch.extend((0..300).map(|i| ev(format!("t{i}"), &today, "production")));
    batch.extend((0..300).map(|i| ev(format!("s{i}"), &yesterday, "staging")));
    for part in batch.chunks(500) {
        let (status, _) = post(
            &h,
            "/capture",
            serde_json::json!({ "key": h.key, "batch": part })
                .to_string()
                .into_bytes(),
            false,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
    openlens_server::flush_now(&h.state).unwrap();
    let (rate, sample) = rates(&h).await;
    assert!(rate < everything, "{rate} < {everything}");
    // The same count gives the share of sessions sending distribution-only
    // events (#702, D-107), from a larger budget.
    assert!(sample > rate, "{sample} > {rate}");
    assert_eq!(
        sample,
        openlens_engine::replay_rate::sample_rate_for(i64::from(active))
    );
    // About the daily budget of recordings out of yesterday's users.
    let budget = openlens_engine::replay_rate::DAILY_BUDGET as f64;
    assert!((rate * f64::from(active) - budget).abs() < 1.0, "{rate}");

    // The replay page says why.
    let owner = login_cookie(&h).await;
    let page = body_text(get(&h, "/p/default/replays", Some(&owner), false).await).await;
    assert!(
        page.contains(&format!("yesterday&#39;s {active} active people"))
            || page.contains(&format!("yesterday's {active} active people")),
        "the reason is shown"
    );
    assert!(page.contains("error or a rage click"));
    // Agents read the same through the API.
    let api: serde_json::Value = serde_json::from_str(
        &body_text(get(&h, "/api/projects/default/replays", None, true).await).await,
    )
    .unwrap();
    assert_eq!(api["replay_rate"]["rate"].as_f64(), Some(rate), "{api}");
}

/// People counted through `events`, by the server's engine.
async fn users(q: &openlens_query::QueryEngine) -> i64 {
    q.sql(
        "default",
        "SELECT count(DISTINCT distinct_id) AS n FROM events",
    )
    .await
    .unwrap()
    .rows[0]["n"]
        .as_i64()
        .unwrap()
}

/// #450: a `$identify` received after anonymous events still gives them to
/// the user, through the identity recorded at capture.
#[tokio::test]
async fn an_identify_after_anonymous_events_counts_the_person_once() {
    let h = harness();
    let send = |batch: serde_json::Value| {
        let body = serde_json::json!({ "key": h.key, "batch": batch }).to_string();
        post(&h, "/capture", body.into_bytes(), false)
    };
    let (s, _) = send(serde_json::json!([
        {"event": "$pageview", "distinct_id": "anon-1", "properties": {"$pathname": "/"}},
        {"event": "$pageview", "distinct_id": "anon-1", "properties": {"$pathname": "/pricing"}}
    ]))
    .await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let (s, _) = send(serde_json::json!([
        {"event": "$identify", "distinct_id": "alice", "properties": {"$anon_distinct_id": "anon-1"}},
        {"event": "note_saved", "distinct_id": "alice"}
    ]))
    .await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    openlens_server::identity::backfill(&h.state, "default")
        .await
        .unwrap();

    let kept = h.state.meta.identities("default").unwrap().unwrap();
    assert_eq!(kept.aliases, vec![("anon-1".into(), "alice".into())]);
    assert_eq!(kept.persons.len(), 1);
    assert_eq!(users(&h.state.query).await, 1);
}

/// #450: data stored before identity was kept at ingestion (no tables) is
/// backfilled once from the files, with the same results.
#[tokio::test]
async fn identity_is_backfilled_from_existing_events_with_the_same_results() {
    let h = harness();
    let at = chrono::Utc::now();
    let ev = |n: usize, event: &str, who: &str, props: &str| openlens_event::Event {
        uuid: format!("old-{n}"),
        project: "default".into(),
        event: event.into(),
        distinct_id: who.into(),
        session_id: None,
        timestamp: at - chrono::Duration::minutes(10 - n as i64),
        received_at: at,
        url: None,
        path: Some("/".into()),
        feature: None,
        role: None,
        account: None,
        plan: None,
        environment: "production".into(),
        release: None,
        flags: None,
        properties: props.into(),
    };
    // Written straight to storage, as an older release left them.
    {
        let mut w = h.state.writer.lock().unwrap();
        w.append(&[
            ev(0, "$pageview", "anon-1", "{}"),
            ev(1, "$identify", "alice", r#"{"$anon_distinct_id":"anon-1"}"#),
            ev(2, "$pageview", "anon-2", "{}"),
            ev(
                3,
                "$identify",
                "bob",
                r#"{"$anon_distinct_id":"anon-2","$internal":true}"#,
            ),
            ev(4, "$pageview", "anon-3", "{}"),
        ])
        .unwrap();
        w.flush().unwrap();
    }
    assert!(h.state.meta.identities("default").unwrap().is_none());
    let files = openlens_query::QueryEngine::new(&h.state.data_dir, Default::default());
    let persons = "SELECT person, first_seen, internal FROM persons ORDER BY person";
    let before = files.sql("default", persons).await.unwrap().rows;

    openlens_server::identity::backfill(&h.state, "default")
        .await
        .unwrap();
    let kept = h.state.meta.identities("default").unwrap().unwrap();
    assert_eq!(kept.aliases.len(), 2);
    assert_eq!(kept.persons.len(), before.len());
    let ready = openlens_query::QueryEngine::new(&h.state.data_dir, Default::default())
        .with_identity(openlens_server::identity::source(h.state.meta.clone()));
    assert_eq!(users(&ready).await, users(&files).await);
    assert_eq!(ready.sql("default", persons).await.unwrap().rows, before);
    assert_eq!(ready.identity_scans(), 0, "the files are not scanned again");
    // Running it again changes nothing.
    openlens_server::identity::backfill(&h.state, "default")
        .await
        .unwrap();
    assert_eq!(h.state.meta.identities("default").unwrap().unwrap(), kept);
}

/// `/c.js` sends the server's version as `$lib_version`: the bundle is
/// built with a placeholder, since `main`'s manifests lag the release.
#[tokio::test]
async fn the_sdk_reports_the_servers_version() {
    let h = harness();
    let c = get(&h, "/c.js", None, false).await;
    let body = axum::body::to_bytes(c.into_body(), 1 << 22).await.unwrap();
    let sdk = String::from_utf8(body.to_vec()).unwrap();
    assert!(!sdk.contains("0.0.0-openlens-version"), "placeholder left");
    assert!(
        sdk.contains(&format!("\"{}\"", env!("CARGO_PKG_VERSION"))),
        "server version missing from /c.js"
    );
}

/// #675: `/c.js` stays at its pasted address with a short cache, and
/// points the recorder and the survey widget to content-hashed URLs that
/// browsers keep for a year. The stable `/r.js` and `/s.js` still answer
/// (the npm package, and a `/c.js` cached before an upgrade, load them).
#[tokio::test]
async fn the_sdk_loads_its_bundles_from_hashed_immutable_urls() {
    let h = harness();
    let text = |r: axum::response::Response| async move {
        let body = axum::body::to_bytes(r.into_body(), 1 << 22).await.unwrap();
        String::from_utf8(body.to_vec()).unwrap()
    };
    let c = get(&h, "/c.js", None, false).await;
    let cache = c.headers()["cache-control"].to_str().unwrap().to_owned();
    assert!(cache.contains("max-age") && !cache.contains("immutable"));
    let sdk = text(c).await;
    for (prefix, stable) in [("/sdk/r/", "/r.js"), ("/sdk/s/", "/s.js")] {
        assert!(!sdk.contains(stable), "{stable} left in /c.js");
        let at = sdk.find(prefix).unwrap();
        let path = &sdk[at..at + sdk[at..].find(".js").unwrap() + 3];
        let hashed = get(&h, path, None, false).await;
        assert_eq!(hashed.status(), StatusCode::OK, "{path}");
        let cache = hashed.headers()["cache-control"].to_str().unwrap();
        assert!(cache.contains("immutable"), "{path}: {cache}");
        assert_eq!(hashed.headers()["access-control-allow-origin"], "*");
        let old = get(&h, stable, None, false).await;
        assert_eq!(old.status(), StatusCode::OK, "{stable}");
        assert!(
            !old.headers()["cache-control"]
                .to_str()
                .unwrap()
                .contains("immutable")
        );
        assert_eq!(text(hashed).await, text(old).await, "{path} is {stable}");
        // A name from before an upgrade goes to the stable URL.
        let stale = get(&h, &format!("{prefix}0000000000000000.js"), None, false).await;
        assert!(stale.status().is_redirection(), "{prefix}");
        assert_eq!(stale.headers()["location"], stable);
    }
}

/// The response to `uri` with `accept-encoding` set: its encoding and body.
async fn fetch_encoded(h: &Harness, uri: &str, encoding: &str) -> (Option<String>, Vec<u8>) {
    let resp = router(h.state.clone())
        .oneshot(
            Request::get(uri)
                .header("accept-encoding", encoding)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK, "{uri}");
    let enc = resp
        .headers()
        .get("content-encoding")
        .map(|v| v.to_str().unwrap().to_owned());
    let body = axum::body::to_bytes(resp.into_body(), 1 << 22)
        .await
        .unwrap();
    (enc, body.to_vec())
}

/// Scripts and assets go out compressed when asked; ingestion answers do
/// not (#674).
#[tokio::test]
async fn scripts_and_assets_are_compressed_but_ingestion_answers_are_not() {
    let h = harness();
    for uri in ["/c.js", "/assets/app.css", "/r.js", "/assets/player.js"] {
        let (plain_enc, plain) = fetch_encoded(&h, uri, "identity").await;
        assert_eq!(plain_enc, None, "{uri}");
        let (br_enc, br) = fetch_encoded(&h, uri, "br").await;
        assert_eq!(br_enc.as_deref(), Some("br"), "{uri}");
        assert!(br.len() < plain.len(), "{uri}");
        let (gz_enc, gz) = fetch_encoded(&h, uri, "gzip").await;
        assert_eq!(gz_enc.as_deref(), Some("gzip"), "{uri}");
        let mut inflated = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(&gz[..]), &mut inflated)
            .unwrap();
        assert_eq!(inflated, plain, "{uri}");
    }

    let resp = router(h.state.clone())
        .oneshot(
            Request::post("/capture")
                .header("content-type", "application/json")
                .header("accept-encoding", "gzip, br")
                .body(Body::from(batch(&h.key)))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(resp.headers().get("content-encoding").is_none());
    let body = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["accepted"], 2);
}

/// A chunk the server could not store is not "already imported": the CLI
/// skips those, and its events would be lost.
#[tokio::test]
async fn an_import_that_was_not_stored_is_taken_again() {
    let h = harness();
    let send = || {
        let st = h.state.clone();
        async move {
            let line = r#"{"event":"entry_saved","distinct_id":"old1","timestamp":"2026-10-02T09:00:00Z"}"#;
            let req = Request::post("/api/projects/default/import")
                .header("authorization", "Bearer adm_test")
                .body(Body::from(line))
                .unwrap();
            router(st).oneshot(req).await.unwrap().status()
        }
    };
    let writer = h.state.writer.clone();
    let broken = std::thread::spawn(move || {
        let _held = writer.lock().unwrap();
        panic!("a writer that fails");
    });
    assert!(broken.join().is_err());
    assert_eq!(send().await, StatusCode::SERVICE_UNAVAILABLE);
    h.state.writer.clear_poison();
    assert_eq!(send().await, StatusCode::OK, "it was never stored");
    assert_eq!(send().await, StatusCode::CONFLICT);
}

/// Every line refused: sent again, the chunk is refused again, not
/// "already imported", or a second run of the CLI would pass (#1187).
#[tokio::test]
async fn an_import_that_took_nothing_is_not_kept_as_imported() {
    let h = harness();
    for _ in 0..2 {
        let req = Request::post("/api/projects/default/import")
            .header("authorization", "Bearer adm_test")
            .body(Body::from("not json"))
            .unwrap();
        let resp = router(h.state.clone()).oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = body_text(resp).await;
        assert!(body.contains("not a JSON object"), "{body}");
    }
}
