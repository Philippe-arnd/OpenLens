//! Every step, a view of Acquisition (#1358): only when it is asked for.

use super::*;

#[tokio::test]
async fn every_step_is_a_view_of_acquisition() {
    let h = harness();
    let at = (chrono::Utc::now() - chrono::Duration::days(3)).to_rfc3339();
    let event = |who: &str, name: &str| {
        serde_json::json!({
            "event": name, "distinct_id": who, "timestamp": at,
            "properties": { "$pathname": "/", "$channel": "search", "$referrer": "https://google.com/" },
        })
    };
    let events: Vec<_> = ["ann", "bob"]
        .into_iter()
        .flat_map(|who| [event(who, "$identify"), event(who, "$pageview")])
        .collect();
    let body = serde_json::json!({ "key": h.key, "batch": events }).to_string();
    let (status, v) = post(&h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    openlens_server::flush_now(&h.state).unwrap();
    let cookie = login_cookie(&h).await;
    let page = |query: &'static str| {
        let (h, cookie) = (&h, &cookie);
        async move {
            let uri = format!("/p/default/acquisition{query}");
            let r = get(h, &uri, Some(cookie), false).await;
            assert_eq!(r.status(), StatusCode::OK, "{query}");
            body_text(r).await
        }
    };
    let plain = page("").await;
    assert!(!plain.contains("id=\"life-h\""), "{plain}");
    // The data are three days old: the page says the days it counted.
    let steps = page("?view=lifecycle").await;
    assert!(
        steps.contains("id=\"life-h\"") && steps.contains("signed up in the last 3 days"),
        "{steps}"
    );
    // An app without a visitor or a payment has no such step.
    assert!(!steps.contains("of them paid"), "{steps}");
    let split = page("?view=lifecycle&by=channel").await;
    assert!(split.contains("Signed up before, active") && !split.contains(" style="));
    // An unknown split is no split.
    assert!(
        page("?view=lifecycle&by=mood")
            .await
            .contains("Choose a split")
    );
}
