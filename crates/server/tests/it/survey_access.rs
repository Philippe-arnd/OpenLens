//! Survey answers follow the access rule of the other texts (D-116).

use super::environments::api;
use super::*;

const WROTE: &str = "the export is hidden behind three menus";

#[tokio::test]
async fn survey_answers_follow_the_access_rule_of_the_other_texts() {
    let h = harness();
    let map = "churn_event: cancelled\nfeatures:\n  - key: export\n    name: Export\n    entry: { routes: ['/export'] }\n";
    h.state.meta.save_feature_map("default", map).unwrap();
    let survey = serde_json::json!({"key": "why", "question": "Why?", "kind": "text",
        "trigger": "cancelled", "enabled": true, "sample": 100});
    let uri = "/api/projects/default/surveys/why";
    let (status, v) = api(&h, "PUT", uri, Some(survey)).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let batch = serde_json::json!({"key": h.key, "batch": [
        {"event": "$pageview", "distinct_id": "u1", "properties": {"$pathname": "/export"}},
        {"event": "$survey", "distinct_id": "u1", "properties": {"$survey": "why", "$answer": WROTE}},
    ]});
    let (status, _) = post(&h, "/capture", batch.to_string().into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();

    let admin = login_cookie(&h).await;
    let viewer = invite(
        &h,
        serde_json::json!({"email": format!("vic{}example.test", '@'), "role": "viewer", "projects": ["default"]}),
    )
    .await;
    for uri in ["/p/default/surveys", "/p/default/churn"] {
        for (cookie, reads) in [(&admin, true), (&viewer, false)] {
            let r = get(&h, uri, Some(cookie), false).await;
            assert_eq!(r.status(), StatusCode::OK, "{uri}");
            let html = body_text(r).await;
            assert_eq!(html.contains(WROTE), reads, "{uri}");
            let answered = html.contains("1 answers") || html.contains("only admins read them");
            assert!(reads || answered, "{uri}: that somebody wrote is said");
        }
    }
    let (_, v) = api(&h, "GET", "/api/projects/default/surveys", None).await;
    assert_eq!(v["results"][0]["latest_text"][0], WROTE);
}
