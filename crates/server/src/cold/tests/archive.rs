//! A bucket that archives its objects (D-348).

use super::*;

/// S3 lists an archived object at its size but does not give it: an erasure
/// and an export would fail. No day leaves the disk then.
#[test]
fn no_day_leaves_for_a_bucket_that_archives_it() {
    let t = Tier::new();
    put_events(t.root(), &[event(t.old, "ann", 1)]);
    put_rollup(t.root(), t.old);
    t.sync().unwrap();
    t.meta.set_setting(OPT_IN, "on").unwrap();
    let pass = |days: u32| {
        let rules = format!(
            "<LifecycleConfiguration><Rule><Status>Enabled</Status><Transition><Days>{days}</Days>\
             <StorageClass>GLACIER</StorageClass></Transition></Rule></LifecycleConfiguration>"
        );
        let mut store = t.store.lock().unwrap();
        store.insert("__lifecycle__".into(), rules.into_bytes());
        drop(store);
        offload_checked(&t.cfg, t.root(), &t.meta, t.today, &HashSet::new()).unwrap()
    };
    assert_eq!(pass(90), 0);
    assert!(t.root().join(rel("p", t.old)).is_dir());
    let why = blocked(&t.meta).unwrap();
    assert!(why.contains("archives objects after 90 days"), "{why}");
    // Its events are deleted before that.
    assert_eq!(pass(MIN_BUCKET_EXPIRY_DAYS), 1);
    assert_eq!(blocked(&t.meta), None);
}
