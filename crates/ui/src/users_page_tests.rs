use super::*;

fn someone(role: &str, projects: Option<Vec<String>>) -> openlens_meta::User {
    openlens_meta::User {
        id: "u_1".into(),
        email: "vic".into(),
        role: role.into(),
        projects,
        created_at: "2026-12-01T00:00:00Z".into(),
        name: None,
        timezone: None,
        disabled: false,
        last_sign_in: Some("2026-12-01T09:00:00Z".into()),
        oidc_iss: None,
        oidc_sub: None,
    }
}

fn shops() -> Vec<(String, String)> {
    vec![
        ("shop".into(), "Shopfront".into()),
        ("back".into(), "Back office".into()),
    ]
}

fn edit(u: &openlens_meta::User) -> String {
    user_edit(&UserView {
        user: u,
        status: "active",
        expires: None,
        projects: &shops(),
        confirm: None,
        errors: &FormErrors::new(),
        tz: "UTC",
    })
    .into_string()
}

fn team(rows: &[UserRow<'_>], errors: &FormErrors, link: Option<NewLink<'_>>) -> String {
    users(&TeamView {
        rows,
        projects: &shops(),
        link,
        q: "",
        notice: None,
        errors,
        tz: "UTC",
    })
    .into_string()
}

fn row<'a>(user: &'a openlens_meta::User, status: &'a str) -> UserRow<'a> {
    UserRow {
        user,
        status,
        expires: None,
        tokens: 0,
        tokens_used: None,
    }
}

/// The page offers only what the server accepts: a maintainer is never given
/// every project (D-273).
#[test]
fn a_member_who_sees_no_project_is_told_what_their_role_accepts() {
    let every = r#"name="projects" value="*""#;
    for (role, star) in [("viewer", true), ("admin", true), ("maintainer", false)] {
        let html = edit(&someone(role, Some(Vec::new())));
        assert!(html.contains("They see no project now"), "{role}: {html}");
        assert_eq!(html.contains(every), star, "{role}: {html}");
        assert!(!html.contains(r#"value="shop" checked"#), "{role}");
    }
    // No list at all is every project, and a list shows itself.
    let html = edit(&someone("viewer", None));
    assert!(html.contains("None ticked: every project"), "{html}");
    assert!(!html.contains("They see no project now"), "{html}");
    let html = edit(&someone("viewer", Some(vec!["shop".to_owned()])));
    assert!(
        html.contains(every) && html.contains("they see no project"),
        "{html}"
    );
    let html = edit(&someone("maintainer", Some(vec!["shop".to_owned()])));
    assert!(html.contains(r#"value="shop" checked"#), "{html}");
    assert!(!html.contains(r#"value="back" checked"#), "{html}");
}

#[test]
fn a_line_says_the_person_and_its_menu_only_what_applies() {
    let none = FormErrors::new();
    let mut u = someone("viewer", Some(vec!["shop".to_owned()]));
    let html = team(&[row(&u, "active")], &none, None);
    assert!(html.contains("Shopfront") && html.contains("1 person"));
    assert!(html.contains("Reset the password") && html.contains("New sign-in link"));
    assert!(!html.contains("Unlink single sign-on") && !html.contains("Revoke the invitation"));
    let menu = &html[html.find("id=\"user-more-0\"").unwrap()..];
    let menu = &menu[..menu.find("</div>").unwrap()];
    assert!(
        menu.trim_end().ends_with("Remove from the team…</a>"),
        "{menu}"
    );
    assert!(menu.contains(r#"class="danger""#), "{menu}");
    u.oidc_sub = Some("one".into());
    let html = team(&[row(&u, "active")], &none, None);
    let dialog = crate::components::tests::dialog_of(&html, "unlink-0");
    assert!(dialog.contains("Their sessions end"), "{dialog}");
    u.last_sign_in = None;
    let html = team(&[row(&u, "invited")], &none, None);
    assert!(html.contains("0 people, 1 invited") && html.contains("Not yet"));
    assert!(html.contains("Revoke the invitation"));
    u.disabled = true;
    let html = team(&[row(&u, "disabled")], &none, None);
    assert!(html.contains("cannot sign in") && html.contains("Let them sign in again"));
    assert!(!html.contains("New sign-in link"));
}

#[test]
fn an_invitation_starts_as_a_viewer_and_a_refused_one_keeps_every_choice() {
    let html = team(&[], &FormErrors::new(), None);
    assert!(html.contains(r#"value="viewer" checked"#));
    assert_eq!(html.matches(" checked").count(), 1);
    assert!(html.contains("sees only the apps they create"));
    assert!(!html.contains("set alerts"));
    let er = FormErrors::field("invite-email", "invalid email")
        .keep("invite-email", "nope")
        .keep("invite-role", "maintainer")
        .keep("invite-projects", "back");
    let html = team(&[], &er, None);
    let dialog = crate::components::tests::dialog_of(&html, "invite");
    for kept in [
        r#"value="nope""#,
        r#"value="maintainer" checked"#,
        r#"value="back" checked"#,
    ] {
        assert!(dialog.contains(kept), "{kept}: {dialog}");
    }
}

#[test]
fn the_link_says_how_long_it_works() {
    for (hours, said) in [(168, "for 7 days"), (24, "for 24 hours")] {
        let link = NewLink {
            email: "vic",
            link: "https://lens.example.com/l/abc",
            hours,
        };
        let html = team(&[], &FormErrors::new(), Some(link));
        assert!(html.contains(said) && html.contains("does not send it"));
        assert!(html.contains("/l/abc<") && html.contains(crate::copy_tag()));
    }
}

/// Twenty people fit on the page; more need the search.
#[test]
fn the_search_comes_with_the_people() {
    let u = someone("viewer", None);
    let rows: Vec<UserRow<'_>> = (0..=ONE_SCREEN).map(|_| row(&u, "active")).collect();
    let none = FormErrors::new();
    assert!(!team(&rows[..ONE_SCREEN], &none, None).contains("Find someone"));
    assert!(team(&rows, &none, None).contains("Find someone"));
}
