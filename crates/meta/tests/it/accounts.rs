//! Team accounts: their ids, the last admin, their links, and the projects
//! they are limited to (D-273).

use openlens_meta::{Meta, OWNER, UserChange};

fn email(local: &str) -> String {
    format!("{local}{}example.org", '\u{40}')
}

fn ids(p: &[&str]) -> Vec<String> {
    p.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn an_id_is_never_used_twice() {
    let m = Meta::in_memory().unwrap();
    m.upsert_user(&email("boss"), "admin", None).unwrap();
    let ann = m.upsert_user(&email("ann"), "viewer", None).unwrap();
    // Her email changes; someone else is then invited with the first one.
    m.update_user(&ann.id, None, &email("ann.b"), "viewer", None)
        .unwrap()
        .unwrap();
    let other = m.upsert_user(&email("ann"), "viewer", None).unwrap();
    assert_ne!(other.id, ann.id);
    // Two emails that start with the same 40 characters.
    let long = "a".repeat(45);
    let one = m.upsert_user(&email(&format!("{long}1")), "viewer", None);
    let two = m.upsert_user(&email(&format!("{long}2")), "viewer", None);
    assert_ne!(one.unwrap().id, two.unwrap().id);
    // Removed, then invited again.
    assert!(m.delete_user(&ann.id).unwrap());
    let back = m.upsert_user(&email("ann.b"), "viewer", None).unwrap();
    assert_ne!(back.id, ann.id);
}

#[test]
fn an_invite_neither_demotes_the_last_admin_nor_reaches_a_disabled_member() {
    let m = Meta::in_memory().unwrap();
    let ann = m.upsert_user(&email("ann"), "admin", None).unwrap();
    assert!(m.upsert_user(&email("ann"), "viewer", None).is_err());
    assert_eq!(m.user(&ann.id).unwrap().unwrap(), ann);
    // A refused name changes nothing either.
    let long = "x".repeat(81);
    let refused = m.invite_user(&email("bob"), Some(&long), "admin", None);
    assert!(refused.is_err() && m.user_by_email(&email("bob")).unwrap().is_none());
    let bob = m
        .invite_user(&email("bob"), Some(" Bob "), "admin", None)
        .unwrap();
    assert_eq!(bob.name.as_deref(), Some("Bob"));
    // Two admins: one may step down, and keeps the name they had.
    let bob = m.upsert_user(&email("bob"), "viewer", None).unwrap();
    assert_eq!(
        (bob.role.as_str(), bob.name.as_deref()),
        ("viewer", Some("Bob"))
    );
    m.set_user_disabled(&bob.id, true).unwrap();
    assert!(m.upsert_user(&email("bob"), "admin", None).is_err());
    assert!(m.create_login_link_for(Some(&bob.id), 600).is_err());
    assert_eq!(m.user(&bob.id).unwrap().unwrap().role, "viewer");
}

#[test]
fn a_refused_change_is_not_stored_in_part() {
    let m = Meta::in_memory().unwrap();
    let ann = m.upsert_user(&email("ann"), "admin", None).unwrap();
    let new = email("new");
    let change = UserChange {
        name: Some("Ann"),
        email: &new,
        role: "admin",
        projects: None,
        disabled: Some(true),
        timezone: Some("Europe/Paris"),
        unlink_at: None,
    };
    assert!(m.change_user(&ann.id, &change).is_err());
    assert_eq!(m.user(&ann.id).unwrap().unwrap(), ann);
    let change = UserChange {
        disabled: None,
        ..change
    };
    let now = m.change_user(&ann.id, &change).unwrap().unwrap();
    assert_eq!(
        (now.email, now.timezone.as_deref()),
        (new.clone(), Some("Europe/Paris"))
    );
    assert!(m.change_user("nobody", &change).unwrap().is_none());
}

#[test]
fn a_password_reset_ends_the_links_made_before_it() {
    let m = Meta::in_memory().unwrap();
    let ann = m.upsert_user(&email("ann"), "viewer", None).unwrap();
    let bob = m.upsert_user(&email("bob"), "viewer", None).unwrap();
    let old = m.create_login_link_for(Some(&ann.id), 600).unwrap();
    let his = m.create_login_link_for(Some(&bob.id), 600).unwrap();
    assert!(m.clear_password(&ann.id, 1).unwrap());
    let new = m.create_login_link_for(Some(&ann.id), 600).unwrap();
    assert_eq!(m.consume_login_link(&old).unwrap(), None);
    assert_eq!(m.consume_login_link(&new).unwrap(), Some(Some(ann.id)));
    assert_eq!(m.consume_login_link(&his).unwrap(), Some(Some(bob.id)));
}

#[test]
fn a_deleted_project_leaves_every_list_and_what_was_kept_of_it() {
    let m = Meta::in_memory().unwrap();
    let pay = m.create_project("Pay", None).unwrap().id;
    let only = m
        .upsert_user(&email("ann"), "viewer", Some(&ids(&["pay"])))
        .unwrap();
    let both = m
        .upsert_user(&email("bob"), "viewer", Some(&ids(&["pay", "pay-2"])))
        .unwrap();
    let all = m.upsert_user(&email("boss"), "admin", None).unwrap();
    let (_, token) = m
        .create_api_token("read", Some(&ids(&["pay"])), "x", OWNER)
        .unwrap();
    m.forget(&pay, &ids(&["u1"])).unwrap();
    assert!(m.is_forgotten(&pay, "u1").unwrap());

    assert!(m.delete_project(&pay).unwrap());
    assert_eq!(m.create_project("Pay", None).unwrap().id, pay);
    let sees = |id: &str| m.user(id).unwrap().unwrap().projects;
    assert_eq!(sees(&only.id), Some(Vec::new()), "none, not every project");
    assert_eq!(sees(&both.id), Some(ids(&["pay-2"])));
    assert_eq!(sees(&all.id), None);
    let token = m.api_token(&token, None).unwrap().unwrap();
    assert_eq!(token.projects, Some(Vec::new()));
    assert!(!m.is_forgotten(&pay, "u1").unwrap());
    // Deleting what does not exist touches no list.
    assert!(!m.delete_project("pay-2").unwrap());
    assert_eq!(sees(&both.id), Some(ids(&["pay-2"])));
}
