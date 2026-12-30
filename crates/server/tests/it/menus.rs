//! The sidebar outside a project (#843): pages with no project keep the
//! account menu, and every page links back to the projects.

use super::*;

#[tokio::test]
async fn pages_without_a_project_keep_the_account_menu_and_a_projects_entry() {
    let h = harness();
    let cookie = login_cookie(&h).await;
    h.state.meta.create_project("Journal", None).unwrap();
    for path in ["/projects", "/portfolio", "/setup"] {
        let html = body_text(get(&h, path, Some(&cookie), false).await).await;
        assert!(html.contains(r#"id="me-menu""#), "{path}: account menu");
        assert!(
            html.contains(r#"href="/settings""#),
            "{path}: administration"
        );
        assert!(
            html.contains(r#"href="/projects" title="Projects""#),
            "{path}"
        );
    }
    let html = body_text(get(&h, "/projects", Some(&cookie), false).await).await;
    assert!(html.contains(r#"href="/projects" title="Projects" aria-current="page""#));
    let board = body_text(get(&h, "/p/journal/settings", Some(&cookie), false).await).await;
    assert!(board.contains(r#"href="/projects" title="Projects""#));
    assert!(!board.contains(r#"href="/projects" title="Projects" aria-current"#));
    assert!(
        board.contains(r#"<a href="/p/default">"#),
        "the other project"
    );
    // A viewer gets the menu without Administration.
    let viewer = invite(
        &h,
        serde_json::json!({"email": format!("ana{}example.com", '\u{40}'), "role": "viewer", "projects": ["default", "journal"]}),
    )
    .await;
    let html = body_text(get(&h, "/projects", Some(&viewer), false).await).await;
    assert!(html.contains(r#"id="me-menu""#) && !html.contains(r#"href="/settings""#));
    // Nor, in the project switch, a project they may not open (#1305).
    h.state.meta.create_project("Secret plans", None).unwrap();
    let html = body_text(get(&h, "/p/default/settings", Some(&viewer), false).await).await;
    assert!(html.contains(r#"<a href="/p/journal">"#), "{html}");
    assert!(!html.contains("Secret plans"), "{html}");
}

/// #897: the account button names the person signed in, with their
/// initial; the admin token (no account) keeps "Account".
#[tokio::test]
async fn the_account_button_names_the_person_signed_in() {
    let h = harness();
    let email = format!("ana{}example.com", '\u{40}');
    let viewer = invite(
        &h,
        serde_json::json!({"email": email, "role": "viewer", "projects": ["default"]}),
    )
    .await;
    let user = h.state.meta.user_by_email(&email).unwrap().unwrap();
    let projects = vec!["default".to_owned()];
    h.state
        .meta
        .update_user(
            &user.id,
            Some("Ana Lima"),
            &email,
            "viewer",
            Some(&projects),
        )
        .unwrap();
    let html = body_text(get(&h, "/projects", Some(&viewer), false).await).await;
    assert!(html.contains("Ana Lima") && html.contains(">A</span>"));
    let owner = login_cookie(&h).await;
    let html = body_text(get(&h, "/projects", Some(&owner), false).await).await;
    assert!(!html.contains("Ana Lima"));
}

/// #1307: the pages say the names people read, Home and Churn, and none of
/// the older ones. The palette still finds a page by its older name, which it
/// keeps in small letters.
#[tokio::test]
async fn the_main_pages_say_the_new_names_only() {
    let h = harness();
    let (status, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    for page in [
        "/p/default",
        "/p/default/actions",
        "/p/default/ask",
        "/p/default/releases",
        "/p/default/live",
        "/p/default/errors",
        "/p/default/events",
        "/p/default/audience",
        "/p/default/retention",
        "/p/default/churn",
        "/p/default/features",
        "/p/default/map",
        "/p/default/goals",
        "/p/default/digest",
        "/p/default/setup",
        "/p/default/settings",
        "/p/default/settings/sharing",
        "/projects",
        "/portfolio",
        "/setup",
    ] {
        let r = get(&h, page, Some(&owner), false).await;
        assert_eq!(r.status(), StatusCode::OK, "{page}");
        let html = body_text(r).await;
        for old in ["Focus board", "Churn rate", "churn rate", "Task completion"] {
            assert!(!html.contains(old), "{page} says {old}");
        }
    }
    let home = body_text(get(&h, "/p/default", Some(&owner), false).await).await;
    assert!(home.contains("<title>Home · "), "{home}");
    assert!(home.contains("<h1>Home</h1>"), "{home}");
}
