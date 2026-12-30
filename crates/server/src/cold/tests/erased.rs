//! What a project collected was erased and the project stays (#1412): its S3
//! copy goes, and what it receives after is sent.

use super::*;

#[test]
fn the_copy_of_erased_days_goes_and_the_days_after_are_sent_whole() {
    let t = Tier::new();
    // Today's folder is not sent before the day is over.
    let recent = t.today - chrono::Duration::days(1);
    t.cold();
    put_events(t.root(), &[event(recent, "ana", 7)]);
    t.sync().unwrap();
    assert!(!on_s3(&t.store, t.old).is_empty());
    let day = on_disk(t.root(), recent);
    assert_eq!(on_s3(&t.store, recent), day);

    // The old day was erased. The other one came after, and a copy that was
    // under way had sent it: its folder says that S3 has it.
    crate::purge::forget_copy(t.root(), "p").unwrap();
    fs::remove_dir_all(t.root().join("cold/project=p")).unwrap();
    t.sync().unwrap();
    assert!(on_s3(&t.store, t.old).is_empty());
    assert_eq!(on_s3(&t.store, recent), day, "sent again");
    assert!(!crate::purge::copy_pending(t.root(), "p"));
    assert_eq!(t.restore().unwrap(), 0, "nothing comes back");
    assert_eq!(on_disk(t.root(), recent), day);
}
