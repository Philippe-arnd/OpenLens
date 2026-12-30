//! #1082: the subtraction review (`features.subtraction`, D-176). Without
//! a GitHub link the effort is unknown and the review says why; with
//! releases matched to features, cost and use stand side by side, without a
//! verdict (#1148, D-212): the finding on a feature says it, and a `retire`
//! ticket is drafted for whichever one the owner decided on.

use openlens_meta::deploys::Deploy;
use openlens_meta::release_features::ReleaseFeatures;
use openlens_meta::release_reads::{GitRead, ReleaseRange};

use super::agent_views::over_mcp;
use super::*;

const MAP: &str = "features:
  - key: editor
    name: Editor
    entry: { routes: ['/editor'] }
    paths: ['src/editor/**']
  - key: export
    name: Export
    entry: { routes: ['/export'] }
    paths: ['src/export/**']
";

async fn review(h: &Harness) -> (StatusCode, serde_json::Value) {
    let r = get(h, "/api/projects/default/subtraction", None, true).await;
    let status = r.status();
    let v = serde_json::from_str(&body_text(r).await).unwrap_or_default();
    (status, v)
}

/// Release `name` deployed `days` ago, its changed files matched to
/// `features` with map `version`.
fn release(h: &Harness, name: &str, days: i64, version: i64, features: &[(&str, i64)]) {
    let at = (chrono::Utc::now() - chrono::Duration::days(days)).timestamp();
    let deploy = Deploy {
        environment: "production".into(),
        release: Some(name.into()),
        commit: None,
        status: "succeeded".into(),
        at,
        source: "plain".into(),
    };
    h.state.meta.record_deploy("default", &deploy, at).unwrap();
    // A match is kept only next to the read of its range.
    let range = ReleaseRange {
        environment: "production".into(),
        release: name.into(),
        from: "a".into(),
        to: "b".into(),
    };
    h.state
        .meta
        .store_release_read("default", &range, &GitRead::default(), at)
        .unwrap();
    let matched = ReleaseFeatures {
        environment: "production".into(),
        release: name.into(),
        from: "a".into(),
        to: "b".into(),
        map_version: Some(version),
        features_with_paths: 2,
        files: features.iter().map(|(_, n)| n).sum(),
        features_total: features.len() as i64,
        features: features.iter().map(|(k, n)| ((*k).into(), *n)).collect(),
        computed_at: at,
        ..ReleaseFeatures::default()
    };
    h.state
        .meta
        .store_release_features("default", &matched)
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_feature_nobody_uses_comes_first_and_only_a_finding_judges_it() {
    let h = harness();
    // No map yet: refused.
    assert_eq!(review(&h).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    let version = h.state.meta.save_feature_map("default", MAP).unwrap();
    // 25 people use the editor; nobody opens the export.
    let at = (chrono::Utc::now() - chrono::Duration::minutes(10)).to_rfc3339();
    let events: Vec<serde_json::Value> = (0..25)
        .map(|i| {
            serde_json::json!({"event": "$pageview", "distinct_id": format!("u{i}"),
                "session_id": format!("s{i}"), "timestamp": at,
                "properties": {"$pathname": "/editor"}})
        })
        .collect();
    let (status, _) = post(
        &h,
        "/capture",
        serde_json::json!({ "key": h.key, "batch": events })
            .to_string()
            .into_bytes(),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();

    // Without a GitHub link the effort is unknown, and the review says why.
    let (status, first) = review(&h).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert!(
        first["effort_unknown"]
            .as_str()
            .unwrap()
            .starts_with("no GitHub repository is linked"),
        "{first}"
    );
    assert_eq!(first["features"][0]["key"], "export", "{first}");
    assert_eq!(first["features"][0]["users"], 0, "{first}");
    assert!(first["features"][0]["effort"].is_null(), "{first}");
    // Numbers, and no word of OpenLens on them.
    for judged in ["verdict", "why", "retire", "stick_driver", "finding"] {
        assert!(first["features"][0][judged].is_null(), "{judged}: {first}");
    }
    let steps = first["retire_steps"].to_string();
    assert!(steps.contains("retire-<key>"), "{first}");

    // Linked, with two releases that changed the export.
    h.state
        .meta
        .set_project_setting("default", "tickets_repo", "acme/app")
        .unwrap();
    openlens_engine::commands::Host::set_github_token(&*h.state, "ghp_test_1").unwrap();
    release(&h, "v1", 20, version, &[("export", 6)]);
    release(&h, "v2", 5, version, &[("editor", 1), ("export", 3)]);
    let (_, linked) = review(&h).await;
    assert!(linked["effort_unknown"].is_null(), "{linked}");
    assert_eq!(linked["releases"], 2, "{linked}");
    assert_eq!(linked["releases_matched"], 2, "{linked}");
    let export = &linked["features"][0];
    assert_eq!(export["key"], "export", "{linked}");
    assert_eq!(export["effort"]["releases"], 2, "{linked}");
    assert_eq!(export["effort"]["files"], 9, "{linked}");
    // Over fewer days, the older release is not counted.
    let ask = async |days: i64| {
        let uri = format!("/api/projects/default/subtraction?days={days}");
        let r = get(&h, &uri, None, true).await;
        let status = r.status();
        let v: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap_or_default();
        (status, v)
    };
    let (status, short) = ask(10).await;
    assert_eq!(status, StatusCode::OK, "{short}");
    assert_eq!(short["effort_days"], 10, "{short}");
    assert_eq!(short["releases"], 1, "{short}");
    assert_eq!(short["features"][0]["effort"]["files"], 3, "{short}");
    assert_eq!(ask(0).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(ask(91).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    // The changes alone, for a list, say what the review says.
    let map = openlens_featuremap::parse(MAP).map.unwrap();
    let light = openlens_engine::subtraction::changes(&*h.state, "default", "production", &map, 10);
    let files = light
        .features
        .iter()
        .find(|f| f.key == "export")
        .and_then(|f| f.effort)
        .map(|e| e.files);
    assert_eq!(files, Some(3), "{light:?}");
    // Counts only: no commit, no author.
    assert!(!linked.to_string().contains("author"), "{linked}");

    // MCP answers the same.
    let (_, token) = h
        .state
        .meta
        .create_api_token("write", None, "agent", openlens_meta::OWNER)
        .unwrap();
    let mcp = over_mcp(&h, &token, "subtraction_review", serde_json::json!({})).await;
    assert_eq!(
        mcp["features"][0]["effort"], linked["features"][0]["effort"],
        "{mcp}"
    );

    // Concluded on, it carries the author's words.
    over_mcp(
        &h,
        &token,
        "record_finding",
        serde_json::json!({"kind": "feature", "subject": "export", "conclusion": "unused",
            "reason": "Nobody opened it in 30 days."}),
    )
    .await;
    let (_, said) = review(&h).await;
    let on = &said["features"][0]["finding"];
    assert_eq!(on["conclusion"], "unused", "{said}");
    assert_eq!(on["reason"], "Nobody opened it in 30 days.", "{said}");

    // Its ticket hides it behind its flag and is read on task completion.
    let draft = get(
        &h,
        "/api/projects/default/tickets/draft?kind=retire&subject=export",
        None,
        true,
    )
    .await;
    assert_eq!(draft.status(), StatusCode::OK);
    let draft: serde_json::Value = serde_json::from_str(&body_text(draft).await).unwrap();
    assert_eq!(draft["flag"], "retire-export", "{draft}");
    assert_eq!(draft["metric"], "task_completion", "{draft}");
    let md = draft["markdown"].as_str().unwrap();
    assert!(md.contains("Retire it as a measured change"), "{md}");
    assert!(
        md.contains("`stage: retiring` is set on the feature"),
        "{md}"
    );
    // Whether to retire a feature people use is theirs to decide too.
    let used = get(
        &h,
        "/api/projects/default/tickets/draft?kind=retire&subject=editor",
        None,
        true,
    )
    .await;
    assert_eq!(used.status(), StatusCode::OK);
    let gone = get(
        &h,
        "/api/projects/default/tickets/draft?kind=retire&subject=nothing",
        None,
        true,
    )
    .await;
    assert_eq!(gone.status(), StatusCode::UNPROCESSABLE_ENTITY);
}
