//! Signing out ends the person's sessions on the server (SEC-G), not only
//! the cookie of the browser that signed out.

use super::*;

async fn sign_out(h: &Harness, cookie: &str) -> StatusCode {
    router(h.state.clone())
        .oneshot(
            Request::post("/logout")
                .header("cookie", cookie)
                .header("sec-fetch-site", "same-origin")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
        .status()
}

async fn works(h: &Harness, cookie: &str) -> bool {
    get(h, "/projects", Some(cookie), false).await.status() == StatusCode::OK
}

fn member(local: &str) -> serde_json::Value {
    serde_json::json!({"email": format!("{local}{}example.com", '\u{40}'), "role": "admin"})
}

#[tokio::test]
async fn a_cookie_captured_before_sign_out_is_refused_after_it() {
    let h = harness();
    let ana = invite(&h, member("ana")).await;
    let ana_phone = invite(&h, member("ana")).await;
    let bob = invite(&h, member("bob")).await;
    assert!(works(&h, &ana).await && works(&h, &ana_phone).await && works(&h, &bob).await);

    assert!(sign_out(&h, &ana).await.is_redirection());
    assert!(!works(&h, &ana).await, "the signed-out cookie, replayed");
    assert!(!works(&h, &ana_phone).await, "her other sessions end too");
    assert!(works(&h, &bob).await, "other people stay signed in");
    let audit = h.state.meta.audit_log(50).unwrap();
    assert!(audit.iter().any(|e| e.3 == "auth.signed_out"));

    // A new sign-in right after, even in the same second, works.
    let again = invite(&h, member("ana")).await;
    assert!(works(&h, &again).await);
}

#[tokio::test]
async fn the_owner_signing_out_ends_the_owner_sessions_only() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let other_owner = login_cookie(&h).await;
    let bob = invite(&h, member("bob")).await;

    assert!(sign_out(&h, &owner).await.is_redirection());
    assert!(!works(&h, &owner).await);
    assert!(!works(&h, &other_owner).await);
    assert!(works(&h, &bob).await);
    // The admin token still signs in.
    let again = login_cookie(&h).await;
    assert!(works(&h, &again).await);
}

#[tokio::test]
async fn signing_out_without_a_session_only_clears_the_cookie() {
    let h = harness();
    let bob = invite(&h, member("bob")).await;
    assert!(
        sign_out(&h, "ol_session=1.nobody.00")
            .await
            .is_redirection()
    );
    assert!(works(&h, &bob).await);
}

#[tokio::test]
async fn a_removed_members_cookie_does_not_open_a_later_account() {
    let h = harness();
    let boss = invite(&h, member("boss")).await;
    let old = invite(&h, member("bob")).await;
    assert!(works(&h, &old).await);
    let email = format!("bob{}example.com", '\u{40}');
    let id = h.state.meta.user_by_email(&email).unwrap().unwrap().id;
    assert!(h.state.meta.delete_user(&id).unwrap());
    assert!(!works(&h, &old).await);
    let new = invite(&h, member("bob")).await;
    assert!(works(&h, &new).await && works(&h, &boss).await);
    assert!(!works(&h, &old).await, "the cookie of the removed account");
}

#[tokio::test]
async fn a_session_is_refused_while_the_store_cannot_say_if_it_ended() {
    let h = harness();
    let owner = login_cookie(&h).await;
    assert!(works(&h, &owner).await);
    h.state.meta.lose_table_for_tests("settings").unwrap();
    let r = get(&h, "/projects", Some(&owner), false).await;
    assert_eq!(r.headers()["location"], "/login");
    // Nor does the server start as if nobody had been signed out.
    assert!(openlens_server::tokens::session_generation(&h.state.meta).is_err());
}
