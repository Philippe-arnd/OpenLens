//! The dialog that sets or changes a goal (#1338), used without a script:
//! its links and its posts.

use super::*;

#[tokio::test]
async fn a_goal_is_set_and_changed_without_a_script() {
    let h = harness();
    let (s, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    let day = |ahead| {
        (chrono::Utc::now() + chrono::Duration::days(ahead))
            .format("%Y-%m-%d")
            .to_string()
    };
    let stored = || -> serde_json::Value {
        let kept = h.state.meta.project_setting("default", "goals").unwrap();
        serde_json::from_str(&kept.unwrap_or_else(|| "[]".into())).unwrap()
    };
    let list = "/p/default/goals";
    let page =
        body_text(get(&h, &format!("{list}?set=error_rate"), Some(&owner), false).await).await;
    assert!(
        page.contains("id=\"set-goal\" popover open") && page.contains("Set the goal"),
        "{page}"
    );
    // Refused: the same dialog, with what was typed.
    let typed = format!("kpi=error_rate&target=five&deadline={}&owner=Ana", day(60));
    let (s, page) = post_form_body(&h, list, &owner, &typed).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(
        page.contains("id=\"set-goal\" popover open")
            && page.contains("value=\"five\"")
            && page.contains("value=\"Ana\"")
            && page.contains("is a number, such as"),
        "{page}"
    );
    let typed = format!(
        "kpi=error_rate&target=5&deadline={}&owner=Ana&guard1=avg_secs&guard1_limit=12",
        day(60)
    );
    assert_eq!(
        post_form(&h, list, &owner, &typed).await,
        StatusCode::SEE_OTHER
    );
    let set = stored()[0].clone();
    let id = set["id"].as_str().unwrap().to_owned();
    // Change it: the same goal, with only what differs.
    let page = body_text(get(&h, &format!("{list}?change={id}"), Some(&owner), false).await).await;
    let change = format!("{list}/{id}/change");
    assert!(page.contains(&format!("action=\"{change}\"")), "{page}");
    let to = |target: &str| {
        format!(
            "target={target}&deadline={}&owner=Ana&guard1=avg_secs&guard1_limit=12",
            day(60)
        )
    };
    let (s, page) = post_form_body(&h, &change, &owner, &to("150")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(page.contains("value=\"150\""), "{page}");
    assert_eq!(stored()[0], set, "refused: nothing changed");
    // Left as it was, it is not a change.
    let log = || {
        let log = h
            .state
            .meta
            .project_audit_of("default", 0, &["goal.change"]);
        log.unwrap().len()
    };
    let s = post_form(&h, &change, &owner, &to("5")).await;
    assert_eq!((s, log()), (StatusCode::SEE_OTHER, 0));
    let s = post_form(&h, &change, &owner, &to("2.5")).await;
    assert_eq!((s, log()), (StatusCode::SEE_OTHER, 1));
    let now = stored();
    assert_eq!(now.as_array().map(Vec::len), Some(1), "{now}");
    let mut wanted = set;
    wanted["target"] = serde_json::json!(0.025);
    assert_eq!(now[0], wanted);
    let gone = format!("{list}/nope/change");
    let s = post_form(&h, &gone, &owner, &to("5")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

/// A form refused, or sent while the numbers cannot be read, comes back with
/// what was typed.
#[tokio::test]
async fn a_form_that_is_not_saved_keeps_what_was_typed() {
    let mut h = harness();
    let (s, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    let goal = serde_json::json!([{
        "id": "g1", "kpi": "error_rate", "target": 0.05, "up": false, "deadline": "2099-01-01",
        "owner": "Ana", "baseline": 0.4, "created": "2026-01-01",
        "guardrails": [{"kpi": "avg_secs", "limit": 12.0, "up": true}],
    }]);
    let meta = h.state.meta.clone();
    meta.set_project_setting("default", "goals", &goal.to_string())
        .unwrap();
    let objective = "title=Calmer+sessions&goal1=g1&end=2020-01-01";
    let kept = |html: &str| {
        assert!(html.contains("id=\"set-objective\" popover open"), "{html}");
        assert!(html.contains("value=\"Calmer sessions\""), "{html}");
        assert!(html.contains("<option value=\"g1\" selected>"), "{html}");
        assert!(html.contains("value=\"2020-01-01\""), "{html}");
        assert!(html.contains("href=\"#objective-end\""), "{html}");
        assert!(!html.contains("id=\"set-goal\" popover open"), "{html}");
    };
    let (s, html) = post_form_body(&h, "/p/default/objectives", &owner, objective).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    kept(&html);

    // On a new server: this one keeps the numbers it has just read.
    h = harness();
    let (s, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    let meta = h.state.meta.clone();
    meta.set_project_setting("default", "goals", &goal.to_string())
        .unwrap();
    let vitals = "approx_percentile_cont(v, 0.75) AS p75, count(*) AS samples";
    h.state.query = h.state.query.failing_for_tests(&[vitals]);
    let (s, html) = post_form_body(&h, "/p/default/objectives", &owner, objective).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    kept(&html);
    let typed = "target=7&deadline=2099-02-03&owner=Bob&guard1=bounce_rate&guard1_limit=30";
    let change = "/p/default/goals/g1/change";
    let new = format!("kpi=stickiness&{typed}");
    for (to, form) in [(change, typed), ("/p/default/goals", new.as_str())] {
        let (s, html) = post_form_body(&h, to, &owner, form).await;
        assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE, "{html}");
        for part in [
            "id=\"set-goal\" popover open",
            &format!("action=\"{to}\""),
            "nothing was saved",
            "value=\"7\"",
            "value=\"2099-02-03\"",
            "value=\"Bob\"",
            "<option value=\"bounce_rate\" selected>",
            "value=\"30\"",
            "could not be read now",
        ] {
            assert!(html.contains(part), "{to}: {part}: {html}");
        }
    }
    let stored = meta.project_setting("default", "goals").unwrap().unwrap();
    assert_eq!(stored, goal.to_string(), "nothing was saved");
}

/// Goals that cannot be read are not a project without any, and the form that
/// could not be saved comes back all the same (#1519).
#[tokio::test]
async fn a_form_keeps_what_was_typed_when_the_goals_cannot_be_read() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let meta = h.state.meta.clone();
    let broken = "[{\"id\": 7";
    meta.set_project_setting("default", "goals", broken)
        .unwrap();
    let typed = "target=7&deadline=2099-02-03&owner=Bob&guard1=bounce_rate&guard1_limit=30";
    let named = format!("kpi=stickiness&{typed}");
    let change = "/p/default/goals/g1/change";
    // A page opened before this version does not send the measure of a change.
    for (to, form) in [
        ("/p/default/goals", named.as_str()),
        (change, named.as_str()),
        (change, typed),
    ] {
        let (s, html) = post_form_body(&h, to, &owner, form).await;
        assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE, "{html}");
        for part in [
            "id=\"set-goal\" popover open",
            &format!("action=\"{to}\""),
            "The goals could not be read now, so nothing was saved",
            "value=\"7\"",
            "value=\"2099-02-03\"",
            "value=\"Bob\"",
            "<option value=\"bounce_rate\" selected>",
            "value=\"30\"",
        ] {
            assert!(html.contains(part), "{to}: {part}: {html}");
        }
        let measure = "<option value=\"stickiness\" selected";
        assert_eq!(html.contains(measure), form == named, "{to}: {html}");
        assert!(!html.contains("No goal yet"), "{to}: {html}");
    }
    let objective = "title=Calmer+sessions&goal1=g1&end=2099-01-01";
    let (s, html) = post_form_body(&h, "/p/default/objectives", &owner, objective).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
    for part in [
        "id=\"set-objective\" popover open",
        "value=\"Calmer sessions\"",
        "<option value=\"g1\" selected>",
        "value=\"2099-01-01\"",
    ] {
        assert!(html.contains(part), "{part}: {html}");
    }
    let stored = meta.project_setting("default", "goals").unwrap().unwrap();
    assert_eq!(stored, broken, "left as it is");
}
