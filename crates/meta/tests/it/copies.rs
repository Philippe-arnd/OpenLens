//! Copies of the store.

use openlens_meta::copy_store;
use rusqlite::Connection;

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
