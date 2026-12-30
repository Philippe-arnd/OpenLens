//! *Project settings*, Data (#1423): one person, and erasing what was
//! collected from the page.

use super::*;

const TAB: &str = "/p/shop/settings/data";
const ERASE: &str = "/p/shop/settings/erase-data";

/// The project `Shop`, where `who` did something.
async fn shop(h: &Harness, who: &str) {
    let key = h.state.meta.create_project("Shop", None).unwrap().api_key;
    let batch = serde_json::json!([
        { "event": "$identify", "distinct_id": who },
        { "event": "order_paid", "distinct_id": who }
    ]);
    let body = serde_json::json!({ "key": key, "batch": batch }).to_string();
    let (s, _) = post(h, "/capture", body.into_bytes(), false).await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
}

fn find(who: &str, to: &str) -> String {
    let who = openlens_ui::url_enc(who);
    format!("/p/shop/settings/person?who={who}&to={to}")
}

#[tokio::test]
async fn a_person_is_found_whatever_their_id_is() {
    let h = harness();
    let who = "équipe/zoé d?rand #1";
    shop(&h, who).await;
    let owner = login_cookie(&h).await;
    for (to, holds) in [("export", "order_paid"), ("erase", "/forget\"")] {
        let r = get(&h, &find(who, to), Some(&owner), false).await;
        assert_eq!(r.status(), StatusCode::SEE_OTHER, "{to}");
        let to = r.headers()["location"].to_str().unwrap().to_owned();
        let r = get(&h, &to, Some(&owner), false).await;
        assert_eq!(r.status(), StatusCode::OK, "{to}");
        assert!(body_text(r).await.contains(holds), "{to}");
    }
    // Asking changes nothing.
    assert!(h.state.meta.person("shop", who).unwrap().is_some());
}

#[tokio::test]
async fn an_empty_or_an_unknown_id_is_refused_in_place() {
    let h = harness();
    shop(&h, "ana").await;
    let owner = login_cookie(&h).await;
    for (who, said) in [
        ("", "Write the email or the id"),
        ("bob", "Nobody has this id"),
    ] {
        for to in ["export", "erase"] {
            let r = get(&h, &find(who, to), Some(&owner), false).await;
            assert_eq!(r.status(), StatusCode::BAD_REQUEST, "{who:?} {to}");
            let html = body_text(r).await;
            assert!(html.contains(said), "{who:?} {to}");
            assert!(html.contains("id=\"person-id-error\""), "{who:?} {to}");
        }
    }
}

#[tokio::test]
async fn the_page_erases_the_data_and_keeps_the_project() {
    let h = harness();
    shop(&h, "ana").await;
    let owner = login_cookie(&h).await;
    for (confirm, title) in [
        ("erase-data", "Erase the data of Shop?"),
        ("delete", "Delete the project Shop?"),
    ] {
        let uri = format!("{TAB}?confirm={confirm}");
        let html = body_text(get(&h, &uri, Some(&owner), false).await).await;
        assert!(html.contains(title), "{confirm}");
    }
    let wrong = post_form(&h, ERASE, &owner, "confirm=shop+").await;
    assert_eq!(wrong, StatusCode::BAD_REQUEST);
    assert!(h.state.meta.person("shop", "ana").unwrap().is_some());
    let to = post_form_location(&h, ERASE, &owner, "confirm=Shop").await;
    assert_eq!(to, format!("{TAB}?done=erased"));
    assert!(h.state.meta.person("shop", "ana").unwrap().is_none());
    assert!(h.state.meta.project("shop").unwrap().is_some());
    let log = format!("{:?}", h.state.meta.audit_log(20).unwrap());
    assert!(log.contains("project.erase_data"), "{log}");
}
