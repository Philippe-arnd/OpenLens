#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::*;

/// [`super::erase`] of recordings about which nothing is kept elsewhere.
fn erase(root: &Path, project: &str, people: &HashMap<String, i64>) -> Result<usize> {
    super::erase(root, project, people, |_| Ok(()))
}

#[test]
fn active_time_counts_input_and_skips_idle_gaps() {
    let input = |t: i64| serde_json::json!({"type": 3, "timestamp": t, "data": {"source": 2}});
    let page_change =
        |t: i64| serde_json::json!({"type": 3, "timestamp": t, "data": {"source": 0}});
    let min = 60_000;
    // 3 minutes of use, an hour open with only a clock ticking, 1 more minute.
    let mut a = vec![serde_json::json!({"type": 2, "timestamp": 0})];
    a.extend((1..=6).map(|i| input(i * 30_000)));
    a.extend((4..60).map(|m| page_change(m * min)));
    let b: Vec<_> = (0..=2).map(|i| input(60 * min + i * 30_000)).collect();
    let mut times = Vec::new();
    for chunk in [a, b] {
        input_times(&serde_json::to_vec(&chunk).unwrap(), &mut times);
    }
    assert_eq!(active_secs(times), 3 * 60 + 60);
}

#[test]
fn the_list_shows_and_caches_active_time() {
    let d = tempfile::tempdir().unwrap();
    let chunk = serde_json::value::RawValue::from_string(
        r#"[{"type":2,"timestamp":0},{"type":3,"timestamp":90000,"data":{"source":1}}]"#.into(),
    )
    .unwrap();
    append(d.path(), "p", "s1", "ann", 0, &chunk, Utc::now()).unwrap();
    let l = list(d.path(), "p", None).unwrap();
    assert_eq!(l[0].active_secs, Some(90));
    let info: Info =
        serde_json::from_slice(&fs::read(d.path().join("replay/project=p/s1/info.json")).unwrap())
            .unwrap();
    assert_eq!(info.active, Some((90, 1)), "cached");
    // A new chunk: recomputed.
    let more = serde_json::value::RawValue::from_string(
        r#"[{"type":3,"timestamp":120000,"data":{"source":5}}]"#.into(),
    )
    .unwrap();
    append(d.path(), "p", "s1", "ann", 1, &more, Utc::now()).unwrap();
    assert_eq!(list(d.path(), "p", None).unwrap()[0].active_secs, Some(120));
}

#[test]
fn the_list_sorts_and_filters_on_active_time() {
    let d = tempfile::tempdir().unwrap();
    let chunk = |end: i64| {
        RawValue::from_string(format!(
            r#"[{{"type":2,"timestamp":0}},{{"type":3,"timestamp":{end},"data":{{"source":1}}}}]"#
        ))
        .unwrap()
    };
    let t0 = Utc::now();
    append(d.path(), "p", "quick", "bob", 0, &chunk(5_000), t0).unwrap();
    append(d.path(), "p", "busy", "ann", 0, &chunk(110_000), t0).unwrap();
    // The busier recording is the older one.
    fs::File::options()
        .write(true)
        .open(d.path().join("replay/project=p/busy/00000.zst"))
        .unwrap()
        .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3600))
        .unwrap();
    let ids = |v: View| -> Vec<String> {
        list_view(d.path(), "p", None, v)
            .unwrap()
            .into_iter()
            .map(|s| s.session_id)
            .collect()
    };
    assert_eq!(ids(View::default()), ["quick", "busy"], "most recent first");
    let by_active = View {
        by_active: true,
        ..View::default()
    };
    assert_eq!(ids(by_active), ["busy", "quick"]);
    let over_a_minute = View {
        min_active_secs: 60,
        ..View::default()
    };
    assert_eq!(ids(over_a_minute), ["busy"]);
}
/// The ids of one person who left, as [`erase`] takes them.
fn ids(ids: &[&str]) -> HashMap<String, i64> {
    ids.iter().map(|id| ((*id).to_owned(), i64::MAX)).collect()
}

fn raw(s: &str) -> Box<RawValue> {
    RawValue::from_string(s.to_owned()).unwrap()
}

