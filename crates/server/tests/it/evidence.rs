//! The evidence reads over REST and MCP (#1095, #1096, #1100): a read token gets the
//! numbers, a bad question is refused with why, and no person is named.

use super::agent_views::over_mcp;
use super::*;

const DAY: i64 = 24 * 60;

/// `n` one-page sessions `mins` ago, one in `every` with an error.
fn sessions(name: &str, n: i64, mins: i64, every: i64) -> Vec<serde_json::Value> {
    let at = (chrono::Utc::now() - chrono::Duration::minutes(mins)).to_rfc3339();
    let one = |event: &str, i: i64| {
        serde_json::json!({"event": event, "distinct_id": format!("person-{name}-{i}"),
            "session_id": format!("s-{name}-{i}"), "timestamp": at,
            "properties": {"$pathname": "/"}})
    };
    (0..n)
        .flat_map(|i| {
            let mut v = vec![one("$pageview", i)];
            if i % every == 0 {
                v.push(one("$error", i));
            }
            v
        })
        .collect()
}

async fn seeded() -> (Harness, String) {
    let h = harness();
    let mut events = sessions("old", 60, 5 * DAY, 20);
    events.extend(sessions("new", 60, DAY, 2));
    let body = serde_json::json!({ "key": h.key, "batch": events }).to_string();
    let (status, _) = post(&h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let (_, token) = h
        .state
        .meta
        .create_api_token("read", None, "agent", openlens_meta::OWNER)
        .unwrap();
    (h, token)
}

fn day(days_ago: i64) -> String {
    (chrono::Utc::now() - chrono::Duration::days(days_ago))
        .format("%Y-%m-%d")
        .to_string()
}

async fn read(h: &Harness, tail: &str) -> (StatusCode, serde_json::Value) {
    let r = get(
        h,
        &format!("/api/projects/default/evidence/{tail}"),
        None,
        true,
    )
    .await;
    let status = r.status();
    let v = serde_json::from_str(&body_text(r).await).unwrap_or_default();
    (status, v)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_comparison_answers_numbers_on_rest_and_mcp_alike() {
    let (h, token) = seeded().await;
    let from = day(2);
    let (status, v) = read(&h, &format!("compare?measure=errors&from={from}")).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["before"]["count"], 3, "{v}");
    assert_eq!(v["after"]["count"], 30, "{v}");
    assert_eq!(v["read"]["excludes_zero"], true, "{v}");
    assert!(!v.to_string().contains("person-"), "counts only: {v}");
    let mcp = over_mcp(
        &h,
        &token,
        "evidence_compare",
        serde_json::json!({"measure": "errors", "from": from, "effect": 0.05}),
    )
    .await;
    assert_eq!(mcp, v);

    for bad in [
        "compare?measure=happiness&from=2026-01-01".to_owned(),
        "compare?measure=errors".to_owned(),
        "compare?measure=errors&from=yesterday".to_owned(),
        format!("compare?measure=errors&from={from}&false_alarm=0"),
        format!("compare?measure=errors&from={from}&release=a&flag=b"),
        format!("compare?measure=errors&from={from}&feature=ghost"),
        "compare?measure=errors&from=2019-01-01&to=2019-02-01".to_owned(),
    ] {
        let (status, v) = read(&h, &bad).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}: {v}");
        assert!(v["message"].is_string(), "{bad}: {v}");
    }
}

/// With somebody measured anonymously (#1234), the `people` of a comparison
/// and of the traffic behind a test are a sum of days. The note says so, and
/// not that they are the average of the days, as on the board.
#[tokio::test(flavor = "multi_thread")]
async fn a_comparison_says_that_its_people_count_once_a_day() {
    let (h, _) = seeded().await;
    let seen = serde_json::json!({"event": "$pageview", "distinct_id": "$cookieless_user",
        "session_id": "$cookieless", "properties": {"$pathname": "/"}});
    let body = serde_json::json!({ "key": h.key, "batch": [seen] }).to_string();
    let (status, _) = post(&h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let from = day(2);
    for tail in [
        format!("compare?measure=errors&from={from}"),
        "budget?measure=errors".to_owned(),
    ] {
        let (status, v) = read(&h, &tail).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        let note = v["population"]["note"].as_str().unwrap();
        assert!(note.contains("as another person every day"), "{note}");
        assert!(!note.contains("average"), "{note}");
    }
    let (_, chart) = read(&h, "chart?measure=active_users&period_days=1&baseline=4").await;
    let note = chart["population"]["note"].as_str().unwrap();
    assert!(note.contains("the average of its days"), "{note}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chart_takes_the_apps_rhythm_when_no_period_is_given() {
    let (h, token) = seeded().await;
    let args = "chart?measure=active_users&period_days=1&baseline=4";
    let (status, v) = read(&h, args).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["chart"], "individuals", "{v}");
    assert_eq!(v["rules"]["run"], 8, "{v}");
    let mcp = over_mcp(
        &h,
        &token,
        "evidence_chart",
        serde_json::json!({"measure": "active_users", "period_days": 1, "baseline": 4}),
    )
    .await;
    assert_eq!(mcp, v);
    // Too young for a rhythm: weeks, and no limits yet, with why.
    let (status, v) = read(&h, "chart?measure=errors").await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["period_days"], 7, "{v}");
    assert!(v["centre"].is_null() && v["why"].is_string(), "{v}");
    for bad in [
        "chart?measure=happiness",
        "chart?measure=errors&period_days=90",
        "chart?measure=errors&run=1",
        "chart?measure=errors&sigmas=0",
        "chart?measure=errors&baseline=2",
    ] {
        let (status, v) = read(&h, bad).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}: {v}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_budget_lists_the_ways_with_their_cost() {
    let (h, token) = seeded().await;
    let (status, v) = read(&h, "budget?measure=errors&effect=0.3&days=60").await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(v["ways"].as_array().unwrap().len() >= 3, "{v}");
    assert!(
        v["summary"].is_string() && v["traffic"]["people"] == 120,
        "{v}"
    );
    let mcp = over_mcp(
        &h,
        &token,
        "evidence_budget",
        serde_json::json!({"measure": "errors", "effect": 0.3, "days": 60}),
    )
    .await;
    assert_eq!(mcp, v);
    for bad in [
        "budget?measure=active_users",
        "budget?measure=errors&days=0",
        "budget?measure=errors&days=9000",
        "budget?measure=errors&power=1",
        "budget?measure=task_completion",
    ] {
        let (status, v) = read(&h, bad).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}: {v}");
    }
}
