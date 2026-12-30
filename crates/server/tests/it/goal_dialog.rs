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