#[test]
fn round_trip_in_chunk_order() {
    let d = tempfile::tempdir().unwrap();
    let now = Utc::now();
    append(
        d.path(),
        "p1",
        "s1",
        "u1",
        1,
        &raw(r#"[{"t":2},{"t":3}]"#),
        now,
    )
    .unwrap();
    append(d.path(), "p1", "s1", "u1", 0, &raw(r#"[{"t":1}]"#), now).unwrap();
    append(d.path(), "p1", "s1", "u1", 2, &raw("[]"), now).unwrap();
    let loaded = load(d.path(), "p1", "s1").unwrap().unwrap();
    assert_eq!(loaded.info.distinct_id, "u1");
    assert!(!loaded.cut);
    let v: serde_json::Value = serde_json::from_str(&loaded.events).unwrap();
    assert_eq!(v, serde_json::json!([{"t":1},{"t":2},{"t":3}]));
    let l = list(d.path(), "p1", None).unwrap();
    assert_eq!(l.len(), 1);
    assert_eq!(l[0].chunks, 3);
    let other = ["other".to_owned()];
    assert!(list(d.path(), "p1", Some(&other)).unwrap().is_empty());
    assert!(load(d.path(), "p1", "nope").unwrap().is_none());
}

#[test]
fn prune_keeps_recent_recordings_only() {
    let d = tempfile::tempdir().unwrap();
    append(d.path(), "p", "s", "u", 0, &raw("[]"), Utc::now()).unwrap();
    assert_eq!(prune(d.path(), "p", Utc::now()).unwrap(), 0);
    let later = Utc::now() + chrono::Duration::days(RETENTION_DAYS + 1);
    assert_eq!(prune(d.path(), "p", later).unwrap(), 1);
    assert!(list(d.path(), "p", None).unwrap().is_empty());
    assert_eq!(prune(d.path(), "nobody", later).unwrap(), 0);
}

#[test]
fn a_recording_is_missing_only_where_the_others_can_be_seen() {
    let d = tempfile::tempdir().unwrap();
    let both = || vec!["here".to_owned(), "gone".to_owned()];
    // No folder: nothing says that they were deleted.
    assert!(missing(d.path(), "p", both()).unwrap().is_empty());
    append(d.path(), "p", "here", "u", 0, &raw("[]"), Utc::now()).unwrap();
    assert_eq!(missing(d.path(), "p", both()).unwrap(), ["gone"]);
    assert!(missing(d.path(), "p", Vec::new()).unwrap().is_empty());
    // What cannot be listed is not gone.
    let dir = d.path().join("replay/project=p");
    fs::remove_dir_all(&dir).unwrap();
    fs::write(&dir, "no folder").unwrap();
    assert!(missing(d.path(), "p", both()).is_err());
}

/// Several folders of each kind: their order is the filesystem's.
#[cfg(unix)]
#[test]
fn a_recording_that_cannot_be_read_does_not_keep_the_others() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("replay/project=p");
    let locked = |mode: u32| {
        for n in 0..5 {
            let mode = fs::Permissions::from_mode(mode);
            fs::set_permissions(dir.join(format!("locked-{n}")), mode).unwrap();
        }
    };
    for n in 0..5 {
        for session in [format!("locked-{n}"), format!("old-{n}")] {
            append(d.path(), "p", &session, "u", 0, &raw("[]"), Utc::now()).unwrap();
        }
    }
    locked(0o000);
    // The root user reads them all the same.
    let unreadable = fs::read_dir(dir.join("locked-0")).is_err();
    let later = Utc::now() + chrono::Duration::days(RETENTION_DAYS + 1);
    let pruned = prune(d.path(), "p", later);
    assert_eq!(pruned.is_err(), unreadable);
    assert!((0..5).all(|n| !dir.join(format!("old-{n}")).exists()));
    if unreadable {
        locked(0o700);
    }
}

#[test]
fn a_derived_file_goes_with_its_recording() {
    let d = tempfile::tempdir().unwrap();
    let now = Utc::now();
    // No recording, nothing written.
    write_derived(d.path(), "p", "s", "moments", b"{}").unwrap();
    assert!(
        read_derived(d.path(), "p", "s", "moments")
            .unwrap()
            .is_none()
    );
    append(d.path(), "p", "s", "ann", 0, &raw("[]"), now).unwrap();
    append(d.path(), "p", "t", "bob", 0, &raw("[]"), now).unwrap();
    for s in ["s", "t"] {
        write_derived(d.path(), "p", s, "moments", br#"{"v":1}"#).unwrap();
    }
    assert_eq!(
        read_derived(d.path(), "p", "s", "moments").unwrap(),
        Some(br#"{"v":1}"#.to_vec())
    );
    // Not a chunk: the recordings are unchanged.
    let l = list(d.path(), "p", None).unwrap();
    assert!(l.iter().all(|s| s.chunks == 1), "{l:?}");
    assert!(matches!(
        write_derived(d.path(), "p", "s", "../x", b"{}"),
        Err(Error::InvalidId)
    ));
    // One kept with spaces around its id is of the same person.
    append(d.path(), "p", "spaced", " ann ", 0, &raw("[]"), now).unwrap();
    // Erasing a person takes their recording's derived file.
    assert_eq!(erase(d.path(), "p", &ids(&["ann"])).unwrap(), 2);
    assert!(
        read_derived(d.path(), "p", "s", "moments")
            .unwrap()
            .is_none()
    );
    // So does retention.
    let later = now + chrono::Duration::days(RETENTION_DAYS + 1);
    assert_eq!(prune(d.path(), "p", later).unwrap(), 1);
    assert!(
        read_derived(d.path(), "p", "t", "moments")
            .unwrap()
            .is_none()
    );
    assert!(!d.path().join("replay/project=p/t").exists());
}

#[test]
fn the_full_listing_is_not_capped() {
    let d = tempfile::tempdir().unwrap();
    let now = Utc::now();
    for i in 0..LIST_LIMIT + 5 {
        append(d.path(), "p", &format!("s{i}"), "u", 0, &raw("[]"), now).unwrap();
    }
    assert_eq!(list(d.path(), "p", None).unwrap().len(), LIST_LIMIT);
    assert!(list_all(d.path(), "p").unwrap().len() > LIST_LIMIT);
}

#[test]
fn rejects_hostile_input() {
    let d = tempfile::tempdir().unwrap();
    let now = Utc::now();
    for bad in ["../x", "", "a/b", ".", &"a".repeat(65)] {
        assert!(matches!(
            append(d.path(), "p", bad, "u", 0, &raw("[]"), now),
            Err(Error::InvalidId)
        ));
    }
    assert!(matches!(
        append(d.path(), "p", "s", "u", 0, &raw("{}"), now),
        Err(Error::InvalidChunk)
    ));
    assert!(matches!(
        append(d.path(), "p", "s", "u", MAX_SEQ + 1, &raw("[]"), now),
        Err(Error::InvalidSeq)
    ));
}

#[test]
fn retries_overwrite_and_compression_is_effective() {
    let d = tempfile::tempdir().unwrap();
    let body = format!(
        "[{}]",
        vec![r#"{"type":3,"data":{"source":1,"x":10}}"#; 500].join(",")
    );
    let n = append(d.path(), "p", "s", "u", 0, &raw(&body), Utc::now()).unwrap();
    assert!(n * 10 < body.len() as u64);
    append(d.path(), "p", "s", "u", 0, &raw(&body), Utc::now()).unwrap();
    assert_eq!(list(d.path(), "p", None).unwrap()[0].chunks, 1);
}

#[test]
fn an_erasure_that_cannot_look_at_a_recording_says_so() {
    let d = tempfile::tempdir().unwrap();
    let now = Utc::now();
    for (session, who) in [("a", "ann"), ("b", "ann"), ("c", "bob")] {
        append(d.path(), "p", session, who, 0, &raw("[]"), now).unwrap();
    }
    let dir = d.path().join("replay/project=p");
    fs::write(dir.join("a/info.json"), b"{").unwrap();
    // It could be hers. Her other recording goes all the same.
    let err = erase(d.path(), "p", &ids(&["ann"])).unwrap_err();
    assert!(matches!(&err, Error::UnknownOwner(s) if s == "a"), "{err}");
    assert!(dir.join("a").exists());
    assert!(!dir.join("b").exists());
    assert!(dir.join("c").exists());

    // What a deletion that stopped half-way leaves: chunks and no owner.
    fs::remove_file(dir.join("a/info.json")).unwrap();
    assert_eq!(erase(d.path(), "p", &ids(&["ann"])).unwrap(), 0);
    assert!(!dir.join("a").exists());
    assert!(dir.join("c").exists());
}

#[test]
fn a_recording_stays_until_what_is_kept_about_it_is_gone() {
    let d = tempfile::tempdir().unwrap();
    for (session, who) in [("a", "ann"), ("b", "ann"), ("c", "bob")] {
        append(d.path(), "p", session, who, 0, &raw("[]"), Utc::now()).unwrap();
    }
    let left = |session: &str| exists(d.path(), "p", session);
    let refused = |s: &str| {
        if s == "a" {
            Err("locked".into())
        } else {
            Ok(())
        }
    };
    let err = super::erase(d.path(), "p", &ids(&["ann"]), refused).unwrap_err();
    assert!(matches!(&err, Error::Kept(s, _) if s == "a"), "{err}");
    assert!(left("a") && !left("b") && left("c"));
    let mut told = Vec::new();
    let done = super::erase(d.path(), "p", &ids(&["ann"]), |s| {
        told.push(s.to_owned());
        Ok(())
    });
    assert_eq!((done.unwrap(), told), (1, vec!["a".to_owned()]));
    assert!(!left("a") && left("c"));
}

#[test]
fn a_deletion_that_stopped_at_its_last_file_is_finished() {
    let d = tempfile::tempdir().unwrap();
    append(d.path(), "p", "s", "ann", 0, &raw("[]"), Utc::now()).unwrap();
    write_derived(d.path(), "p", "s", "moments", b"[]").unwrap();
    let dir = d.path().join("replay/project=p/s");
    fs::remove_file(dir.join("00000.zst")).unwrap();
    fs::remove_file(dir.join("info.json")).unwrap();
    // A recording that starts has nothing but this for a moment.
    let new = d.path().join("replay/project=p/new");
    fs::create_dir(&new).unwrap();
    fs::write(new.join("info.7.tmp"), b"{").unwrap();
    assert_eq!(erase(d.path(), "p", &ids(&["ann"])).unwrap(), 0);
    assert!(!dir.exists());
    assert!(new.exists());
}

#[test]
fn a_withdrawal_deletes_the_recordings_started_before_it() {
    let d = tempfile::tempdir().unwrap();
    let now = Utc::now();
    let later = now + chrono::Duration::seconds(5);
    append(d.path(), "p", "before", "ann", 0, &raw("[]"), now).unwrap();
    append(d.path(), "p", "after", "ann", 0, &raw("[]"), later).unwrap();
    let people = HashMap::from([("ann".to_owned(), later.timestamp_micros())]);
    assert_eq!(erase(d.path(), "p", &people).unwrap(), 1);
    assert!(!exists(d.path(), "p", "before"));
    assert!(exists(d.path(), "p", "after"));
}

#[test]
fn the_oldest_event_of_a_chunk_is_found() {
    let chunk = r#"[{"type":4,"timestamp":30},{"timestamp":7},{"t":1},3,{"timestamp":"x"}]"#;
    assert_eq!(oldest(chunk), Some(7));
    assert_eq!(oldest("[]"), None);
    assert_eq!(oldest(r#"{"timestamp":1}"#), None);
}

/// The two first chunks of a recording come at the same instant: both are
/// kept, and the file that says whose it is can be read.
#[test]
fn two_first_chunks_at_once_are_both_stored() {
    let d = tempfile::tempdir().unwrap();
    for round in 0..40 {
        let session = format!("s{round}");
        let start = std::sync::Barrier::new(4);
        std::thread::scope(|scope| {
            for seq in 0..4 {
                let (start, session, root) = (&start, &session, d.path());
                scope.spawn(move || {
                    start.wait();
                    append(root, "p", session, "ann", seq, &raw("[1]"), Utc::now()).unwrap();
                });
            }
        });
        let loaded = load(d.path(), "p", &session).unwrap().unwrap();
        assert_eq!(loaded.info.distinct_id, "ann");
        assert_eq!(loaded.events, "[1,1,1,1]");
    }
}

#[test]
fn a_folder_that_cannot_be_read_is_not_an_empty_one() {
    let d = tempfile::tempdir().unwrap();
    let now = Utc::now();
    let who = ids(&["ann"]);
    // Nothing was ever recorded.
    assert_eq!(erase(d.path(), "p", &who).unwrap(), 0);
    assert_eq!(prune(d.path(), "p", now).unwrap(), 0);
    assert_eq!(disk_use(d.path(), "p", now).unwrap(), DiskUse::default());
    // This cannot be listed, for any user.
    fs::create_dir(d.path().join("replay")).unwrap();
    fs::write(d.path().join("replay/project=p"), b"not a folder").unwrap();
    assert!(erase(d.path(), "p", &who).is_err());
    assert!(prune(d.path(), "p", now).is_err());
    assert!(disk_use(d.path(), "p", now).is_err());
}

#[test]
fn a_recording_that_goes_while_it_is_listed_does_not_hide_the_others() {
    let d = tempfile::tempdir().unwrap();
    let now = Utc::now();
    append(d.path(), "p", "kept", "bob", 0, &raw("[]"), now).unwrap();
    for i in 0..60 {
        append(d.path(), "p", &format!("s{i}"), "ann", 0, &raw("[]"), now).unwrap();
    }
    std::thread::scope(|scope| {
        let erased = scope.spawn(|| erase(d.path(), "p", &ids(&["ann"])).unwrap());
        while !erased.is_finished() {
            let l = list_all(d.path(), "p").unwrap();
            assert!(l.iter().any(|s| s.session_id == "kept"));
            prune(d.path(), "p", now).unwrap();
        }
        assert_eq!(erased.join().unwrap(), 60);
    });
    // The same, whatever the timing.
    let nowhere = d.path().join("replay/project=p/s0");
    assert!(gone(&chunk_files(&nowhere).unwrap_err()));
    assert!(gone(&prune_one(&nowhere, now.into()).unwrap_err()));
}

#[test]
fn a_persons_recordings_include_those_from_before_their_sign_in() {
    let d = tempfile::tempdir().unwrap();
    let now = Utc::now();
    append(d.path(), "p", "visit", "anon-1", 0, &raw("[]"), now).unwrap();
    append(d.path(), "p", "visit", "ann", 1, &raw("[]"), now).unwrap();
    append(d.path(), "p", "later", "ann", 0, &raw("[]"), now).unwrap();
    append(d.path(), "p", "other", "bob", 0, &raw("[]"), now).unwrap();
    let who = ["ann".to_owned(), "anon-1".to_owned()];
    let mut l: Vec<String> = list(d.path(), "p", Some(&who))
        .unwrap()
        .into_iter()
        .map(|s| s.session_id)
        .collect();
    l.sort();
    assert_eq!(l, ["later", "visit"]);
}

#[test]
fn only_so_much_text_of_a_recording_is_read() {
    let d = tempfile::tempdir().unwrap();
    let now = Utc::now();
    let chunk = |t: i64, padding: usize| {
        raw(&format!(
            r#"[{{"type":2,"timestamp":{t},"data":{{"x":"{}"}}}}]"#,
            "x".repeat(padding)
        ))
    };
    append(d.path(), "p", "s", "u", 0, &chunk(0, 0), now).unwrap();
    append(d.path(), "p", "s", "u", 1, &chunk(5_000, 0), now).unwrap();
    // A few hundred bytes on disk.
    let stored = append(d.path(), "p", "s", "u", 2, &chunk(9_000, 1_000_000), now).unwrap();
    assert!(stored < 10_000);
    let dir = d.path().join("replay/project=p/s");

    let whole = load_dir(&dir, MAX_TEXT_BYTES).unwrap();
    assert!(!whole.cut);
    // Its beginning still plays, and it says that it is only that.
    let start = load_dir(&dir, 10_000).unwrap();
    assert!(start.cut);
    let events: Vec<serde_json::Value> = serde_json::from_str(&start.events).unwrap();
    assert_eq!(events.len(), 2);

    let (secs, read) = cache_active(&dir, 10_000).unwrap();
    assert_eq!(secs, 5);
    assert!(read <= 10_000);
    assert_eq!(cache_active(&dir, MAX_TEXT_BYTES).unwrap().0, 9);
}

#[test]
fn events_are_read_one_by_one_and_a_broken_array_is_told() {
    let all = |json: &str| {
        let mut seen = Vec::new();
        let whole = each_event(json.as_bytes(), |e| seen.push(e.to_owned()));
        (whole, seen)
    };
    assert_eq!(
        all(r#" [{"a":[1,2]}, 0 ,"x"] "#),
        (
            true,
            vec![r#"{"a":[1,2]}"#.into(), "0".into(), r#""x""#.into()]
        )
    );
    assert_eq!(all("[]"), (true, vec![]));
    for broken in ["", "{}", "[1", "[1,]", "[1] 2"] {
        assert!(!all(broken).0, "{broken}");
    }
    // An unreadable chunk has no input, whatever could be read of it.
    let mut times = vec![7];
    input_times(br#"[{"type":2,"timestamp":1},"#, &mut times);
    assert_eq!(times, [7]);
}
