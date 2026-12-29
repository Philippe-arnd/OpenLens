//! Day files that come back from another copy.

use super::*;
use std::path::{Path, PathBuf};

use openlens_storage::{segment_files, take_back};

/// One file holding `events`, written apart from any day on disk.
fn file(dir: &Path, events: &[Event]) -> PathBuf {
    let root = dir.join(uuid::Uuid::now_v7().to_string());
    let (mut w, _) = Writer::open(&root, FlushPolicy::default()).unwrap();
    w.append(events).unwrap();
    w.flush().unwrap();
    segment_files(&root, "p").unwrap().remove(0)
}

/// Of two versions of an event the later file's is kept, an event only the
/// earlier file has is kept too, and coming back twice adds nothing.
#[test]
fn files_that_come_back_give_each_event_once() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("data");
    let t = Utc.with_ymd_and_hms(2026, 11, 21, 9, 30, 0).unwrap();
    let (a, b) = (ev("p", t), ev("p", t));
    let old = file(tmp.path(), &[a.clone(), b]);
    let new = file(tmp.path(), &[a]);
    let day = t.date_naive();
    let copies = [old.with_extension("copy"), new.with_extension("copy")];
    std::fs::copy(&old, &copies[0]).unwrap();
    std::fs::copy(&new, &copies[1]).unwrap();

    let newest = new.file_name().unwrap().to_owned();
    assert_eq!(take_back(&root, "p", day, &[old, new]).unwrap(), 2);
    assert_eq!(count_rows(&root, "p").unwrap(), 2);
    let files = segment_files(&root, "p").unwrap();
    assert!(
        files
            .iter()
            .any(|f| f.file_name() == Some(newest.as_os_str())),
        "the later file came back whole: {files:?}"
    );
    assert_eq!(take_back(&root, "p", day, &copies).unwrap(), 0);
    assert_eq!(count_rows(&root, "p").unwrap(), 2);
}
