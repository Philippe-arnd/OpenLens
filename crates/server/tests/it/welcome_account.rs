//! *Create your sign-in* (`/welcome/account`, #860 A): an invited
//! person's login link creates their sign-in, once.

use super::*;

/// A fresh login link for `email` (an admin-token call), as its path.
async fn link_for(h: &Harness, email: &str, role: &str) -> String {
    let r = router(h.state.clone())
        .oneshot(
            Request::post("/api/login-links")
                .header("authorization", "Bearer adm_test")
                .header("content-type", "application/json")
                .body(Body::from(
                    serde_json::json!({ "email": email, "role": role, "projects": ["default"] })
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&body_text(r).await).unwrap();
    let url = v["url"].as_str().unwrap();
    url[url.find("/l/").unwrap()..].to_owned()
}

fn cookie_of(r: &axum::response::Response) -> String {
    r.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}

/// #860: an invited person's link opens `/welcome/account`, where they
/// set their password; once it exists, a link (or an old form) never
/// reaches it again, so it cannot replace the password, and the
/// admin-token session never sees it.
#[tokio::test]
async fn an_invite_link_creates_the_sign_in_once() {
    let h = harness();
    let email = &format!("ana{}shop.example.com", char::from(64));
    let first = use_link(&h, &link_for(&h, email, "maintainer").await).await;
    assert_eq!(first.headers()["location"], "/welcome/account");
    let cookie = cookie_of(&first);
    let page = body_text(get(&h, "/welcome/account", Some(&cookie), false).await).await;
    assert!(page.contains(email.as_str()) && page.contains("action=\"/welcome/account\""));
    // Neither SMTP nor OIDC here: the step cannot be skipped.
    assert!(!page.contains("Skip"));

    let pw = "password=a+long+walk+by+the+river&again=a+long+walk+by+the+river&name=Ana";
    let r = router(h.state.clone())
        .oneshot(
            Request::post("/welcome/account")
                .header("cookie", &cookie)
                .header("origin", "http://localhost:8686")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(pw))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::SEE_OTHER);
    assert_eq!(r.headers()["location"], "/setup");
    let user = h.state.meta.user_by_email(email).unwrap().unwrap();
    let set = h.state.meta.password_of(&user.id).unwrap();
    assert!(set.is_some() && user.name.as_deref() == Some("Ana"));

    // A later link goes to the board, and posting the form again with it
    // changes nothing.
    let again = use_link(&h, &link_for(&h, email, "maintainer").await).await;
    assert_eq!(again.headers()["location"], "/");
    let later = cookie_of(&again);
    let replay = "password=another+long+passphrase&again=another+long+passphrase";
    assert_eq!(
        post_form(&h, "/welcome/account", &later, replay).await,
        StatusCode::SEE_OTHER
    );
    assert_eq!(h.state.meta.password_of(&user.id).unwrap(), set);
    let gone = get(&h, "/welcome/account", Some(&later), false).await;
    assert_eq!(gone.headers()["location"], "/");
    // The admin-token session has no account to create here.
    let owner = login_cookie(&h).await;
    let r = get(&h, "/welcome/account", Some(&owner), false).await;
    assert_eq!(r.headers()["location"], "/");
}
