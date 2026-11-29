//! API tokens belong to a team member (#807, D-127): bounded by the
//! owner's rights at creation and at every use; the owner's state wins.

use openlens_meta::{Meta, OWNER};

fn ids(p: &[&str]) -> Vec<String> {
    p.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn a_token_stays_within_its_owners_rights_when_made_and_assigned() {
    let m = Meta::in_memory().unwrap();
    let viewer = m
        .upsert_user("ann@example.org", "viewer", Some(&ids(&["a"])))
        .unwrap();
    // No such member.
    assert!(m.create_api_token("read", None, "x", "nobody").is_err());
    // A project the owner does not see, or every project.
    assert!(
        m.create_api_token("write", Some(&ids(&["b"])), "x", &viewer.id)
            .is_err()
    );
    assert!(m.create_api_token("read", None, "x", &viewer.id).is_err());
    // An admin token needs an admin owner.
    assert!(
        m.create_api_token("admin", Some(&ids(&["a"])), "x", &viewer.id)
            .is_err()
    );
    // A viewer may hold a read token only (#844, D-134)...
    assert!(
        m.create_api_token("write", Some(&ids(&["a"])), "wiring", &viewer.id)
            .is_err()
    );
    // ...an App maintainer a write token on their project.
    m.upsert_user("ann@example.org", "maintainer", Some(&ids(&["a"])))
        .unwrap();
    let (t, _) = m
        .create_api_token("write", Some(&ids(&["a"])), "wiring", &viewer.id)
        .unwrap();
    assert_eq!(t.owner.as_deref(), Some(viewer.id.as_str()));
    // Made a viewer again, their write token is counted (the start log).
    assert_eq!(m.viewer_write_tokens().unwrap(), 0);
    m.upsert_user("ann@example.org", "viewer", Some(&ids(&["a"])))
        .unwrap();
    assert_eq!(m.viewer_write_tokens().unwrap(), 1);
    // Assigning follows the same bounds.
    let (all, _) = m.create_api_token("write", None, "ci", OWNER).unwrap();
    assert!(m.assign_api_token(&all.id, &viewer.id).is_err());
    assert!(m.assign_api_token(&t.id, OWNER).unwrap().is_some());
    assert!(m.assign_api_token("tok_none", OWNER).unwrap().is_none());
    // A disabled member gets no new token.
    m.set_user_disabled(&viewer.id, true).unwrap();
    assert!(
        m.create_api_token("read", Some(&ids(&["a"])), "x", &viewer.id)
            .is_err()
    );
}

#[test]
fn the_owners_state_wins_at_every_use() {
    let m = Meta::in_memory().unwrap();
    // Another enabled admin, so the member below may be disabled.
    m.upsert_user("boss@example.org", "admin", None).unwrap();
    let u = m.upsert_user("bob@example.org", "admin", None).unwrap();
    let (_, plain) = m.create_api_token("admin", None, "ops", &u.id).unwrap();
    assert!(m.api_token(&plain, None).unwrap().is_some());

    // Disabled: refused; enabled again: it works.
    m.set_user_disabled(&u.id, true).unwrap();
    assert!(m.api_token(&plain, None).unwrap().is_none());
    m.set_user_disabled(&u.id, false).unwrap();
    assert!(m.api_token(&plain, None).unwrap().is_some());

    // Narrowed to one project, and no longer admin: the token follows.
    m.upsert_user("bob@example.org", "viewer", Some(&ids(&["a"])))
        .unwrap();
    let now = m.api_token(&plain, None).unwrap().unwrap();
    assert_eq!(now.projects, Some(ids(&["a"])));
    assert_ne!(now.scope, "admin");
    // The stored token is unchanged: widening the member again restores it.
    m.upsert_user("bob@example.org", "admin", None).unwrap();
    let back = m.api_token(&plain, None).unwrap().unwrap();
    assert_eq!(back.projects, None);
    assert_eq!(back.scope, "admin");

    // Removed: their tokens go with them.
    assert!(m.delete_user(&u.id).unwrap());
    assert!(m.api_token(&plain, None).unwrap().is_none());
    assert!(
        m.api_tokens()
            .unwrap()
            .iter()
            .all(|t| t.owner.as_deref() != Some(u.id.as_str()))
    );
}

/// #844 (D-134): a store made before App maintainers refused the role in
/// a `CHECK`; opening it rebuilds `users` once, keeping every member.
#[test]
fn a_store_made_before_app_maintainers_takes_them_and_keeps_its_members() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("meta.db");
    let old = rusqlite::Connection::open(&path).unwrap();
    old.execute_batch(
        "CREATE TABLE users (
          id TEXT PRIMARY KEY,
          email TEXT NOT NULL UNIQUE,
          role TEXT NOT NULL CHECK (role IN ('admin', 'viewer')),
          projects TEXT,
          created_at TEXT NOT NULL
        );
        INSERT INTO users VALUES ('ann', 'ann@example.org', 'viewer', 'a', '2026-01-01T00:00:00Z');",
    )
    .unwrap();
    drop(old);
    let m = Meta::open(&path).unwrap();
    let ann = m.user("ann").unwrap().unwrap();
    assert_eq!(
        (ann.email.as_str(), ann.role.as_str()),
        ("ann@example.org", "viewer")
    );
    let mia = m
        .upsert_user("mia@example.org", "maintainer", Some(&ids(&["a"])))
        .unwrap();
    assert_eq!(mia.role, "maintainer");
    // Reopening runs nothing more and keeps both.
    drop(m);
    let m = Meta::open(&path).unwrap();
    assert!(m.user("ann").unwrap().is_some() && m.user(&mia.id).unwrap().is_some());
}
