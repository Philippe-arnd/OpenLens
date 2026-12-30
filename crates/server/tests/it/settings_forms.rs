//! The forms of the project settings (#1416): each one is shown to those
//! its route accepts, and to nobody else.

use super::access::accepts;
use super::*;

const TABS: [&str; 6] = [
    "",
    "/install",
    "/alerts",
    "/sharing",
    "/environments",
    "/data",
];

/// Where the forms of a page post, in the page's own part.
fn posts(html: &str) -> std::collections::BTreeSet<String> {
    let main = html.split("<main").nth(1).unwrap_or_default();
    main.split("<form")
        .skip(1)
        .filter_map(|f| f.split('>').next())
        .filter(|tag| tag.contains("method=\"post\""))
        .filter_map(|tag| tag.split("action=\"").nth(1)?.split('"').next())
        .map(str::to_owned)
        .collect()
}

#[tokio::test]
async fn a_form_is_shown_if_and_only_if_its_route_takes_the_role() {
    let h = harness();
    let meta = &h.state.meta;
    // Rows with a form of their own.
    let hosts = r#"{"rules":[{"host":"old.example.com","env":"staging"}],"aliases":[{"from":"live","to":"production"}],"monitors":[{"env":"staging","url":"https://staging.example.com","level":"log"}]}"#;
    meta.set_project_setting("default", "environments", hosts)
        .unwrap();
    let owner = login_cookie(&h).await;
    let mut people = vec![("admin", owner.clone())];
    for role in ["maintainer", "viewer"] {
        let email = format!("{role}{}example.com", '\u{40}');
        let who = serde_json::json!({"email": email, "role": role, "projects": ["default"]});
        people.push((role, invite(&h, who).await));
    }
    for tab in TABS {
        let uri = format!("/p/default/settings{tab}");
        let every = posts(&body_text(get(&h, &uri, Some(&owner), false).await).await);
        // *Data* deletes in a dialog of its own, and exports with a GET.
        assert!(
            !every.is_empty() || matches!(tab, "/data" | "/install"),
            "{tab}"
        );
        for (role, cookie) in &people {
            let r = get(&h, &uri, Some(cookie), false).await;
            assert_eq!(r.status(), StatusCode::OK, "{tab} as {role}");
            let shown = posts(&body_text(r).await);
            for action in every.union(&shown) {
                assert_eq!(
                    shown.contains(action),
                    accepts("POST", action, role),
                    "{tab}: {action} as {role}"
                );
            }
        }
    }
}

/// The dialogs `?confirm=` opens are forms too.
#[tokio::test]
async fn a_dialog_that_changes_the_project_opens_for_an_admin_only() {
    let h = harness();
    let email = format!("m{}example.com", '\u{40}');
    let who = serde_json::json!({"email": email, "role": "maintainer", "projects": ["default"]});
    let maintainer = invite(&h, who).await;
    let owner = login_cookie(&h).await;
    for page in [
        "install?confirm=rotate",
        "data?confirm=delete",
        "data?confirm=erase-data",
    ] {
        let uri = format!("/p/default/settings/{page}");
        let of = |cookie: String| {
            let (h, uri) = (&h, &uri);
            async move { posts(&body_text(get(h, uri, Some(&cookie), false).await).await) }
        };
        let (admins, others) = (of(owner.clone()).await, of(maintainer.clone()).await);
        assert!(!admins.is_empty(), "{page}");
        assert!(others.is_empty(), "{page}: {others:?}");
    }
}

/// The deploy hook opens in place on its own form, for those who may wire the
/// app: its route takes them, and not a viewer (#1369).
#[tokio::test]
async fn the_deploy_hook_opens_for_those_its_route_takes() {
    let h = harness();
    let action = "/p/default/releases/hook";
    let mut people = vec![("admin", login_cookie(&h).await)];
    for role in ["maintainer", "viewer"] {
        let email = format!("{role}{}example.com", '\u{40}');
        let who = serde_json::json!({"email": email, "role": role, "projects": ["default"]});
        people.push((role, invite(&h, who).await));
    }
    for (role, cookie) in &people {
        for (query, open) in [("", false), ("?edit=deploy-hook", true)] {
            let uri = format!("/p/default/settings/install{query}");
            let shown = posts(&body_text(get(&h, &uri, Some(cookie), false).await).await);
            let expected = open && accepts("POST", action, role);
            assert_eq!(shown.contains(action), expected, "{uri} as {role}");
            if *role == "viewer" {
                assert!(shown.is_empty(), "{uri}: {shown:?}");
            }
        }
    }
}
