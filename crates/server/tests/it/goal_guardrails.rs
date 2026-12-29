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
