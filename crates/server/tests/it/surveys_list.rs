//! The Surveys page (#1399): its lines and its switches.

use super::environments::api;
use super::lists::send;
use super::*;

const MAP: &str = "features:\n  - key: checkout\n    name: Checkout\n    success: order_paid\n    entry: { routes: ['/checkout'] }\n";

#[tokio::test]
async fn a_survey_names_its_feature_and_its_switch_posts_alone() {
    let h = harness();
    crate::voice::put_map(&h, MAP).await;
    for (key, trigger) in [("pay", "order_paid"), ("other", "report_seen")] {
        let body = serde_json::json!({"key": key, "question": format!("{key}?"), "kind": "rating",
            "trigger": trigger, "enabled": true, "sample": 10});
        let uri = format!("/api/projects/default/surveys/{key}");
        let (status, v) = api(&h, "PUT", &uri, Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{v}");
    }
    let answer = |key: &str, n: i64| serde_json::json!({"$survey": key, "$answer": n});
    send(
        &h,
        &[
            ("$survey", "u1", "s1", 9, answer("pay", 5)),
            ("$survey", "u2", "s2", 8, answer("pay", 4)),
            ("$survey", "u3", "s3", 7, answer("other", 2)),
        ],
    )
    .await;
    let owner = login_cookie(&h).await;
    let uri = "/p/default/surveys";
    let page = body_text(get(&h, uri, Some(&owner), false).await).await;
    assert!(page.contains("After Checkout, 1 person in 10"), "{page}");
    assert!(page.contains("After report_seen, 1 person in 10"));
    assert!(page.contains("“other?”</strong> has the lowest mark: 2.0 of 5, from 1 answer."));
    assert!(page.contains("2 on, 0 off") && !page.contains(" style="));

    // One press turns it off, and keeps how many are asked.
    let one = "/p/default/surveys/pay";
    assert_eq!(post_form(&h, one, &owner, "").await, StatusCode::SEE_OTHER);
    let (_, v) = api(&h, "GET", "/api/projects/default/surveys", None).await;
    let all = v["surveys"].as_array().unwrap();
    let pay = all.iter().find(|s| s["key"] == "pay").unwrap();
    assert_eq!(
        (&pay["enabled"], &pay["sample"]),
        (&false.into(), &10.into())
    );
    let page = body_text(get(&h, uri, Some(&owner), false).await).await;
    assert!(page.contains("1 on, 1 off"), "{page}");

    let viewer = invite(
        &h,
        serde_json::json!({"email": format!("vic{}example.test", '@'), "role": "viewer", "projects": ["default"]}),
    )
    .await;
    let page = body_text(get(&h, uri, Some(&viewer), false).await).await;
    assert!(page.contains("After Checkout") && !page.contains("role=\"switch\""));
    assert_eq!(
        post_form(&h, one, &viewer, "enabled=on").await,
        StatusCode::FORBIDDEN
    );
}
