//! The micro-surveys and their answers (#1398): `surveys.list`, their answers
//! in words among the feedback, and who reads those.

use super::agent_views::over_mcp;
use super::environments::api;
use super::lists::{reader, send};
use super::*;

const MAP: &str = "churn_event: cancelled\nfeatures:\n  - key: export\n    name: Export\n    success: exported\n    entry: { routes: ['/export'] }\n";
const WROTE: &str = "the export is hidden behind three menus";

async fn project_with_answers() -> Harness {
    let h = harness();
    crate::voice::put_map(&h, MAP).await;
    for (key, kind, trigger) in [
        ("why", "text", "cancelled"),
        ("useful", "rating", "exported"),
    ] {
        let body = serde_json::json!({"key": key, "question": format!("{key}?"), "kind": kind,
            "trigger": trigger, "enabled": true, "sample": 100});
        let uri = format!("/api/projects/default/surveys/{key}");
        let (status, v) = api(&h, "PUT", &uri, Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{v}");
    }
    let answer = |key: &str, a: serde_json::Value| serde_json::json!({"$survey": key, "$answer": a, "$pathname": "/export"});
    send(
        &h,
        &[
            (
                "$pageview",
                "u1",
                "s1",
                9,
                serde_json::json!({"$pathname": "/export"}),
            ),
            ("$survey", "u1", "s1", 8, answer("why", WROTE.into())),
            ("$survey", "u2", "s2", 7, answer("useful", 4.into())),
            (
                "$survey",
                "u3",
                "s3",
                6,
                serde_json::json!({"$survey": "useful", "$dismissed": true}),
            ),
        ],
    )
    .await;
    h
}

#[tokio::test]
async fn each_survey_comes_with_its_answers_and_the_feature_of_its_event() {
    const LIST: &str = "/api/projects/default/surveys";
    let h = project_with_answers().await;
    let (status, v) = api(&h, "GET", LIST, None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let survey = |key: &str| {
        let all = v["surveys"].as_array().unwrap();
        all.iter().find(|s| s["key"] == key).cloned().unwrap()
    };
    let result = |key: &str| {
        let all = v["results"].as_array().unwrap();
        all.iter().find(|s| s["key"] == key).cloned().unwrap()
    };
    assert_eq!(survey("useful")["feature"], "export");
    assert!(survey("why").get("feature").is_none(), "no feature has it");
    let useful = result("useful");
    assert_eq!(
        (&useful["answered"], &useful["dismissed"]),
        (&1.into(), &1.into())
    );
    assert_eq!(useful["marks"].as_array().unwrap().len(), 5);
    assert_eq!(useful["mean"], 4.0);
    assert_eq!(
        (&result("why")["texts"], &result("why")["latest_text"][0]),
        (&1.into(), &WROTE.into())
    );
    let (_, day) = api(&h, "GET", &format!("{LIST}?days=1"), None).await;
    assert_eq!(day["results"], v["results"]);
    for wrong in ["days=0", "days=x", "days=91"] {
        let (status, _) = api(&h, "GET", &format!("{LIST}?{wrong}"), None).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{wrong}");
    }
    let mcp = over_mcp(&h, &reader(&h), "surveys", serde_json::json!({})).await;
    assert_eq!(
        (&mcp["surveys"], &mcp["results"]),
        (&v["surveys"], &v["results"])
    );

    // Among the feedback, in no rating.
    let (_, f) = api(&h, "GET", "/api/projects/default/feedback", None).await;
    assert_eq!((&f["surveys"], &f["total"]), (&1.into(), &0.into()));
    assert!(f["mean_rating"].is_null(), "{f}");
    let one = &f["latest"][0];
    assert_eq!(
        (&one["source"], &one["survey"]),
        (&"survey".into(), &"why".into())
    );
    assert_eq!(one["text"], WROTE);
}

/// The answers in words follow the rule of the other texts, on each page that
/// has them.
#[tokio::test]
async fn an_answer_in_words_is_read_by_those_who_read_the_feedback() {
    let h = project_with_answers().await;
    let admin = login_cookie(&h).await;
    let viewer = invite(
        &h,
        serde_json::json!({"email": format!("vic{}example.test", '@'), "role": "viewer", "projects": ["default"]}),
    )
    .await;
    let page = async |uri: &str, cookie: &str| {
        let r = get(&h, uri, Some(cookie), false).await;
        assert_eq!(r.status(), StatusCode::OK, "{uri}");
        body_text(r).await
    };
    for uri in [
        "/p/default/surveys",
        "/p/default/churn",
        "/p/default/feedback",
    ] {
        assert!(page(uri, &admin).await.contains(WROTE), "{uri}");
        assert!(!page(uri, &viewer).await.contains(WROTE), "{uri}");
    }
    for uri in ["/p/default/surveys", "/p/default/churn"] {
        let html = page(uri, &viewer).await;
        assert!(html.contains("1 text, only admins read them."), "{uri}");
    }
    for uri in [
        "/p/default",
        "/p/default/events",
        "/p/default/people/u1",
        "/p/default/features/export",
        "/p/default/live",
    ] {
        assert!(!page(uri, &viewer).await.contains(WROTE), "{uri}");
    }

    // The commands behind them, for the same two callers.
    use openlens_engine::commands::{Caller, Command, feedback, surveys};
    for detail in [false, true] {
        let caller = Caller {
            detail,
            ..Caller::default()
        };
        let ask = surveys::ListInput {
            project: "default".into(),
            ..surveys::ListInput::default()
        };
        let list = surveys::List::run(&*h.state, &caller, ask).await.unwrap();
        let ask = feedback::ListInput {
            project: "default".into(),
            ..feedback::ListInput::default()
        };
        let said = feedback::List::run(&*h.state, &caller, ask).await.unwrap();
        assert_eq!((list.texts, said.surveys), (detail, 1));
        for json in [
            serde_json::to_string(&list).unwrap(),
            serde_json::to_string(&said).unwrap(),
        ] {
            assert_eq!(json.contains(WROTE), detail, "{json}");
        }
    }
}
