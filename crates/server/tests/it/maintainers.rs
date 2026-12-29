//! App maintainers on *Get started* (#841 A, #844): their sign-in lands on
//! their own two steps, they make their own token, and they create and
//! wire their app's project.

use super::team::api_as;
use super::*;

#[tokio::test]
async fn an_app_maintainer_connects_their_agent_then_creates_their_app() {
    let h = harness();
    let owner = login_cookie(&h).await;
    // The admin's Get started offers both ways.
    let start = body_text(get(&h, "/setup", Some(&owner), false).await).await;
    assert!(start.contains("href=\"/setup/maintainers\"") && start.contains("Wire an app"));
    let invite_page = body_text(get(&h, "/setup/maintainers", Some(&owner), false).await).await;
    assert!(invite_page.contains("value=\"maintainer\""));

    // Invited with no project yet: they will create their app's.
    let mia = invite(
        &h,
        serde_json::json!({"email": format!("mia{}example.com", '\u{40}'), "role": "maintainer", "projects": []}),
    )
    .await;
    let home = get(&h, "/", Some(&mia), false).await;
    assert!(home.status().is_redirection());
    assert_eq!(home.headers()["location"], "/setup");
    let own = body_text(get(&h, "/setup", Some(&mia), false).await).await;
    assert!(own.contains("You are an App maintainer") && own.contains("Optional"));
    // #860 B: the admin's onboarding minus what only an admin does.
    assert!(!own.contains("Create a team member") && !own.contains("/setup/maintainers"));
    assert!(own.contains("No project shared with you yet"));
    let (status, page) = post_form_body(&h, "/setup/agent", &mia, "label=mia").await;
    assert_eq!(status, StatusCode::OK);
    let token = page
        .split("Bearer ")
        .nth(1)
        .and_then(|t| {
            t.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .next()
        })
        .unwrap()
        .to_owned();
    assert!(token.starts_with("olt_"), "{token}");
    let t = h
        .state
        .meta
        .api_tokens()
        .unwrap()
        .into_iter()
        .find(|t| t.label == "mia")
        .unwrap();
    assert_eq!(t.scope, "write");
    let hers = h
        .state
        .meta
        .user_by_email(&format!("mia{}example.com", '\u{40}'))
        .unwrap()
        .unwrap();
    assert_eq!(t.owner, Some(hers.id));
    assert_eq!(
        t.projects.as_deref(),
        Some(&[][..]),
        "only what they create"
    );

    // Their agent creates the project; it is theirs and the token's.
    let (status, made) = api_as(&h, "POST", "/api/projects", &token, r#"{"name":"Shop"}"#).await;
    assert!(status.is_success(), "{status} {made}");
    let id = made["id"].as_str().unwrap().to_owned();
    let page = get(&h, &format!("/p/{id}/setup"), Some(&mia), false).await;
    assert_eq!(page.status(), StatusCode::OK);
    // Their agent called: the sign-in no longer lands on Get started.
    let home = get(&h, "/", Some(&mia), false).await;
    assert_ne!(
        home.headers().get("location").map(|v| v.to_str().unwrap()),
        Some("/setup")
    );

    // From the dashboard too: Connect an app adds the project to theirs.
    let status = post_form(
        &h,
        "/setup/app",
        &mia,
        "name=Blog&rows=2&url0=https%3A%2F%2Fblog.example.com&env0=production",
    )
    .await;
    assert!(status.is_redirection(), "{status}");
    let user = h
        .state
        .meta
        .user_by_email(&format!("mia{}example.com", '\u{40}'))
        .unwrap()
        .unwrap();
    assert_eq!(user.projects.map(|p| p.len()), Some(2));
    // #860 B: Projects offers them *New project*; their Get started lists
    // both projects with a link to each one's Setup progress.
    let projects = body_text(get(&h, "/projects", Some(&mia), false).await).await;
    assert!(projects.contains("href=\"/setup/app\""));
    let own = body_text(get(&h, "/setup", Some(&mia), false).await).await;
    assert!(own.contains("Projects shared with you") && own.contains("Blog"));
    assert!(own.contains(&format!("href=\"/p/{id}/setup\"")));
    // A viewer may do none of it, but has their own Get started (#860 C).
    let vic = invite(
        &h,
        serde_json::json!({"email": format!("vic{}example.com", '\u{40}'), "role": "viewer", "projects": ["default"]}),
    )
    .await;
    let theirs = get(&h, "/setup", Some(&vic), false).await;
    assert_eq!(theirs.status(), StatusCode::OK);
    let theirs = body_text(theirs).await;
    assert!(theirs.contains("Projects shared with you") && !theirs.contains("Blog"));
    let projects = body_text(get(&h, "/projects", Some(&vic), false).await).await;
    assert!(!projects.contains("href=\"/setup/app\""));
    for path in ["/setup/agent", "/setup/app"] {
        assert_eq!(
            get(&h, path, Some(&vic), false).await.status(),
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }
}
