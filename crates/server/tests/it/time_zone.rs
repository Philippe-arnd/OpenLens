//! Times and days in the reader's browser zone (#858, D-137).

use super::*;

/// #858: the same stored event lands on the reader's own day. 23:30 UTC
/// three days ago is already the next day at UTC+14 (Pacific/Kiritimati):
/// the browser's `tz` cookie moves it across midnight, UTC does not.
#[tokio::test]
async fn an_event_lands_on_the_readers_own_day() {
    let h = harness();
    let at = (chrono::Utc::now() - chrono::Duration::days(3))
        .date_naive()
        .and_hms_opt(23, 30, 0)
        .unwrap()
        .and_utc();
    let body = serde_json::json!({"key": h.key, "batch": [
        {"event": "$pageview", "distinct_id": "u1", "timestamp": at.to_rfc3339(),
         "properties": {"$pathname": "/"}}
    ]});
    post(&h, "/capture", body.to_string().into_bytes(), false).await;
    openlens_server::flush_now(&h.state).unwrap();
    let cookie = login_cookie(&h).await;
    let read = |zone: &'static str| {
        let cookie = format!("{cookie}; tz={zone}");
        let h = &h;
        async move {
            let page = get(h, "/p/default/events", Some(&cookie), false).await;
            let body = axum::body::to_bytes(page.into_body(), 1 << 22)
                .await
                .unwrap();
            String::from_utf8_lossy(&body).into_owned()
        }
    };
    // The events list groups rows under their day (`<time datetime=day>`).
    let day = |z: chrono_tz::Tz| {
        let d = at.with_timezone(&z).format("%Y-%m-%d").to_string();
        (format!("datetime=\"{d}\""), d)
    };
    let (utc, utc_day) = day(chrono_tz::UTC);
    let (far, far_day) = day(chrono_tz::Pacific::Kiritimati);
    assert!(far_day > utc_day, "{far_day} is after {utc_day}");
    let in_utc = read("UTC").await;
    let in_far = read("Pacific/Kiritimati").await;
    assert!(in_utc.contains(&utc) && !in_utc.contains(&far), "{in_utc}");
    assert!(in_far.contains(&far) && !in_far.contains(&utc), "{in_far}");
}

