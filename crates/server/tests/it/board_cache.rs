//! The board cache: a board page is computed once and again only on new
//! data. Moved out of access.rs as is (file limit).

use super::*;

#[tokio::test]
async fn the_board_is_computed_once_and_follows_new_data() {
    let h = harness();
    let batch = serde_json::json!({"key": h.key, "batch": [
        {"event": "$pageview", "distinct_id": "u1", "properties": {"$pathname": "/"}}
    ]});
    let (status, _) = post(&h, "/capture", batch.to_string().into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let boards = h.state.boards.clone();
    let before = boards.computed();
    let uri = "/api/projects/default/board";
    let (a, b, c, d) = tokio::join!(
        get(&h, uri, None, true),
        get(&h, uri, None, true),
        get(&h, uri, None, true),
        get(&h, uri, None, true)
    );
    for r in [a, b, c, d] {
        assert_eq!(r.status(), StatusCode::OK);
    }
    assert_eq!(
        boards.computed(),
        before + 1,
        "concurrent calls share one computation"
    );
    let again = get(&h, "/api/projects/default/board", None, true).await;
    assert_eq!(again.status(), StatusCode::OK);
    assert_eq!(
        boards.computed(),
        before + 1,
        "a second call is served from the cache"
    );
    // New data: the next call is still answered at once, and the board is
    // recomputed behind it.
    let (status, _) = post(&h, "/capture", batch.to_string().into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let r = get(&h, "/api/projects/default/board", None, true).await;
    assert_eq!(r.status(), StatusCode::OK);
    // Up to a minute, as below: the recompute runs in the background, and
    // a board that was slow to compute rests before it (D-264).
    for _ in 0..1200 {
        if boards.computed() > before + 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        boards.computed() > before + 1,
        "new data triggers a recomputation"
    );
}

/// The board page as the `scale` job loads it (D-071): `GET /p/default`,
/// whose window is the last 28 days (D-373), twice with the same
/// session. The second load computes nothing; new data computes it again.
#[tokio::test]
async fn the_release_window_board_page_is_computed_once() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let batch = serde_json::json!({"key": h.key, "batch": [
        {"event": "$pageview", "distinct_id": "u1", "properties": {"$pathname": "/", "$release": "1.0.0"}}
    ]});
    let (status, _) = post(&h, "/capture", batch.to_string().into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let boards = h.state.boards.clone();
    let before = boards.computed();
    let cold = get(&h, "/p/default", Some(&owner), false).await;
    assert_eq!(cold.status(), StatusCode::OK);
    let cold = body_text(cold).await;
    // "Can't show that": the page of a board that failed.
    assert!(!cold.contains("t show that"), "the board was computed");
    assert_eq!(boards.computed(), before + 1, "the cold page computes it");
    let warm = get(&h, "/p/default", Some(&owner), false).await;
    assert_eq!(warm.status(), StatusCode::OK);
    let _ = body_text(warm).await;
    assert_eq!(
        boards.computed(),
        before + 1,
        "the second page is served from the cache"
    );
    // A real data change still invalidates it (recomputed behind a stale
    // page, up to a minute on a loaded runner).
    let (status, _) = post(&h, "/capture", batch.to_string().into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let _ = body_text(get(&h, "/p/default", Some(&owner), false).await).await;
    for _ in 0..1200 {
        if boards.computed() > before + 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(boards.computed() > before + 1, "new data recomputes it");
}

/// The Revenue page loaded twice with no new data is answered from the cache
/// of the boards (#480): the revenue used to be queried again on every load,
/// which made a cached page as slow as a cold one.
#[tokio::test]
async fn a_cached_revenue_page_runs_no_query_again() {
    let h = harness();
    let owner = login_cookie(&h).await;
    h.state
        .meta
        .save_feature_map(
            "default",
            "features:\n  - key: checkout\n    name: Checkout\n    success: order_paid\n    entry: { routes: ['/checkout'] }\n",
        )
        .unwrap();
    let paid = |who: &str| {
        serde_json::json!({"key": h.key, "batch": [
            {"event": "order_paid", "distinct_id": who, "properties": {"revenue": 10, "currency": "EUR"}}
        ]})
        .to_string()
        .into_bytes()
    };
    let (status, _) = post(&h, "/capture", paid("u1"), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let first = body_text(get(&h, "/p/default/revenue", Some(&owner), false).await).await;
    assert!(first.contains("10.00 EUR"), "one order of 10");
    let computed = h.state.boards.computed();

    // Rows written behind the cache's back (no generation bump): a page
    // that queries nothing again cannot see them.
    let (status, _) = post(&h, "/capture", paid("u2"), false).await;
    assert_eq!(status, StatusCode::OK);
    h.state.writer.lock().unwrap().flush().unwrap();
    let second = body_text(get(&h, "/p/default/revenue", Some(&owner), false).await).await;
    assert_eq!(h.state.boards.computed(), computed, "the board is cached");
    assert!(
        second.contains("10.00 EUR") && !second.contains("20.00 EUR"),
        "the revenue comes from the cache too"
    );

    // New data: board and revenue follow it together.
    h.state.boards.bump("default");
    let _stale = get(&h, "/p/default/revenue", Some(&owner), false).await;
    // Up to a minute: the recompute runs in the background, slow on a loaded runner.
    for _ in 0..1200 {
        if h.state.boards.computed() > computed {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let after = body_text(get(&h, "/p/default/revenue", Some(&owner), false).await).await;
    assert!(after.contains("20.00 EUR"), "the revenue follows new data");
}

/// The date of the first payment is kept by the board itself (#1356): nobody
/// has to open the Revenue page.
#[tokio::test]
async fn a_board_keeps_the_date_of_the_first_payment() {
    let h = harness();
    let owner = login_cookie(&h).await;
    h.state
        .meta
        .save_feature_map(
            "default",
            "features:\n  - key: checkout\n    name: Checkout\n    success: order_paid\n    entry: { routes: ['/checkout'] }\n",
        )
        .unwrap();
    let send = async |env: &str| {
        let body = serde_json::json!({"key": h.key, "batch": [
            {"event": "order_paid", "distinct_id": "u1",
             "properties": {"revenue": 10, "currency": "EUR", "$environment": env}}
        ]});
        let (status, _) = post(&h, "/capture", body.to_string().into_bytes(), false).await;
        assert_eq!(status, StatusCode::OK);
        openlens_server::flush_now(&h.state).unwrap();
    };
    let first = || h.state.meta.first_payment("default").unwrap();
    // A payment of a test environment is not one.
    send("staging").await;
    let _ = body_text(get(&h, "/p/default?env=staging", Some(&owner), false).await).await;
    assert_eq!(first(), None);

    let before = chrono::Utc::now() - chrono::Duration::minutes(1);
    send("production").await;
    // A board that is out of date is made again in the background.
    for _ in 0..1200 {
        let _ = body_text(get(&h, "/p/default", Some(&owner), false).await).await;
        if first().is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(first().is_some_and(|at| at > before), "{:?}", first());
}

/// The time of the last event is on Uptime alone (#1317): read on every
/// Home, it cost a cached page a query over the day's events.
#[tokio::test]
async fn the_last_event_is_on_uptime_and_not_on_home() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let seen = |at: chrono::DateTime<chrono::Utc>| {
        serde_json::json!({"key": h.key, "batch": [
            {"event": "$pageview", "distinct_id": "u1", "timestamp": at.to_rfc3339(),
             "properties": {"$pathname": "/"}}
        ]})
        .to_string()
        .into_bytes()
    };
    let now = chrono::Utc::now();
    let old = seen(now - chrono::Duration::hours(3));
    let (status, _) = post(&h, "/capture", old, false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let page = async |uri| body_text(get(&h, uri, Some(&owner), false).await).await;
    assert!(!page("/p/default").await.contains("ast event"));
    let uptime = page("/p/default/uptime").await;
    assert!(uptime.contains("Last event received: "), "{uptime}");
}

/// D-373: the default period ends yesterday, so new events of today read its
/// days no more. A day of it that is written is read again.
#[tokio::test]
async fn the_default_period_is_read_once_a_day() {
    let h = harness();
    let seen = async |who: &str, days: i64| {
        let at = chrono::Utc::now() - chrono::Duration::days(days);
        let batch = serde_json::json!({"key": h.key, "batch": [
            {"event": "$pageview", "distinct_id": who, "timestamp": at.to_rfc3339(),
             "properties": {"$pathname": "/"}}
        ]});
        let (status, _) = post(&h, "/capture", batch.to_string().into_bytes(), false).await;
        assert_eq!(status, StatusCode::OK);
        // Behind the cache's back: it is told below which days changed.
        h.state.writer.lock().unwrap().flush().unwrap();
    };
    let board = async || {
        let computed = h.state.boards.computed();
        h.state.boards.bump("default");
        let uri = "/api/projects/default/board";
        let _stale = body_text(get(&h, uri, None, true).await).await;
        // Up to a minute: the recompute runs in the background.
        for _ in 0..1200 {
            if h.state.boards.computed() > computed {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let b = body_text(get(&h, uri, None, true).await).await;
        let b: serde_json::Value = serde_json::from_str(&b).unwrap();
        let of = |v: &serde_json::Value| v["users"].as_i64().unwrap();
        (of(&b["window"]["current"]), of(&b["today"]))
    };
    seen("u1", 3).await;
    assert_eq!(board().await, (1, 0));
    assert_eq!(h.state.boards.closed().len(), 1, "its days are kept");

    seen("u2", 2).await;
    seen("u3", 0).await;
    assert_eq!(board().await, (1, 1), "only today is read");

    let day = (chrono::Utc::now() - chrono::Duration::days(2)).date_naive();
    h.state.boards.closed().days_changed("default", [day]);
    assert_eq!(board().await, (2, 1));
}

/// The parts of a board that its page does not show and the API gives.
pub(crate) fn assert_whole(board: &serde_json::Value) {
    for part in [
        "vitals_why",
        "retention",
        "task_times",
        "role_features",
        "releases",
        "readiness",
        "journeys",
        "funnels",
    ] {
        let there = board.get(part).is_some_and(|v| !v.is_null());
        assert!(there, "no {part}: {board}");
    }
    assert!(board["users"]["resurrected"].is_i64(), "{board}");
}

/// The API gives the whole board (#1198), also when the page has just had
/// it computed without the parts it does not show.
#[tokio::test]
async fn the_api_gives_the_parts_that_the_board_page_leaves_out() {
    let h = harness();
    let owner = login_cookie(&h).await;
    // With a session: the releases table counts sessions.
    let batch = serde_json::json!({"key": h.key, "batch": [
        {"event": "$pageview", "distinct_id": "u1", "session_id": "s1",
         "properties": {"$pathname": "/", "$release": "1.4.2"}}
    ]});
    let (status, _) = post(&h, "/capture", batch.to_string().into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let page = get(&h, "/p/default", Some(&owner), false).await;
    assert_eq!(page.status(), StatusCode::OK);
    let _ = body_text(page).await;
    let before = h.state.boards.computed();
    let r = get(&h, "/api/projects/default/board", None, true).await;
    assert_eq!(r.status(), StatusCode::OK);
    let board: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    assert_whole(&board);
    assert_eq!(board["releases"][0]["release"], "1.4.2", "{board}");
    assert_eq!(
        h.state.boards.computed(),
        before,
        "the board is the kept one"
    );
}

/// The pages that need only the filter bar's options read them alone: each
/// used to compute a whole board for them. The bar still offers the
/// releases seen, and not a hidden environment.
#[tokio::test]
async fn a_report_page_computes_no_board_for_its_filter_bar() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let batch = serde_json::json!({"key": h.key, "batch": [
        {"event": "$pageview", "distinct_id": "u1",
         "properties": {"$pathname": "/", "$release": "1.4.2", "$environment": "production"}},
        {"event": "$pageview", "distinct_id": "u2",
         "properties": {"$pathname": "/", "$environment": "qa"}}
    ]});
    let (status, _) = post(&h, "/capture", batch.to_string().into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let open = async |page: &str| {
        let r = get(&h, &format!("/p/default/{page}"), Some(&owner), false).await;
        assert_eq!(r.status(), StatusCode::OK, "{page}");
        body_text(r).await
    };
    let qa = r#"<option value="qa""#;
    assert!(open("forms").await.contains(qa), "offered until hidden");
    let (status, v) = super::environments::api(
        &h,
        "PATCH",
        "/api/projects/default",
        Some(serde_json::json!({ "hide_environment": "qa" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{v}");

    let before = h.state.boards.computed();
    for page in [
        "breakdown",
        "forms",
        "churn",
        "retention",
        "flows",
        "flows?to=success",
        // These two show blocks of the board of Home (#1317).
        "acquisition",
        "audience",
    ] {
        let html = open(page).await;
        assert!(!html.contains("t show that"), "{page} was computed");
        // A page that is not ready at once has its bar too, whose lists come
        // with the content (D-371).
        assert!(html.contains(r#"<option value="1.4.2""#), "{page}: {html}");
        assert!(!html.contains(qa), "{page} offers a hidden environment");
        // The board of Home, computed once for both, and none for the bar.
        let of_home = u64::from(matches!(page, "acquisition" | "audience"));
        let computed = h.state.boards.computed() - before;
        assert!(
            computed <= of_home,
            "{page} computed a board for its filter bar: {computed}"
        );
    }
}
