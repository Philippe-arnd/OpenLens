//! The note of a share link, and the form that makes one (#1408).

use openlens_meta::{Meta, MetaError, NewShareLink};
use rusqlite::Connection;

fn new<'a>(project: &'a str, note: &'a str, once: Option<&'a str>) -> NewShareLink<'a> {
    NewShareLink {
        project,
        scope: "board",
        environment: "production",
        release: None,
        embed: None,
        expires_at: None,
        created_by: "owner",
        note,
        once,
    }
}

#[test]
fn a_form_sent_twice_makes_one_link() {
    let m = Meta::in_memory().unwrap();
    let (link, secret) = m
        .create_share_link(&new("shop", " For the partners ", Some("a")))
        .unwrap()
        .unwrap();
    assert_eq!(link.note, "For the partners");
    assert!(
        m.create_share_link(&new("shop", "", Some("a")))
            .unwrap()
            .is_none()
    );
    assert_eq!(m.share_links("shop").unwrap().len(), 1);
    assert_eq!(m.share_link(&secret).unwrap().unwrap().id, link.id);
    // Another form, another project and a caller without a form: a link each.
    for (project, once) in [("shop", Some("b")), ("blog", Some("a")), ("shop", None)] {
        let made = m.create_share_link(&new(project, "", once)).unwrap();
        assert!(made.is_some(), "{project} {once:?}");
    }
}

#[test]
fn a_note_is_one_short_line() {
    let m = Meta::in_memory().unwrap();
    let longest = "é".repeat(80);
    assert!(m.create_share_link(&new("shop", &longest, None)).is_ok());
    for bad in ["é".repeat(81), "two\nlines".to_owned()] {
        let r = m.create_share_link(&new("shop", &bad, None));
        assert!(matches!(r, Err(MetaError::Invalid(_))), "{bad}");
    }
    assert_eq!(m.share_links("shop").unwrap().len(), 1);
}

/// The table as 0.20 made it, with a link in it.
#[test]
fn a_link_made_by_an_older_version_still_opens() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("meta.db");
    let secret = {
        let m = Meta::open(&path).unwrap();
        let made = m.create_share_link(&new("shop", "", None)).unwrap();
        made.unwrap().1
    };
    let old = Connection::open(&path).unwrap();
    old.execute_batch("ALTER TABLE share_links DROP COLUMN note")
        .unwrap();
    drop(old);
    for _ in 0..2 {
        let m = Meta::open(&path).unwrap();
        let link = m.share_link(&secret).unwrap().unwrap();
        assert_eq!((link.project.as_str(), link.note.as_str()), ("shop", ""));
    }
}
