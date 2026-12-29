//! What an admin asks for: the files of deleted projects, and every day back
//! on the disk.

use super::*;

/// D-307. The files that no project here reads are listed, and deleted on
/// request; what the project of the same id sent stays.
#[test]
fn what_no_project_reads_is_listed_and_deleted_on_request() {
    let t = Tier::new();
    t.cold();
    let list = || leftovers::list(&t.cfg, t.root(), &t.meta).unwrap();
    assert!(list().is_empty(), "it is all of the project");
    let events = on_s3(&t.store, t.old).len();
    std::thread::sleep(std::time::Duration::from_millis(5));
    assert!(t.meta.delete_project("p").unwrap());
    crate::purge::forget_copy(t.root(), "p").unwrap();
    assert!(list().is_empty(), "the next copy deletes these");
    fs::remove_dir_all(t.root().join("cold")).unwrap();
    fs::remove_dir_all(t.root().join("rollups")).unwrap();
    let all = list();
    assert_eq!((all.len(), all[0].days, all[0].reused), (1, 1, false));
    assert!(all[0].objects > events, "the daily tables too");
    assert_eq!(all[0].first_day, Some(t.old.to_string()));

    // A daily table does not say when it was made: S3 says when it came.
    t.meta.create_project("p", None).unwrap();
    assert_eq!(list()[0].objects, events);
    let long_ago = b"2020-01-01T00:00:00.000Z".to_vec();
    t.store
        .lock()
        .unwrap()
        .insert("__modified__".into(), long_ago);
    assert_eq!(list()[0].objects, all[0].objects);
    assert!(list()[0].reused);

    // The new project has the same day: its tables replace the others.
    put_events(t.root(), &[event(t.old, "carl", 3)]);
    put_rollup(t.root(), t.old);
    t.sync().unwrap();
    assert_eq!(list()[0].objects, events);
    let before = t.store.lock().unwrap().len();
    let deleted = leftovers::delete(&t.cfg, t.root(), &t.meta, "p").unwrap();
    assert_eq!(deleted, events);
    assert_eq!(t.store.lock().unwrap().len(), before - events);
    assert!(list().is_empty());
    assert_eq!(on_s3(&t.store, t.old), on_disk(t.root(), t.old));
}

/// D-308. Every cold day comes back to the disk, and stays there.
#[test]
fn every_cold_day_comes_back_for_good() {
    let t = Tier::new();
    t.cold();
    assert_eq!(t.size().0, 1);
    let back =
        |stop: Option<&str>| restore_all(&t.cfg, t.root(), &t.meta, || stop.map(str::to_owned));
    assert_eq!(
        back(Some("the disk is full")).unwrap_err(),
        "the disk is full"
    );
    assert_eq!((t.rows(), cold_days(t.root()).len()), (0, 1));
    assert_eq!(back(None).unwrap(), 1);
    assert_eq!((t.rows(), t.size().0), (2, 0));
    let hold = HashSet::new();
    assert_eq!(
        offload_checked(&t.cfg, t.root(), &t.meta, t.today, &hold).unwrap(),
        0,
        "the tier is off"
    );
    assert_eq!(back(None).unwrap(), 0);
}
