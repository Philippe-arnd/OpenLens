//! #1083: the mood check (`mood.get`, `mood.set`, D-177). Off by default
//! and absent from `/flags`; a `write` token cannot turn it on, it files a
//! request an instance admin approves; then `/flags` lists the map's
//! success events, and `/c.js` loads the prompt from its hashed URL.
//! #1118: the answers make a net score with its range (D-178), and no
//! share link holds a word people wrote.

use super::team::api_as;
use super::*;

const MOOD: &str = "/api/projects/default/mood";

const MAP: &str = "features:
  - key: editor
    name: Editor
    entry: { routes: ['/editor'] }
    success: entry_saved
";

async fn flags(h: &Harness) -> serde_json::Value {
    let r = get(
        h,
        &format!("/flags?key={}&distinct_id=u1", h.key),
        None,
        false,
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);
    serde_json::from_str(&body_text(r).await).unwrap()
}

#[tokio::test]
async fn the_mood_check_is_off_until_a_person_approves_it() {
    let h = harness();
    h.state.meta.save_feature_map("default", MAP).unwrap();
    // Off: absent from `/flags`, and said so.
    assert!(flags(&h).await.get("mood").is_none());
    let (s, v) = api_as(&h, "GET", MOOD, "adm_test", "").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["on"], false, "{v}");
    assert_eq!(v["after"], serde_json::json!(["entry_saved"]), "{v}");
    assert_eq!(v["every_days"], 30, "{v}");

    // An agent's `write` token cannot turn it on alone...
    let body = serde_json::json!({"scope": "write", "label": "agent"}).to_string();
    let (s, t) = api_as(&h, "POST", "/api/tokens", "adm_test", &body).await;
    assert_eq!(s, StatusCode::OK, "{t}");
    let write = t["token"].as_str().unwrap().to_owned();
    let on = serde_json::json!({"on": true}).to_string();
    assert_eq!(
        api_as(&h, "PUT", MOOD, &write, &on).await.0,
        StatusCode::FORBIDDEN
    );
    // ...it files a request, which a person approves.
    let request = serde_json::json!({
        "command": "mood.set",
        "input": {"on": true},
        "why": "Hear how users feel after each release",
    })
    .to_string();
    let (s, v) = api_as(
        &h,
        "POST",
        "/api/projects/default/approvals",
        &write,
        &request,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let said = v["request"]["description"].as_str().unwrap();
    assert!(said.contains("How's it going today?"), "{said}");
    assert!(
        flags(&h).await.get("mood").is_none(),
        "nothing runs before a person approves"
    );
    let id = v["request"]["id"].as_str().unwrap().to_owned();
    let admin = login_cookie(&h).await;
    let approve = format!("/p/default/setup/approvals/{id}/approve");
    assert_eq!(
        post_form(&h, &approve, &admin, "").await,
        StatusCode::SEE_OTHER
    );

    // On: `/flags` lists the success events the prompt may follow, and
    // *Setup progress* shows it done.
    assert_eq!(flags(&h).await["mood"], serde_json::json!(["entry_saved"]));
    assert_eq!(api_as(&h, "GET", MOOD, &write, "").await.1["on"], true);
    let setup = body_text(get(&h, "/p/default/setup", Some(&admin), false).await).await;
    assert!(setup.contains("Mood check on"), "no setup step");

    // An instance admin turns it off directly.
    let off = serde_json::json!({"on": false}).to_string();
    let (s, v) = api_as(&h, "PUT", MOOD, "adm_test", &off).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["on"], false, "{v}");
    assert!(flags(&h).await.get("mood").is_none());
}

#[tokio::test]
async fn the_sdk_loads_the_prompt_from_its_hashed_url() {
    let h = harness();
    let sdk = body_text(get(&h, "/c.js", None, false).await).await;
    assert!(
        sdk.contains("/sdk/m/"),
        "the SDK names the prompt's hashed URL"
    );
    assert!(!sdk.contains("\"/m.js\""));
    let r = get(&h, "/m.js", None, false).await;
    assert_eq!(r.status(), StatusCode::OK);
    assert!(body_text(r).await.contains("openlens-mood"));
}

async fn capture(h: &Harness, events: Vec<serde_json::Value>) {
    let body = serde_json::json!({ "key": h.key, "batch": events })
        .to_string()
        .into_bytes();
    let (status, _) = post(h, "/capture", body, false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
}

/// The view behind a new share link of `scope`, opened without login.
async fn shared(h: &Harness, owner: &str, scope: &str) -> String {
    let form = format!("scope={scope}&days=30");
    let (s, page) = post_form_body(h, "/p/default/settings/share", owner, &form).await;
    assert_eq!(s, StatusCode::OK);
    let token = page
        .split("/s/sh_")
        .nth(1)
        .unwrap()
        .split([' ', '<', '&', '"'])
        .next()
        .unwrap();
    let view = get(h, &format!("/s/sh_{token}"), None, false).await;
    assert_eq!(view.status(), StatusCode::OK);
    body_text(view).await
}

#[tokio::test]
async fn how_people_feel_is_a_score_with_its_range_and_no_share_holds_a_word() {
    let h = harness();
    let said = "The export ate my notes";
    let mut events: Vec<serde_json::Value> = (0..20)
        .map(|i| serde_json::json!({"event": "$mood_shown", "distinct_id": format!("u{i}")}))
        .collect();
    // Twelve answers: 2 not great (one with its text), 3 okay, 7 great.
    for (i, level) in [1, 1, 2, 2, 2, 3, 3, 3, 3, 3, 3, 3].into_iter().enumerate() {
        let mut props = serde_json::json!({ "$level": level });
        if i == 0 {
            props["$text"] = serde_json::json!(said);
        }
        events.push(serde_json::json!({
            "event": "$mood",
            "distinct_id": format!("u{i}"),
            "properties": props,
        }));
    }
    capture(&h, events).await;

    // The agents' report: the counts, the score and its range.
    let r = get(&h, "/api/projects/default/kpi-report", None, true).await;
    assert_eq!(r.status(), StatusCode::OK);
    let v: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    let mood = &v["mood"];
    assert_eq!(mood["answers"], 12, "{v}");
    assert_eq!(
        (mood["shown"].as_i64(), mood["great"].as_i64()),
        (Some(20), Some(7)),
        "{mood}"
    );
    let net = |k: &str| mood["net"][k].as_f64().unwrap();
    assert!((net("score") - 500.0 / 12.0).abs() < 1e-9, "{mood}");
    assert!(
        net("low") < net("score") && net("score") < net("high"),
        "{mood}"
    );
    assert!(!v.to_string().contains(said), "{v}");

    // The board's tile says it.
    let owner = login_cookie(&h).await;
    let board = body_text(get(&h, "/p/default", Some(&owner), false).await).await;
    assert!(
        board.contains("How people feel") && board.contains("+42"),
        "no tile"
    );

    // Neither share link holds a word of the text.
    let b = shared(&h, &owner, "board").await;
    assert!(
        b.contains("How people feel") && !b.contains(said),
        "board share"
    );
    let d = shared(&h, &owner, "digest").await;
    assert!(
        d.contains("How people feel: +42"),
        "digest share without the score"
    );
    assert!(!d.contains(said), "digest share");
}
