//! *Administration*, Team (#1424): the boxes of the projects, and a refusal
//! that comes back on the page with what was typed.

use super::*;

fn email(name: &str) -> String {
    format!("{name}{}example.com", '\u{40}')
}

fn encoded(name: &str) -> String {
    format!("{name}%40example.com")
}

/// The stored role and projects of `name`.
fn stored(h: &Harness, name: &str) -> (String, Option<Vec<String>>) {
    let u = h.state.meta.user_by_email(&email(name)).unwrap().unwrap();
    (u.role, u.projects)
}

#[tokio::test]
async fn the_boxes_ticked_are_the_projects_they_see() {
    let h = harness();
    h.state.meta.create_project("Shop", None).unwrap();
    h.state.meta.create_project("Back", None).unwrap();
    let owner = login_cookie(&h).await;
    let list = |ids: &[&str]| Some(ids.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
    for (name, form, want) in [
        (
            "ada",
            "role=viewer&projects=shop&projects=back",
            list(&["shop", "back"]),
        ),
        ("bob", "role=viewer", None),
        ("cat", "role=maintainer", list(&[])),
        ("dan", "role=viewer&projects=*", None),
    ] {
        let body = format!("email={}&{form}", encoded(name));
        let (status, html) = post_form_body(&h, "/users", &owner, &body).await;
        assert_eq!(status, StatusCode::OK, "{name}");
        assert!(
            html.contains("for 7 days") && html.contains("/l/"),
            "{name}"
        );
        let mut seen = stored(&h, name).1;
        if let Some(s) = &mut seen {
            s.sort_by_key(|p| p != "shop");
        }
        assert_eq!(seen, want, "{name}");
    }
    // Taking the last project away opens none of the others; only `*` does.
    let ada = h.state.meta.user_by_email(&email("ada")).unwrap().unwrap();
    for (form, want) in [("", list(&[])), ("&projects=*", None)] {
        let body = format!("name=Ada&email={}&role=viewer{form}", encoded("ada"));
        let uri = format!("/users/{}", ada.id);
        assert_eq!(
            post_form(&h, &uri, &owner, &body).await,
            StatusCode::SEE_OTHER
        );
        assert_eq!(stored(&h, "ada").1, want, "{form}");
    }
    // The link is shown on that one page only.
    let html = body_text(get(&h, "/users", Some(&owner), false).await).await;
    assert!(
        !html.contains("/l/") && html.contains("0 people, 4 invited"),
        "{html}"
    );
}

#[tokio::test]
async fn a_refused_change_comes_back_on_the_page_of_the_person() {
    let h = harness();
    let who = serde_json::json!({"email": email("ana"), "role": "admin"});
    invite(&h, who).await;
    let owner = login_cookie(&h).await;
    let id = h
        .state
        .meta
        .user_by_email(&email("ana"))
        .unwrap()
        .unwrap()
        .id;
    let page = format!("/users/{id}");
    // The last admin stays an admin.
    let body = format!("name=Ana+B&email={}&role=viewer", encoded("ana"));
    let (status, html) = post_form_body(&h, &page, &owner, &body).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(html.contains("id=\"user-role-error\""), "{html}");
    assert!(html.contains("value=\"Ana B\"") && html.contains("value=\"viewer\" checked"));
    assert_eq!(stored(&h, "ana").0, "admin");
    // And is neither removed nor disabled: the page says why.
    let confirm = format!("confirm={}", encoded("ana"));
    for (action, body) in [("delete", confirm.as_str()), ("disable", "")] {
        let uri = format!("{page}/{action}");
        let (status, html) = post_form_body(&h, &uri, &owner, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{action}");
        assert!(
            html.contains("error-summary") && html.contains("last admin"),
            "{action}"
        );
        assert!(html.contains("id=\"access-h\""), "{action}: on their page");
    }
}
