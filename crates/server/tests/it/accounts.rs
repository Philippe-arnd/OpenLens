//! Accounts and project lists (D-273): a change is stored whole or not at
//! all, a new project joins its creator's list, and a deleted project leaves
//! every list.

use super::team::api_as;
use super::*;

fn email(local: &str) -> String {
    format!("{local}{}example.com", '\u{40}')
}

fn audited(h: &Harness, action: &str) -> usize {
    let log = h.state.meta.audit_log(100).unwrap();
    log.iter().filter(|e| e.3 == action).count()
}

#[tokio::test]
async fn a_refused_change_of_a_user_stores_nothing() {
    let h = harness();
    let ann = h
        .state
        .meta
        .upsert_user(&email("ann"), "admin", None)
        .unwrap();
    let uri = format!("/api/users/{}", ann.id);
    let body = serde_json::json!({"email": email("other"), "disabled": true}).to_string();
    let (s, v) = api_as(&h, "PATCH", &uri, "adm_test", &body).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert_eq!(h.state.meta.user(&ann.id).unwrap().unwrap(), ann);
    // With another admin the same change is stored, all of it.
    h.state
        .meta
        .upsert_user(&email("bob"), "admin", None)
        .unwrap();
    let (s, v) = api_as(&h, "PATCH", &uri, "adm_test", &body).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let now = h.state.meta.user(&ann.id).unwrap().unwrap();
    assert!(now.disabled && now.email == email("other"));
    // No link for someone who may not sign in.
    let ask = serde_json::json!({"email": email("other")}).to_string();
    let (s, v) = api_as(&h, "POST", "/api/login-links", "adm_test", &ask).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
}

/// An admin unlinks the account at the provider, from the page or the API,
/// and keeps the member.
#[tokio::test]
async fn a_member_is_unlinked_from_their_provider() {
    let h = harness();
    let meta = &h.state.meta;
    let owner = login_cookie(&h).await;
    let member = invite(
        &h,
        serde_json::json!({"email": email("ann"), "role": "viewer"}),
    )
    .await;
    let ann = meta.user_by_email(&email("ann")).unwrap().unwrap();
    let bound = || {
        let user = meta.user(&ann.id).unwrap().unwrap();
        user.oidc_sub.is_some() || user.oidc_iss.is_some()
    };
    let bind = |sub: &str| meta.bind_oidc_subject(&ann.id, "https://idp.example", sub);
    assert!(bind("one").unwrap() && bound());
    let page = format!("/users/{}/unlink", ann.id);
    assert_ne!(
        post_form(&h, &page, &member, "").await,
        StatusCode::SEE_OTHER
    );
    assert!(bound(), "admins only");
    let done = post_form(&h, &page, &owner, "").await;
    assert_eq!((done, bound()), (StatusCode::SEE_OTHER, false));
    assert_eq!(audited(&h, "user.unlink"), 1);
    assert!(bind("two").unwrap() && bound());
    let api = format!("/api/users/{}", ann.id);
    for (body, after) in [("{}", true), (r#"{"unlink_sign_in":true}"#, false)] {
        let (s, v) = api_as(&h, "PATCH", &api, "adm_test", body).await;
        assert_eq!((s, bound()), (StatusCode::OK, after), "{v}");
    }
    let log = meta.audit_log(100).unwrap();
    let said = log
        .iter()
        .filter(|e| e.4.contains("single sign-on unlinked"));
    assert_eq!(said.count(), 1, "the log says it of that change alone");
}

#[tokio::test]
async fn a_sign_in_link_made_for_a_member_is_audited() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let ann = h
        .state
        .meta
        .upsert_user(&email("ann"), "viewer", None)
        .unwrap();
    assert_eq!(audited(&h, "user.link"), 0);
    let link = format!("/users/{}/link", ann.id);
    assert_eq!(post_form(&h, &link, &owner, "").await, StatusCode::OK);
    assert_eq!(audited(&h, "user.link"), 1);
}

#[tokio::test]
async fn an_admin_of_some_projects_opens_the_project_they_create() {
    let h = harness();
    let admin = invite(
        &h,
        serde_json::json!({"email": email("ann"), "role": "admin", "projects": ["default"]}),
    )
    .await;
    let app = "name=Blog&rows=2&url0=https%3A%2F%2Fblog.example.com&env0=production";
    for (uri, body, id) in [
        ("/setup/app", app, "blog"),
        ("/projects", "name=Shop", "shop"),
    ] {
        assert_eq!(
            post_form(&h, uri, &admin, body).await,
            StatusCode::SEE_OTHER
        );
        let page = get(&h, &format!("/p/{id}/setup"), Some(&admin), false).await;
        assert_eq!(page.status(), StatusCode::OK, "{uri}");
    }
}

#[tokio::test]
async fn a_project_created_again_under_the_same_name_starts_from_nothing() {
    let h = harness();
    let owner = login_cookie(&h).await;
    h.state.meta.create_project("Pay", None).unwrap();
    let vic = invite(
        &h,
        serde_json::json!({"email": email("vic"), "role": "viewer", "projects": ["pay"]}),
    )
    .await;
    let seen = get(&h, "/p/pay", Some(&vic), false).await.status();
    assert_eq!(seen, StatusCode::OK);
    let (s, v) = api_as(
        &h,
        "DELETE",
        "/api/projects/pay?confirm=pay",
        "adm_test",
        "",
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    h.state.meta.create_project("Pay", None).unwrap();
    let refused = get(&h, "/p/pay", Some(&vic), false).await.status();
    assert_eq!(refused, StatusCode::FORBIDDEN);

    // Saving their profile with the field left empty opens nothing; `*`
    // is every project.
    let id = h
        .state
        .meta
        .user_by_email(&email("vic"))
        .unwrap()
        .unwrap()
        .id;
    let uri = format!("/users/{id}");
    let page = body_text(get(&h, &uri, Some(&owner), false).await).await;
    assert!(page.contains("They see no project now"));
    for (projects, status) in [("", StatusCode::FORBIDDEN), ("*", StatusCode::OK)] {
        let form = format!("name=Vic&email=vic%40example.com&role=viewer&projects={projects}");
        assert_eq!(
            post_form(&h, &uri, &owner, &form).await,
            StatusCode::SEE_OTHER
        );
        let page = get(&h, "/p/pay", Some(&vic), false).await;
        assert_eq!(page.status(), status, "projects={projects:?}");
    }
}
