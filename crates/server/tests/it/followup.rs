//! Follow-up questions (#1131, D-186): a survey with a target reaches the
//! people of its cohort only (not the others, not the team, not who
//! already answered), only an admin signed in switches it on, editing its
//! question switches it off, and erasing a person takes them out at once.

use super::*;
use serde_json::json;

async fn put_map(h: &Harness, yaml: &'static str) {
    let r = router(h.state.clone())
        .oneshot(
            Request::put("/api/projects/default/feature-map")
                .header("authorization", "Bearer adm_test")
                .body(Body::from(yaml))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
}

async fn capture(h: &Harness, events: Vec<serde_json::Value>) {
    let body = json!({ "key": h.key, "batch": events })
        .to_string()
        .into_bytes();
    let (status, _) = post(h, "/capture", body, false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
}

/// A survey saved with the automation token: what the server kept.
async fn put_survey(h: &Harness, body: serde_json::Value) -> serde_json::Value {
    let key = body["key"].as_str().unwrap().to_owned();
    let r = router(h.state.clone())
        .oneshot(
            Request::put(format!("/api/projects/default/surveys/{key}"))
                .header("authorization", "Bearer adm_test")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    serde_json::from_str::<serde_json::Value>(&body_text(r).await).unwrap()["survey"].clone()
}

/// The keys of the surveys `/flags` offers `id`.
async fn offered(h: &Harness, id: &str) -> Vec<String> {
    let r = router(h.state.clone())
        .oneshot(
            Request::get(format!("/flags?key={}&distinct_id={id}", h.key))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    v["surveys"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s["key"].as_str().map(str::to_owned))
        .collect()
}

fn ask(key: &str, target: serde_json::Value) -> serde_json::Value {
    json!({"key": key, "question": "What got in the way?", "kind": "text",
           "trigger": "$pageview", "enabled": true, "sample": 100, "target": target})
}

#[tokio::test]
async fn a_follow_up_question_reaches_its_cohort_only() {
    let h = harness();
    put_map(
        &h,
        "churn_event: cancelled\nfeatures:\n  - key: export\n    name: Export\n    success: export_done\n    entry: { routes: ['/export'] }\n",
    )
    .await;
    let ago = |mins: i64| {
        (chrono::Utc::now() - chrono::Duration::minutes(mins))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    };
    let page = |who: &str, at: String, path: &str| json!({"event": "$pageview", "distinct_id": who, "timestamp": at, "properties": {"$pathname": path}});
    let mut events = vec![
        // Cancelled: two members, one who already answered, one of the team.
        json!({"event": "cancelled", "distinct_id": "left-1"}),
        json!({"event": "cancelled", "distinct_id": "left-2"}),
        json!({"event": "cancelled", "distinct_id": "left-3"}),
        json!({"event": "$survey", "distinct_id": "left-3", "properties": {"$survey": "why-leave", "$answer": "price"}}),
        json!({"event": "$identify", "distinct_id": "staff", "properties": {"$internal": true}}),
        json!({"event": "cancelled", "distinct_id": "staff"}),
        page("stay", ago(1), "/"),
        // Export: one left it two hours ago, one finished, one is at it.
        page("stuck", ago(120), "/export"),
        page("done", ago(120), "/export"),
        json!({"event": "export_done", "distinct_id": "done", "timestamp": ago(118), "properties": {"$pathname": "/export"}}),
        page("busy", ago(1), "/export"),
        // The mood check: the last answer counts.
        json!({"event": "$mood", "distinct_id": "sad", "properties": {"$level": 1}}),
        json!({"event": "$mood", "distinct_id": "better", "timestamp": ago(180), "properties": {"$level": 1}}),
        json!({"event": "$mood", "distinct_id": "better", "properties": {"$level": 3}}),
    ];
    // Acme lost half of its active users: four 40 days ago, two now.
    let days = |d: i64| ago(d * 24 * 60);
    for (i, still) in [(0, true), (1, true), (2, false), (3, false)] {
        let u = format!("acme{i}");
        let props = json!({"$account": "acme", "$pathname": "/"});
        events.push(json!({"event": "$identify", "distinct_id": u, "timestamp": days(40), "properties": props.clone()}));
        events.push(json!({"event": "$pageview", "distinct_id": u, "timestamp": days(40), "properties": props.clone()}));
        if still {
            events.push(json!({"event": "$pageview", "distinct_id": u, "timestamp": days(2), "properties": props.clone()}));
        }
    }
    capture(&h, events).await;

    // A token never switches one on.
    let saved = put_survey(&h, ask("why-leave", json!({"cohort": "churned"}))).await;
    assert_eq!(saved["enabled"], false, "{saved}");
    for (key, target) in [
        (
            "export-stuck",
            json!({"cohort": "abandoned", "feature": "export"}),
        ),
        ("not-great", json!({"cohort": "not_great"})),
        ("acme-users", json!({"cohort": "at_risk", "min_drop": 50})),
    ] {
        put_survey(&h, ask(key, target)).await;
    }
    assert!(offered(&h, "left-1").await.is_empty());

    // The page says whom each asks and how many; a maintainer cannot
    // switch one on.
    let owner = login_cookie(&h).await;
    let html = body_text(get(&h, "/p/default/surveys", Some(&owner), false).await).await;
    assert!(
        html.contains("people who sent the churn event") && html.contains("people now"),
        "{html}"
    );
    let maintainer = invite(
        &h,
        json!({"email": format!("m{}example.org", '@'), "role": "maintainer", "projects": ["default"]}),
    )
    .await;
    let html = body_text(get(&h, "/p/default/surveys", Some(&maintainer), false).await).await;
    assert!(
        html.contains("Only an admin switches a follow-up question on"),
        "{html}"
    );
    let on = "enabled=on&sample=100";
    assert_eq!(
        post_form(&h, "/p/default/surveys/why-leave", &maintainer, on).await,
        StatusCode::FORBIDDEN
    );
    assert!(offered(&h, "left-1").await.is_empty());

    // An admin does; each reaches its cohort only.
    for key in ["why-leave", "export-stuck", "not-great", "acme-users"] {
        assert_eq!(
            post_form(&h, &format!("/p/default/surveys/{key}"), &owner, on).await,
            StatusCode::SEE_OTHER
        );
    }
    let only = |key: &str| vec![key.to_owned()];
    assert_eq!(offered(&h, "left-1").await, only("why-leave"));
    assert_eq!(offered(&h, "left-2").await, only("why-leave"));
    assert!(offered(&h, "left-3").await.is_empty(), "already answered");
    assert!(offered(&h, "staff").await.is_empty(), "the team");
    assert!(offered(&h, "stay").await.is_empty(), "not in a cohort");
    assert_eq!(offered(&h, "stuck").await, only("export-stuck"));
    assert!(offered(&h, "done").await.is_empty(), "finished");
    assert!(offered(&h, "busy").await.is_empty(), "still at it");
    assert_eq!(offered(&h, "sad").await, only("not-great"));
    assert!(offered(&h, "better").await.is_empty(), "felt better since");
    assert_eq!(offered(&h, "acme0").await, only("acme-users"));
    assert!(offered(&h, "acme3").await.is_empty(), "not seen in 30 days");

    // Saving it again unchanged keeps it on; a new question switches it off.
    assert_eq!(
        put_survey(&h, ask("why-leave", json!({"cohort": "churned"}))).await["enabled"],
        true
    );
    let mut reworded = ask("why-leave", json!({"cohort": "churned"}));
    reworded["question"] = json!("Why did you cancel?");
    assert_eq!(put_survey(&h, reworded).await["enabled"], false);
    assert!(offered(&h, "left-1").await.is_empty());
    // The editor never switches it on either.
    let form = "original=why-leave&key=why-leave&question=Why+did+you+cancel%3F&kind=text\
                &trigger=%24pageview&sample=100&cohort=churned&enabled=on";
    assert_eq!(
        post_form(&h, "/p/default/surveys-edit", &owner, form).await,
        StatusCode::SEE_OTHER
    );
    assert!(offered(&h, "left-1").await.is_empty());

    // Erased: out of the cohort at once, and after the next pass too.
    assert_eq!(
        post_form(&h, "/p/default/surveys/why-leave", &owner, on).await,
        StatusCode::SEE_OTHER
    );
    assert_eq!(offered(&h, "left-1").await, only("why-leave"));
    assert_eq!(
        post_form(
            &h,
            "/p/default/people/left-1/forget",
            &owner,
            "confirm=left-1"
        )
        .await,
        StatusCode::OK
    );
    assert!(offered(&h, "left-1").await.is_empty());
    openlens_server::cohorts_now(&h.state).await;
    assert!(offered(&h, "left-1").await.is_empty());
    assert_eq!(offered(&h, "left-2").await, only("why-leave"));
}
