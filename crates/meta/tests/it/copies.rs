//! Copies of the store.

use openlens_meta::copy_store;
use rusqlite::Connection;

/// Neither the store nor its log keeps the bytes of a person who is erased.
#[test]
fn an_erased_person_is_in_no_file_of_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("meta.db");
    let store = openlens_meta::Meta::open(&path).unwrap();
    let key = |who: &str| format!("seen:{who}");
    for n in 0..200 {
        store.set_setting(&key(&n.to_string()), "x").unwrap();
    }
    store.set_setting("last", "trait-of-ana").unwrap();
    let kept = |what: &str| {
        let files = std::fs::read_dir(dir.path()).unwrap();
        files.into_iter().any(|f| {
            let bytes = std::fs::read(f.unwrap().path()).unwrap();
            bytes.windows(what.len()).any(|w| w == what.as_bytes())
        })
    };
    assert!(kept("trait-of-ana"));
    store.set_setting("last", "").unwrap();
    assert!(store.empty_log().unwrap());
    assert!(!kept("trait-of-ana"));
    assert!(kept("seen:199"));
}

/// A version before 0.21 deleted a row and left its bytes in the file.
#[test]
fn what_an_older_version_deleted_leaves_the_file_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("meta.db");
    let kept = |what: &str| {
        let files = std::fs::read_dir(dir.path()).unwrap();
        files.into_iter().any(|f| {
            let bytes = std::fs::read(f.unwrap().path()).unwrap();
            bytes.windows(what.len()).any(|w| w == what.as_bytes())
        })
    };
    // Long enough for the new tables not to take all its pages.
    let old = "PRAGMA journal_mode=WAL; PRAGMA secure_delete=OFF; \
               CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL); \
               INSERT INTO settings VALUES ('kept', 'x'), \
                 ('gone', replace(hex(zeroblob(300000)), '00', 'id-of-ana ')); \
               DELETE FROM settings WHERE key = 'gone';";
    Connection::open(&path).unwrap().execute_batch(old).unwrap();
    let store = openlens_meta::Meta::open(&path).unwrap();
    assert!(kept("id-of-ana"), "opening it is not enough");
    assert!(store.to_rewrite().unwrap());

    // Something else writes: it is not done, and not said to be.
    let other = Connection::open(&path).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert!(store.rewrite().is_err());
    assert!(store.to_rewrite().unwrap());
    other.execute_batch("ROLLBACK").unwrap();

    store.rewrite().unwrap();
    assert!(!kept("id-of-ana"));
    assert!(!store.to_rewrite().unwrap());
    assert_eq!(store.setting("kept").unwrap().as_deref(), Some("x"));
}

/// A read that uses the log keeps it from being emptied, for a short time and
/// not for good: the store remembers that it is still to do.
#[test]
fn a_log_in_use_is_emptied_later() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("meta.db");
    let store = openlens_meta::Meta::open(&path).unwrap();
    assert_eq!(store.log_to_empty(), Some(0), "the last run may not have");
    assert!(store.empty_log().unwrap());
    assert_eq!(store.log_to_empty(), None);

    store.set_setting("a", "1").unwrap();
    let reader = Connection::open(&path).unwrap();
    let read = "BEGIN; SELECT count(*) FROM settings;";
    reader.execute_batch(read).unwrap();
    let start = std::time::Instant::now();
    assert!(!store.empty_log().unwrap());
    assert!(!store.empty_log().unwrap());
    // Less than the 5 seconds of any other write, twice over.
    assert!(start.elapsed() < std::time::Duration::from_secs(4));
    assert_eq!(store.log_to_empty(), Some(2));
    store.mark_log();
    assert_eq!(store.log_to_empty(), Some(2), "the tries still count");

    reader.execute_batch("COMMIT").unwrap();
    assert!(store.empty_log().unwrap());
    assert_eq!(store.log_to_empty(), None);
    let log = dir.path().join("meta.db-wal");
    assert_eq!(std::fs::metadata(log).unwrap().len(), 0);
}

#[test]
fn a_store_that_is_copied_stays_as_its_version_wrote_it() {
    let dir = tempfile::tempdir().unwrap();
    let (path, copy) = (dir.path().join("meta.db"), dir.path().join("copy.db"));
    let old = "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL); \
               INSERT INTO settings VALUES ('kept', 'x'), ('cookieless_salt', 'x');";
    Connection::open(&path).unwrap().execute_batch(old).unwrap();
    copy_store(&path, &copy).unwrap();
    for (file, settings) in [(&path, 2), (&copy, 1)] {
        let store = Connection::open(file).unwrap();
        let count = |from: &str| -> i64 {
            let sql = format!("SELECT count(*) FROM {from}");
            store.query_row(&sql, [], |r| r.get(0)).unwrap()
        };
        assert_eq!(count("sqlite_master WHERE type = 'table'"), 1);
        assert_eq!(count("settings"), settings, "without what lasts a day");
    }
    let none = dir.path().join("none.db");
    assert!(copy_store(&none, &dir.path().join("other.db")).is_err());
    assert!(!none.exists());
}
