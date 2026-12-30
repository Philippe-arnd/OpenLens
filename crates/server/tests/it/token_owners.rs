//! API tokens belong to a team member (#807, D-127): bounded by the
//! owner's rights, and the owner's state wins at every use.

use super::team::api_as;
use super::*;

const FLAG: &str = r#"{"key":"beta","enabled":false,"rollout":0}"#;

#[tokio::test]
async fn a_token_follows_its_owner() {
    let h = harness();
    let meta = &h.state.meta;
    meta.create_project("Shop", None).unwrap();
    let ann = meta
        .upsert_user(
            "ann@example.org",
            "maintainer",
            Some(&["default".to_owned(), "shop".to_owned()]),
        )
        .unwrap();
    // #844: a viewer may own a read token only.
    meta.upsert_user("vic@example.org", "viewer", Some(&["default".to_owned()]))
        .unwrap();
    let (s, _) = api_as(
        &h,
        "POST",
        "/api/tokens",
        "adm_test",
        r#"{"scope":"write","projects":["default"],"owner":"vic@example.org"}"#,
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "a viewer's write token");
    // Out of the owner's rights, or no such owner: refused.
    for body in [
        r#"{"scope":"write","projects":["elsewhere"],"owner":"ann@example.org"}"#,
        r#"{"scope":"write","owner":"ann@example.org"}"#,
        r#"{"scope":"admin","projects":["default"],"owner":"ann@example.org"}"#,
        r#"{"scope":"read","owner":"nobody"}"#,
    ] {
        let (s, _) = api_as(&h, "POST", "/api/tokens", "adm_test", body).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{body}");
    }
    // An App maintainer holds a write token on their projects (#844).
    let (s, v) = api_as(
        &h,
        "POST",
        "/api/tokens",
        "adm_test",
        r#"{"scope":"write","projects":["default","shop"],"label":"wiring","owner":"ann@example.org"}"#,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let token = v["token"].as_str().unwrap().to_owned();
    assert_eq!(v["info"]["owner"], ann.id.as_str());
    let flags = "/api/projects/default/flags/beta";
    assert_eq!(
        api_as(&h, "PUT", flags, &token, FLAG).await.0,
        StatusCode::OK
    );
    assert_eq!(
        api_as(&h, "PUT", "/api/projects/other/flags/beta", &token, FLAG)
            .await
            .0,
        StatusCode::FORBIDDEN
    );

    // Disabled: 401; enabled again: it works.
    meta.set_user_disabled(&ann.id, true).unwrap();
    assert_eq!(
        api_as(&h, "PUT", flags, &token, FLAG).await.0,
        StatusCode::UNAUTHORIZED
    );
    meta.set_user_disabled(&ann.id, false).unwrap();
    assert_eq!(
        api_as(&h, "PUT", flags, &token, FLAG).await.0,
        StatusCode::OK
    );

    // Narrowed: the token refuses the project the owner lost.
    meta.upsert_user("ann@example.org", "maintainer", Some(&["shop".to_owned()]))
        .unwrap();
    assert_eq!(
        api_as(&h, "PUT", flags, &token, FLAG).await.0,
        StatusCode::FORBIDDEN
    );
    // Made a viewer: the write token reads only (#844), until an admin
    // makes them an App maintainer again.
    meta.upsert_user("ann@example.org", "viewer", Some(&["shop".to_owned()]))
        .unwrap();
    let shop = "/api/projects/shop/flags/beta";
    assert_eq!(
        api_as(&h, "PUT", shop, &token, FLAG).await.0,
        StatusCode::FORBIDDEN
    );
    // The list marks it, for Administration → API tokens.
    let (_, v) = api_as(&h, "GET", "/api/tokens", "adm_test", "").await;
    let listed = v["tokens"].as_array().unwrap();
    assert!(
        listed
            .iter()
            .any(|t| t["owner"] == ann.id.as_str() && t["reads_only"] == true)
    );
    assert_eq!(
        api_as(&h, "GET", "/api/projects", &token, "").await.0,
        StatusCode::OK
    );
    meta.upsert_user("ann@example.org", "maintainer", Some(&["shop".to_owned()]))
        .unwrap();
    assert_eq!(
        api_as(&h, "PUT", shop, &token, FLAG).await.0,
        StatusCode::OK
    );

    // The list by owner holds it, with who owns it.
    let (s, v) = api_as(
        &h,
        "GET",
        "/api/tokens?owner=ann%40example.org",
        "adm_test",
        "",
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let listed = v["tokens"].as_array().unwrap();
    assert!(!listed.is_empty());
    assert!(listed.iter().all(|t| t["owner"] == ann.id.as_str()));

    // Removed: the token is gone.
    assert!(meta.delete_user(&ann.id).unwrap());
    assert_eq!(
        api_as(&h, "PUT", flags, &token, FLAG).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert!(meta.api_tokens().unwrap().is_empty());
}

/// An App maintainer's token creates a project (#844, D-134): it joins
/// the maintainer's projects and the token's, and the same token wires
/// it; any other project-limited token is still refused `init`.
#[tokio::test]
async fn an_app_maintainers_token_creates_a_project_it_then_wires() {
    let h = harness();
    let meta = &h.state.meta;
    let mia = meta
        .upsert_user(
            "mia@example.org",
            "maintainer",
            Some(&["default".to_owned()]),
        )
        .unwrap();
    let (s, v) = api_as(
        &h,
        "POST",
        "/api/tokens",
        "adm_test",
        r#"{"scope":"write","projects":["default"],"owner":"mia@example.org"}"#,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let token = v["token"].as_str().unwrap().to_owned();
    let (s, made) = api_as(&h, "POST", "/api/projects", &token, r#"{"name":"Shop"}"#).await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    let id = made["id"].as_str().unwrap().to_owned();
    let user = meta.user(&mia.id).unwrap().unwrap();
    assert!(user.projects.unwrap().contains(&id));
    let flags = format!("/api/projects/{id}/flags/beta");
    assert_eq!(
        api_as(&h, "PUT", &flags, &token, FLAG).await.0,
        StatusCode::OK
    );
    // An admin's token limited to one project: still no `init`.
    let (s, v) = api_as(
        &h,
        "POST",
        "/api/tokens",
        "adm_test",
        r#"{"scope":"write","projects":["default"]}"#,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let limited = v["token"].as_str().unwrap().to_owned();
    let (s, _) = api_as(&h, "POST", "/api/projects", &limited, r#"{"name":"Other"}"#).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}
