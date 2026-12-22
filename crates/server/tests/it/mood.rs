//! #1083: the mood check (`mood.get`, `mood.set`, D-177). Off by default
//! and absent from `/flags`; a `write` token cannot turn it on, it files a
//! request an instance admin approves; then `/flags` lists the map's
//! success events, and `/c.js` loads the prompt from its hashed URL.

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
