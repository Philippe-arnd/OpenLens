//! The guardrails of the goal form (#272).

use super::*;

/// A limit that is not a number is refused: it was taken for no limit, and
/// the goal watched the suggested one without a word (#1277).
#[tokio::test]
async fn a_guardrail_limit_that_is_not_a_number_is_refused() {
    let h = harness();
    let (s, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    let deadline = (chrono::Utc::now() + chrono::Duration::days(60)).format("%Y-%m-%d");
    let goal = format!("kpi=bounce_rate&target=10&deadline={deadline}&guard1=avg_secs");
    let stored = || {
        let kept = h.state.meta.project_setting("default", "goals").unwrap();
        kept.map_or(serde_json::Value::Null, |j| {
            serde_json::from_str(&j).unwrap()
        })
    };
    for typed in ["1%2C5", "two", "inf"] {
        let form = format!("{goal}&guard1_limit={typed}");
        let (s, html) = post_form_body(&h, "/p/default/goals", &owner, &form).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{typed}");
        assert!(html.contains("is a number, such as"), "{html}");
        assert!(stored().is_null(), "{typed}: nothing is set");
    }
    // So is a number of releases: the date was taken instead.
    for typed in ["three", "2.5", "-1"] {
        let form = format!("{goal}&releases={typed}");
        let (s, html) = post_form_body(&h, "/p/default/goals", &owner, &form).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{typed}");
        assert!(html.contains("is a whole number, such as"), "{html}");
        assert!(stored().is_null(), "{typed}: nothing is set");
    }
    let form = format!("{goal}&guard1_limit=1000");
    let s = post_form(&h, "/p/default/goals", &owner, &form).await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let goals = stored();
    assert_eq!(goals[0]["guardrails"][0]["kpi"], "avg_secs");
    assert_eq!(goals[0]["guardrails"][0]["limit"], 1000.0);
}

/// A goal changes over the API and stays the same one (D-380); the log keeps
/// the old and the new values, and a token that only reads changes nothing.
#[tokio::test]
async fn a_goal_is_changed_over_the_api() {
    let h = harness();
    let day = |ahead| {
        (chrono::Utc::now() + chrono::Duration::days(ahead))
            .format("%Y-%m-%d")
            .to_string()
    };
    let goal = serde_json::json!([{
        "id": "g1", "kpi": "bounce_rate", "target": 0.2, "up": false, "deadline": day(30),
        "owner": "", "baseline": 0.4, "created": day(-5),
    }]);
    h.state
        .meta
        .set_project_setting("default", "goals", &goal.to_string())
        .unwrap();
    let uri = "/api/projects/default/goals/g1";
    let to = |target: f64| serde_json::json!({"target": target, "owner": "The web team"});
    let (_, read) = h
        .state
        .meta
        .create_api_token("read", None, "agent", openlens_meta::OWNER)
        .unwrap();
    let (s, _) = alert_rules::call(&h, "PATCH", uri, &read, to(0.1)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = alert_rules::call(&h, "PATCH", uri, "adm_test", to(1.5)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    let (s, v) = alert_rules::call(&h, "PATCH", uri, "adm_test", to(0.1)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["goal"]["id"], "g1");
    assert_eq!(v["goal"]["target"], 0.1);
    assert_eq!(v["goal"]["deadline"], day(30));
    let log = h
        .state
        .meta
        .project_audit_of("default", 0, &["goal.change"])
        .unwrap();
    assert_eq!(log.len(), 1, "a refused change is not one");
    assert_eq!(log[0].4, "g1: target 0.2 → 0.1; another owner");
    // Once its time is over, it stays on the page and does not change.
    let mut kept = goal;
    kept[0]["ended"] = serde_json::json!({"day": day(-1), "value": 0.3, "reached": false});
    h.state
        .meta
        .set_project_setting("default", "goals", &kept.to_string())
        .unwrap();
    let (s, v) = alert_rules::call(&h, "PATCH", uri, "adm_test", to(0.5)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    let list = "/api/projects/default/goals";
    let (_, v) = alert_rules::call(&h, "GET", list, &read, serde_json::json!({})).await;
    assert_eq!(v["goals"].as_array().map(Vec::len), Some(0), "{v}");
    assert_eq!(v["past_goals"][0]["value"], 0.3);
    assert_eq!(v["past_goals"][0]["status"], "missed");
    let owner = login_cookie(&h).await;
    let page = body_text(get(&h, "/p/default/goals", Some(&owner), false).await).await;
    assert!(page.contains("Past goals"), "{page}");
    assert!(page.contains("The value is the one of that day."), "{page}");
}
