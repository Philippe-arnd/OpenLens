//! Two people changing the same flag at once (#1277, D-351): a change made
//! on what the flag no longer says is refused, and stores nothing.

use super::*;
use crate::team::api_as;

const FLAG: &str = "/api/projects/default/flags/editor";
const CHANGED: &str = "The flag changed since you read it, so nothing was saved.";

/// The mark `flags` gives now.
async fn mark(h: &Harness) -> String {
    let all = "/api/projects/default/flags";
    let (s, v) = api_as(h, "GET", all, "adm_test", "").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["flags"][0]["mark"].as_str().unwrap().to_owned()
}

fn stored(h: &Harness) -> serde_json::Value {
    let all = h.state.meta.flags("default").unwrap();
    assert_eq!(all.len(), 1);
    serde_json::from_str(&all[0]).unwrap()
}

fn body(v: serde_json::Value) -> String {
    v.to_string()
}

#[tokio::test]
async fn the_api_refuses_a_change_of_a_flag_that_changed_since() {
    let h = harness();
    let new = body(serde_json::json!({
        "key": "editor", "enabled": true, "rollout": 10, "seen": "none"
    }));
    let (s, v) = api_as(&h, "PUT", FLAG, "adm_test", &new).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // Somebody else creates it too: theirs is not lost.
    let (s, v) = api_as(&h, "PUT", FLAG, "adm_test", &new).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(v["error"].as_str().unwrap().contains("meanwhile"), "{v}");

    let read = mark(&h).await;
    let widen = body(serde_json::json!({ "rollout": 50, "seen": read }));
    let (s, v) = api_as(&h, "PATCH", FLAG, "adm_test", &widen).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // The answer has the next mark, and it is not stored with the flag.
    assert_eq!(v["flag"]["mark"], mark(&h).await.as_str());
    assert_ne!(v["flag"]["mark"], read.as_str());
    assert!(stored(&h).get("mark").is_none() && stored(&h).get("seen").is_none());

    // The second person read the flag at 10%.
    for (method, change) in [
        (
            "PATCH",
            serde_json::json!({ "enabled": false, "seen": read }),
        ),
        (
            "PUT",
            serde_json::json!({ "key": "editor", "enabled": false, "rollout": 10, "seen": read }),
        ),
    ] {
        let (s, v) = api_as(&h, method, FLAG, "adm_test", &body(change)).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{method}");
        assert!(v["error"].as_str().unwrap().contains(CHANGED), "{v}");
        assert_eq!(stored(&h)["enabled"], true, "{method}");
        assert_eq!(stored(&h)["rollout"], 50, "{method}");
    }

    // A caller that sends no mark, or an empty one, works as before.
    for change in [
        serde_json::json!({ "rollout": 60 }),
        serde_json::json!({ "rollout": 60, "seen": "" }),
    ] {
        let (s, v) = api_as(&h, "PATCH", FLAG, "adm_test", &body(change)).await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
    let whole = body(serde_json::json!({ "key": "editor", "enabled": false, "rollout": 0 }));
    let (s, v) = api_as(&h, "PUT", FLAG, "adm_test", &whole).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(stored(&h)["enabled"], false);
}

#[tokio::test]
async fn a_page_open_while_the_flag_changed_says_so() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let new = body(serde_json::json!({ "key": "editor", "enabled": true, "rollout": 10 }));
    let (s, v) = api_as(&h, "PUT", FLAG, "adm_test", &new).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let read = mark(&h).await;
    let field = format!("name=\"seen\" value=\"{read}\"");
    // Both pages carry the mark of what they show.
    for page in ["/p/default/flags", "/p/default/flags-edit?key=editor"] {
        let html = body_text(get(&h, page, Some(&owner), false).await).await;
        assert!(html.contains(&field), "{page}");
    }

    let list = "/p/default/flags/editor";
    let widen = format!("enabled=on&rollout=50&seen={read}");
    let (s, _) = post_form_body(&h, list, &owner, &widen).await;
    assert_eq!(s, StatusCode::SEE_OTHER);

    // The other person's list still shows 10%: switching it off there would
    // also put the rollout back.
    let off = format!("rollout=10&seen={read}");
    let (s, html) = post_form_body(&h, list, &owner, &off).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(
        html.contains(CHANGED) && html.contains("Back to Flags"),
        "{html}"
    );
    assert_eq!(stored(&h)["rollout"], 50);

    // The same in the editor, renaming included. What was typed is shown
    // again, still under the old mark.
    let editor = "/p/default/flags-edit";
    for key in ["editor", "writer"] {
        let form = format!("original=editor&key={key}&description=typed&rollout=10&seen={read}");
        let (s, html) = post_form_body(&h, editor, &owner, &form).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{key}");
        assert!(html.contains(CHANGED), "{html}");
        assert!(html.contains("value=\"typed\"") && html.contains(&field));
        assert!(
            html.contains("name=\"original\" value=\"editor\""),
            "{html}"
        );
        assert_eq!(stored(&h)["rollout"], 50, "{key}");
    }

    // On what the flag says now, it is saved.
    let now = mark(&h).await;
    let form = format!("original=editor&key=editor&rollout=20&seen={now}");
    let (s, _) = post_form_body(&h, editor, &owner, &form).await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    assert_eq!(stored(&h)["rollout"], 20);
}

/// #1396: the API and the page keep the same dates.
#[tokio::test]
async fn a_flag_says_since_when_everyone_gets_it() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let new = body(serde_json::json!({ "key": "editor", "enabled": true, "rollout": 50 }));
    let (s, v) = api_as(&h, "PUT", FLAG, "adm_test", &new).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["flag"]["first_on_at"].is_string(), "{v}");
    assert!(v["flag"]["everyone_since"].is_null(), "{v}");

    let page = "/p/default/flags/editor";
    let (s, _) = post_form_body(&h, page, &owner, "enabled=on&rollout=100").await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let list = "/api/projects/default/flags";
    let (_, all) = api_as(&h, "GET", list, "adm_test", "").await;
    let since = &all["flags"][0]["everyone_since"];
    assert!(since.is_string(), "{all}");

    // Another word for the team changes nothing of it.
    let told = body(serde_json::json!({ "description": "For the team" }));
    let (_, v) = api_as(&h, "PATCH", FLAG, "adm_test", &told).await;
    assert_eq!(&v["flag"]["everyone_since"], since);
    let half = body(serde_json::json!({ "rollout": 50 }));
    let (_, v) = api_as(&h, "PATCH", FLAG, "adm_test", &half).await;
    assert!(v["flag"]["everyone_since"].is_null(), "{v}");
}