/// #858 part 2: what has no reader counts days in UTC. A zone stored on
/// the project before D-137 is not read any more: the API's board puts an
/// event at 23:30 UTC on its UTC day, though the project was at UTC+14.
#[tokio::test]
async fn the_api_counts_days_in_utc_whatever_zone_the_project_had() {
    let h = harness();
    assert!(
        h.state
            .meta
            .set_project_timezone("default", "Pacific/Kiritimati")
            .unwrap()
    );
    let at = (chrono::Utc::now() - chrono::Duration::days(3))
        .date_naive()
        .and_hms_opt(23, 30, 0)
        .unwrap()
        .and_utc();
    let ts = at.to_rfc3339();
    let body = serde_json::json!({"key": h.key, "batch": [
        {"event": "$identify", "distinct_id": "u1", "timestamp": ts,
         "properties": {"$role": "owner"}},
        {"event": "$pageview", "distinct_id": "u1", "timestamp": ts,
         "properties": {"$pathname": "/"}}
    ]});
    post(&h, "/capture", body.to_string().into_bytes(), false).await;
    openlens_server::flush_now(&h.state).unwrap();
    let r = router(h.state.clone())
        .oneshot(
            Request::get("/api/projects/default/board")
                .header("authorization", "Bearer adm_test")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let v: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    let days: Vec<String> = v["dau_series"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|d| d[0].as_str().map(str::to_owned))
        .collect();
    let utc_day = at.date_naive().to_string();
    let far_day = at
        .with_timezone(&chrono_tz::Pacific::Kiritimati)
        .date_naive()
        .to_string();
    assert!(far_day > utc_day, "{far_day} is after {utc_day}");
    assert!(
        days.contains(&utc_day) && !days.contains(&far_day),
        "{days:?}"
    );
}

/// Projects own no time zone (D-137, #858), and since 0.13.0 (#947) the
/// API no longer speaks of one: a `timezone` sent by an older client is
/// ignored like any unknown field, and no answer carries `timezone` or a
/// `deprecated` note. It used to be stored and checked (D-017).
#[tokio::test]
async fn a_project_time_zone_is_no_longer_part_of_the_api() {
    let h = harness();
    let send = |method: &'static str, path: &'static str, body: &'static str| {
        router(h.state.clone()).oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header("authorization", "Bearer adm_test")
                .header("content-type", "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
    };
    let json = |r: axum::response::Response| async move {
        serde_json::from_str::<serde_json::Value>(&body_text(r).await).unwrap()
    };
    let projects = || {
        let state = h.state.clone();
        async move {
            json(
                router(state)
                    .oneshot(
                        Request::get("/api/projects")
                            .header("authorization", "Bearer adm_test")
                            .body(Body::empty())
                            .unwrap(),
                    )
                    .await
                    .unwrap(),
            )
            .await
        }
    };
    let before = projects().await;
    assert!(
        before["projects"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p.get("timezone").is_none()),
        "{before}"
    );
    // Created with a zone, even one that is not a zone: no error, and the
    // answer says nothing of it.
    for (body, id) in [
        (
            r#"{"name":"Paris app","timezone":"Europe/Paris"}"#,
            "paris-app",
        ),
        (r#"{"name":"Odd app","timezone":"Mars/Olympus"}"#, "odd-app"),
    ] {
        let created = send("POST", "/api/projects", body).await.unwrap();
        assert_eq!(created.status(), StatusCode::CREATED, "{body}");
        let v = json(created).await;
        assert_eq!(v["id"], id);
        assert!(v.get("timezone").is_none(), "{v}");
        assert!(v.get("deprecated").is_none(), "{v}");
    }
    // PATCH with only a zone has nothing to change, and changes nothing.
    let zone_only = send(
        "PATCH",
        "/api/projects/default",
        r#"{"timezone":"America/New_York"}"#,
    )
    .await
    .unwrap();
    assert_eq!(zone_only.status(), StatusCode::BAD_REQUEST);
    let after = projects().await;
    let default = |v: &serde_json::Value| {
        v["projects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == "default")
            .cloned()
            .unwrap()
    };
    assert_eq!(default(&after), default(&before));
    let nothing = send("PATCH", "/api/projects/default", "{}").await.unwrap();
    assert_eq!(nothing.status(), StatusCode::BAD_REQUEST);
}

/// The timeline puts an alert on the reader's own day, as it does a
/// release: it was on its UTC day for everybody. The API stays in UTC.
#[tokio::test]
async fn the_timeline_counts_days_in_the_readers_zone() {
    let h = harness();
    let at = (chrono::Utc::now() - chrono::Duration::days(3))
        .date_naive()
        .and_hms_opt(23, 30, 0)
        .unwrap()
        .and_utc();
    let meta = &h.state.meta;
    let id = meta.start_incident("default", "down", at.timestamp(), "HTTP 502");
    assert!(id.unwrap() > 0);
    let cookie = login_cookie(&h).await;
    let day = |z: chrono_tz::Tz| at.with_timezone(&z).format("%Y-%m-%d").to_string();
    let utc = day(chrono_tz::UTC);
    let far = day(chrono_tz::Pacific::Kiritimati);
    for (zone, on, off) in [("UTC", &utc, &far), ("Pacific/Kiritimati", &far, &utc)] {
        let cookie = format!("{cookie}; tz={zone}");
        let page = get(&h, "/p/default/timeline", Some(&cookie), false).await;
        let page = body_text(page).await;
        assert!(
            page.contains(&format!("datetime=\"{on}\"")),
            "{zone}: {page}"
        );
        assert!(!page.contains(&format!("datetime=\"{off}\"")), "{zone}");
    }
    let uri = "/api/projects/default/timeline";
    let (s, v) = crate::team::api_as(&h, "GET", uri, "adm_test", "").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["timeline"][0]["day"], utc.as_str(), "{v}");
}

/// The API lists the releases and the rollback, each entry with what it is
/// about, its page and its end (#1380).
#[tokio::test]
async fn the_timeline_of_the_api_has_the_releases_and_the_rollback() {
    let h = harness();
    let now = chrono::Utc::now();
    let day = |ago: i64| (now - chrono::Duration::days(ago)).format("%Y-%m-%d");
    // v2 replaces v1 six days ago, and v1 takes over again four days ago.
    let mut batch = Vec::new();
    for (ago, release) in [(8, "v1"), (6, "v2"), (5, "v2"), (4, "v1"), (3, "v1")] {
        for user in 0..3 {
            batch.push(serde_json::json!({
                "event": "$pageview", "distinct_id": format!("u{user}"),
                "timestamp": (now - chrono::Duration::days(ago)).to_rfc3339(),
                "properties": {"$pathname": "/", "$release": release},
            }));
        }
    }
    let body = serde_json::json!({"key": h.key, "batch": batch});
    post(&h, "/capture", body.to_string().into_bytes(), false).await;
    openlens_server::flush_now(&h.state).unwrap();
    let meta = &h.state.meta;
    let started = (now - chrono::Duration::days(2)).timestamp();
    let id = meta.start_incident("default", "down", started, "HTTP 502");
    assert!(id.unwrap() > 0);

    let uri = "/api/projects/default/timeline";
    let (s, v) = crate::team::api_as(&h, "GET", uri, "adm_test", "").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["releases_unread"], false);
    let all = v["timeline"].as_array().unwrap();
    let of = |what: &str| -> Vec<&serde_json::Value> {
        all.iter().filter(|m| m["what"] == what).collect()
    };
    let releases = of("release");
    assert_eq!(releases.len(), 2, "{v}");
    assert_eq!(releases[0]["text"], "Release v2 first seen");
    assert_eq!(releases[0]["kind"], "release");
    assert_eq!(releases[0]["day"], day(6).to_string());
    assert_eq!(releases[0]["link"], "/p/default/releases#release-v2");
    let back = of("rollback");
    assert_eq!(back.len(), 1, "{v}");
    assert_eq!(back[0]["text"], "Release v2 rolled back to v1");
    assert_eq!(back[0]["day"], day(4).to_string());
    let down = of("alert");
    assert_eq!(down[0]["open"], true, "{v}");
    assert!(down[0].get("ends").is_none());
    assert_eq!(down[0]["link"], "/p/default/uptime");
}
