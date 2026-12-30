//! What arrives (#1334), over the API and on the *Install* tab: a read that
//! fails is said, and never looks like an app that sends nothing.

use super::*;

const ARRIVALS: &str = "/api/projects/default/setup/arrivals";
const INSTALL: &str = "/p/default/settings/install";

#[tokio::test]
async fn a_read_that_fails_is_never_shown_as_nothing() {
    let mut h = harness();
    let (s, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;

    let r = get(&h, ARRIVALS, None, true).await;
    assert_eq!(r.status(), StatusCode::OK);
    let a: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    assert_eq!(a["pages"]["count"], 1, "{a}");
    assert!(a["pages"]["last_at"].is_i64(), "{a}");
    assert!(a["clicks"]["last_at"].is_null(), "{a}");
    assert_eq!(a["logins"]["count"], 1, "{a}");
    let page = body_text(get(&h, INSTALL, Some(&owner), false).await).await;
    assert!(page.contains("Logins (identify)") && !page.contains("could not be read"));

    h.state.query = h.state.query.failing_for_tests(&["AS server_requests"]);
    let r = get(&h, ARRIVALS, None, true).await;
    assert!(!r.status().is_success());
    assert!(!body_text(r).await.contains("\"count\""));
    let r = get(&h, INSTALL, Some(&owner), false).await;
    assert_eq!(r.status(), StatusCode::OK, "the key and the snippets show");
    let page = body_text(r).await;
    assert!(page.contains("could not be read now"), "{page}");
    assert!(!page.contains("Logins (identify)"), "{page}");
}
