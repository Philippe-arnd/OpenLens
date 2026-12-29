//! A day that is being compacted when a query lists it.

use super::*;

/// The new file is there and the ones it replaces are not gone yet: each
/// event is counted once, for as long as that lasts, and also after.
#[tokio::test]
async fn a_query_counts_a_day_once_while_it_is_compacted() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (mut w, _) = Writer::open(root, FlushPolicy::default()).unwrap();
    for _ in 0..3 {
        w.append(&[ev("p", "admin", 3), ev("p", "admin", 9)])
            .unwrap();
        w.flush().unwrap();
    }
    let q = QueryEngine::new(root, Limits::default());
    let count = async || {
        let sql = "SELECT count(*) AS n FROM events";
        let r = q.sql("p", sql).await.unwrap();
        r.rows[0]["n"].as_i64().unwrap()
    };
    assert_eq!(count().await, 6);
    // Both days as the files were, beside the one that replaces them.
    let mut old = Vec::new();
    for file in openlens_storage::segment_files(root, "p").unwrap() {
        old.push((std::fs::read(&file).unwrap(), file));
    }
    openlens_storage::compact(root, "p", Utc::now()).unwrap();
    let mut lists = Vec::new();
    for new in openlens_storage::segment_files(root, "p").unwrap() {
        let day = new.parent().unwrap();
        let mut names = String::new();
        for (bytes, file) in old.iter().filter(|(_, f)| f.parent() == Some(day)) {
            std::fs::write(file, bytes).unwrap();
            names += &format!("{}\n", file.file_name().unwrap().display());
        }
        let id = new.file_stem().unwrap().display();
        lists.push((day.join(format!(".{id}.replaces")), names, new.clone()));
    }
    assert_eq!(lists.len(), 2, "one new file per day");
    assert_eq!(count().await, 12, "without a list, nothing says so");
    for (list, names, _) in &lists {
        std::fs::write(list, names).unwrap();
    }
    assert_eq!(count().await, 6);
    // Before the new files came, the old ones are the days.
    for (_, _, new) in &lists {
        std::fs::remove_file(new).unwrap();
    }
    assert_eq!(count().await, 6);
}

/// Days are compacted while queries run: none fails, and none counts more or
/// less than there is.
#[tokio::test]
async fn queries_see_the_same_events_while_days_are_compacted() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    w.append(&[ev("p", "admin", 3)]).unwrap();
    w.flush().unwrap();
    let done = Arc::new(AtomicBool::new(false));
    // Each round brings an event of another role to the day, then compacts.
    let writing = std::thread::spawn({
        let (root, done) = (dir.path().to_owned(), done.clone());
        move || {
            while !done.load(Ordering::Relaxed) {
                w.append(&[ev("p", "member", 3)]).unwrap();
                w.flush().unwrap();
                openlens_storage::compact(&root, "p", Utc::now()).unwrap();
            }
        }
    });
    let q = QueryEngine::new(dir.path(), Limits::default());
    let sql = "SELECT count(*) AS n FROM events WHERE role = 'admin'";
    let mut wrong = Vec::new();
    for _ in 0..40 {
        match q.sql("p", sql).await {
            Ok(r) if r.rows[0]["n"] == 1 => {}
            Ok(r) => wrong.push(r.rows[0]["n"].to_string()),
            Err(e) => wrong.push(e.to_string()),
        }
    }
    done.store(true, Ordering::Relaxed);
    writing.join().unwrap();
    assert!(wrong.is_empty(), "{wrong:#?}");
}
