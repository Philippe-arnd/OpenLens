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
            "{path}: instance settings"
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
    // A viewer gets the menu without the instance settings.
    let viewer = invite(
        &h,
        serde_json::json!({"email": format!("ana{}example.com", '\u{40}'), "role": "viewer", "projects": ["default", "journal"]}),
    )
    .await;
    let html = body_text(get(&h, "/projects", Some(&viewer), false).await).await;
    assert!(html.contains(r#"id="me-menu""#) && !html.contains(r#"href="/settings""#));
}
