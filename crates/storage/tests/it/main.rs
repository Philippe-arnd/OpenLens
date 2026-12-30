//! Integration tests for `openlens-storage`.

// Test helpers may unwrap: a failure here is a test failure (clippy.toml
// already allows it inside #[test] functions; this extends it to helpers).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use chrono::{Duration, TimeZone, Utc};
use openlens_event::Event;
use openlens_storage::{FlushPolicy, Writer, clean_urls, compact, count_rows, valid_project};

mod compaction;
mod relabel;
mod returned;
mod rewrite;

fn ev(project: &str, ts: chrono::DateTime<Utc>) -> Event {
    Event {
        uuid: uuid::Uuid::now_v7().to_string(),
        project: project.into(),
        event: "$pageview".into(),
        distinct_id: "u1".into(),
        session_id: Some("s1".into()),
        timestamp: ts,
        received_at: ts,
        url: None,
        path: Some("/".into()),
        feature: None,
        role: Some("admin".into()),
        account: None,
        plan: None,
        environment: "production".into(),
        release: Some("v1".into()),
        flags: None,
        properties: "{}".into(),
    }
}

#[test]
fn flushed_events_land_in_hive_partitions_and_count_back() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, recovered) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    assert_eq!(recovered, 0);
    let t = Utc.with_ymd_and_hms(2026, 11, 21, 9, 30, 0).unwrap();
    w.append(&[ev("p1", t), ev("p1", t + Duration::hours(1)), ev("p2", t)])
        .unwrap();
    assert_eq!(w.flush().unwrap(), 3);
    assert_eq!(count_rows(dir.path(), "p1").unwrap(), 2);
    assert_eq!(count_rows(dir.path(), "p2").unwrap(), 1);
    assert!(
        dir.path()
            .join("events/project=p1/date=2026-11-21")
            .is_dir()
    );
}

/// A flush names the UTC days it writes, so a late event on a closed day
/// drops the results kept for that day (#516).
#[test]
fn a_flush_names_the_days_it_writes() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let today = Utc.with_ymd_and_hms(2026, 11, 26, 9, 30, 0).unwrap();
    let late = today - Duration::days(3);
    w.append(&[ev("p1", today), ev("p1", late), ev("p2", today)])
        .unwrap();
    let (written, done) = w.take().unwrap().unwrap().write();
    done.unwrap();
    let days = written.days();
    let p1 = &days["p1"];
    assert!(p1.contains(&late.date_naive()) && p1.contains(&today.date_naive()));
    assert!(!days["p2"].contains(&late.date_naive()));
}

/// The size of a day comes from its files' footers (#514): rows as stored,
/// only the days asked for, and nothing for a day without events.
#[test]
fn day_sizes_count_each_days_rows_and_bytes_from_the_footers() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let t = Utc.with_ymd_and_hms(2026, 11, 21, 9, 30, 0).unwrap();
    w.append(&[ev("p1", t), ev("p1", t), ev("p1", t + Duration::days(2))])
        .unwrap();
    w.flush().unwrap();
    // A second segment the same day adds up.
    w.append(&[ev("p1", t)]).unwrap();
    w.flush().unwrap();
    let day = |d: u32| chrono::NaiveDate::from_ymd_opt(2026, 11, d).unwrap();
    let sizes = openlens_storage::day_sizes(dir.path(), "p1", day(20), day(23)).unwrap();
    let days: Vec<_> = sizes.iter().map(|s| s.day).collect();
    assert_eq!(days, [day(21), day(23)], "the empty day is absent");
    assert_eq!(sizes[0].rows, 3);
    assert!(sizes[0].files >= 1);
    assert!(
        sizes[0].bytes > sizes[1].bytes,
        "three rows weigh more than one"
    );
    let one = openlens_storage::day_sizes(dir.path(), "p1", day(22), day(23)).unwrap();
    assert_eq!(one.len(), 1, "only the days asked for");
    assert!(
        openlens_storage::day_sizes(dir.path(), "nobody", day(1), day(30))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn unflushed_events_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    {
        let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
        w.append(&[ev("p", Utc::now()), ev("p", Utc::now())])
            .unwrap();
        // Dropped without flush: simulates a crash.
    }
    let (_w, recovered) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    assert_eq!(recovered, 2);
    assert_eq!(count_rows(dir.path(), "p").unwrap(), 2);
}

#[test]
fn torn_wal_line_is_skipped_not_fatal() {
    let dir = tempfile::tempdir().unwrap();
    {
        let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
        w.append(&[ev("p", Utc::now())]).unwrap();
    }
    let wal = std::fs::read_dir(dir.path().join("wal"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new().append(true).open(wal).unwrap();
    f.write_all(b"{\"uuid\":\"trunc").unwrap();
    drop(f);
    let (_w, recovered) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    assert_eq!(recovered, 1);
}

#[test]
fn compaction_merges_closed_days_and_keeps_every_row() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let old = Utc.with_ymd_and_hms(2026, 11, 20, 8, 0, 0).unwrap();
    for _ in 0..3 {
        w.append(&[ev("p", old), ev("p", old)]).unwrap();
        w.flush().unwrap();
    }
    let day = dir.path().join("events/project=p/date=2026-11-20");
    let files = || std::fs::read_dir(&day).unwrap().count();
    assert!(files() > 1);
    assert_eq!(compact(dir.path(), "p", Utc::now()).unwrap(), 1);
    assert_eq!(files(), 1);
    assert_eq!(count_rows(dir.path(), "p").unwrap(), 6);
}

#[test]
fn flush_policy_triggers_on_size() {
    let dir = tempfile::tempdir().unwrap();
    let policy = FlushPolicy {
        max_events: 2,
        max_age: std::time::Duration::from_secs(3600),
    };
    let (mut w, _) = Writer::open(dir.path(), policy).unwrap();
    w.append(&[ev("p", Utc::now())]).unwrap();
    assert!(!w.should_flush());
    w.append(&[ev("p", Utc::now())]).unwrap();
    assert!(w.should_flush());
}

#[test]
fn project_ids_that_escape_the_tree_are_refused() {
    for bad in ["", "../etc", "a/b", "a b", &"x".repeat(65)] {
        assert!(!valid_project(bad), "{bad:?} should be invalid");
    }
    assert!(valid_project("default"));
}

#[test]
fn retention_drops_days_older_than_the_window_only() {
    let dir = tempfile::tempdir().unwrap();
    let now = Utc::now();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let keep = openlens_storage::EVENT_RETENTION_DAYS - 1;
    let drop = openlens_storage::EVENT_RETENTION_DAYS + 2;
    w.append(&[
        ev("p", now),
        ev("p", now - Duration::days(keep)),
        ev("p", now - Duration::days(drop)),
        // A clock far from the truth.
        ev("p", Utc.with_ymd_and_hms(-5947, 1, 1, 0, 0, 0).unwrap()),
    ])
    .unwrap();
    w.flush().unwrap();
    assert_eq!(count_rows(dir.path(), "p").unwrap(), 4);
    assert_eq!(openlens_storage::prune(dir.path(), "p", now).unwrap(), 2);
    assert_eq!(count_rows(dir.path(), "p").unwrap(), 2);
    assert_eq!(openlens_storage::prune(dir.path(), "p", now).unwrap(), 0);
    assert_eq!(
        openlens_storage::prune(dir.path(), "empty", now).unwrap(),
        0
    );
}

/// The measured cost of events (#606, D-088): every day counts in the
/// total, only closed days in the daily cost.
#[test]
fn the_daily_cost_of_events_counts_closed_days_only() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let now = Utc::now();
    let put = |day: chrono::DateTime<Utc>, bytes: usize| {
        let d = root.join(format!("events/project=p/date={}", day.format("%Y-%m-%d")));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("x.parquet"), vec![0u8; bytes]).unwrap();
    };
    put(now - Duration::days(1), 7_000);
    put(now - Duration::days(2), 5_000);
    // Long ago: in the total, not in the cost.
    put(now - Duration::days(60), 100);
    // Today is not closed yet.
    put(now, 50_000);
    let u = openlens_storage::disk_use(root, "p", now).unwrap();
    assert_eq!(u.total, 62_100);
    assert_eq!(u.per_day(), 6_000);
    assert!(openlens_storage::tree_bytes(root, 8) >= u.total);
    assert_eq!(
        openlens_storage::disk_use(root, "nobody", now).unwrap(),
        openlens_storage::DiskUse::default()
    );
}

/// The SDK resends a failed batch with the same uuids: it is stored once,
/// also when the resend comes after a restart (compaction removes it).
#[test]
fn a_resent_batch_is_stored_once() {
    let dir = tempfile::tempdir().unwrap();
    let old = Utc.with_ymd_and_hms(2026, 11, 20, 8, 0, 0).unwrap();
    let batch = [ev("p", old), ev("p", old)];
    {
        let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
        w.append(&batch).unwrap();
        w.append(&batch).unwrap();
        w.flush().unwrap();
        assert_eq!(count_rows(dir.path(), "p").unwrap(), 2, "resent at once");
    }
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    w.append(&batch).unwrap();
    w.flush().unwrap();
    assert_eq!(
        count_rows(dir.path(), "p").unwrap(),
        4,
        "after a restart, until compaction"
    );
    compact(dir.path(), "p", Utc::now()).unwrap();
    assert_eq!(
        count_rows(dir.path(), "p").unwrap(),
        2,
        "compaction keeps one of each"
    );
}

#[test]
fn stored_query_strings_are_cleaned_once_and_rows_kept() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let t = Utc.with_ymd_and_hms(2026, 11, 21, 9, 30, 0).unwrap();
    let mut dirty = ev("p", t);
    dirty.url = Some("https://app.test/reset?token=SECRET123".into());
    let mut clean = ev("p", t);
    clean.url = Some("https://app.test/".into());
    w.append(&[dirty, clean]).unwrap();
    w.flush().unwrap();
    assert!(clean_urls(dir.path(), "p").unwrap() > 0);
    assert_eq!(clean_urls(dir.path(), "p").unwrap(), 0);
    assert_eq!(count_rows(dir.path(), "p").unwrap(), 2);
}

#[test]
fn appends_go_on_while_a_taken_flush_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let t = Utc.with_ymd_and_hms(2026, 11, 21, 9, 30, 0).unwrap();
    w.append(&[ev("p", t), ev("p", t)]).unwrap();
    let mut pending = w.take().unwrap().unwrap();
    // The writer is free: a new append lands in the fresh WAL.
    w.append(&[ev("p", t)]).unwrap();
    let (written, done) = pending.write();
    done.unwrap();
    assert_eq!(written.count(), 2);
    assert_eq!(count_rows(dir.path(), "p").unwrap(), 2);
    drop(w);
    // Restart: only the event appended after the take is replayed.
    let (_w, recovered) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    assert_eq!(recovered, 1);
    assert_eq!(count_rows(dir.path(), "p").unwrap(), 3);
}

#[test]
fn a_failed_flush_write_is_retried_by_the_next_one() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let t = Utc.with_ymd_and_hms(2026, 11, 21, 9, 30, 0).unwrap();
    w.append(&[ev("p", t)]).unwrap();
    let pending = w.take().unwrap().unwrap();
    w.restore(pending);
    w.append(&[ev("p", t)]).unwrap();
    assert_eq!(w.flush().unwrap(), 2);
    drop(w);
    let (_w, recovered) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    assert_eq!(recovered, 0, "both WAL files were removed");
    assert_eq!(count_rows(dir.path(), "p").unwrap(), 2);
}

#[test]
fn concurrent_appends_share_fsyncs_and_all_survive_a_restart() {
    use std::sync::{Arc, Mutex};
    let dir = tempfile::tempdir().unwrap();
    let (w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let w = Arc::new(Mutex::new(w));
    let t = Utc.with_ymd_and_hms(2026, 11, 24, 9, 0, 0).unwrap();
    let (threads, each) = (8u64, 50u64);
    std::thread::scope(|s| {
        for _ in 0..threads {
            let w = w.clone();
            s.spawn(move || {
                for _ in 0..each {
                    // As capture does (#333): write under the lock, wait for
                    // the disk outside it.
                    let (ticket, durable) = {
                        let mut g = w.lock().unwrap();
                        (g.write(&[ev("p1", t)]).unwrap(), g.durable())
                    };
                    durable.wait(ticket).unwrap();
                }
            });
        }
    });
    let syncs = w.lock().unwrap().durable().syncs();
    assert!(
        syncs < threads * each,
        "{syncs} fsyncs for {} writes",
        threads * each
    );
    drop(w);
    // Nothing flushed to Parquet: everything comes back from the WAL.
    let (_, recovered) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    assert_eq!(recovered as u64, threads * each);
}

#[test]
fn a_resent_batch_is_dropped_but_its_ticket_covers_the_first_copy() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let t = Utc.with_ymd_and_hms(2026, 11, 24, 9, 0, 0).unwrap();
    let batch = [ev("p1", t), ev("p1", t)];
    let first = w.write(&batch).unwrap();
    let again = w.write(&batch).unwrap();
    assert!(again >= first, "the retry waits for the first copy's fsync");
    w.durable().wait(again).unwrap();
    assert_eq!(w.buffered(), 2, "the resent events were dropped");
}

/// Every stored `properties` value of project `p`.
fn all_properties(root: &std::path::Path) -> Vec<String> {
    use arrow::array::{Array, StringArray};
    let mut out = Vec::new();
    let pdir = openlens_storage::project_dir(root, "p").unwrap();
    for day in std::fs::read_dir(pdir).unwrap() {
        for f in std::fs::read_dir(day.unwrap().path()).unwrap() {
            let f = f.unwrap().path();
            if f.extension().is_none_or(|x| x != "parquet") {
                continue;
            }
            let r = parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder::try_new(
                std::fs::File::open(&f).unwrap(),
            )
            .unwrap()
            .build()
            .unwrap();
            for b in r {
                let b = b.unwrap();
                let c = b
                    .column_by_name("properties")
                    .unwrap()
                    .as_any()
                    .downcast_ref::<StringArray>()
                    .unwrap()
                    .clone();
                out.extend((0..c.len()).map(|i| c.value(i).to_owned()));
            }
        }
    }
    out
}

/// Clicks older than 30 days lose their labels (text and author label,
/// #988) and position once the day is rolled up (#324); `$rage` and other
/// events stay, and a day is read again only when its files change.
#[test]
fn old_clicks_are_trimmed_once_rolled_up() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let now = Utc::now();
    let old = now - Duration::days(40);
    let (mut w, _) = Writer::open(root, FlushPolicy::default()).unwrap();
    let mut click = ev("p", old);
    click.event = "$click".into();
    click.properties = r#"{"$text":"Pay Ada","$label":"Pay Ada's invoice","$x":0.5,"$y":120,"$vw":1280,"$rage":true}"#.into();
    let mut view = ev("p", old);
    view.properties = r#"{"$text":"kept"}"#.into();
    w.append(&[click, view]).unwrap();
    w.flush().unwrap();
    let day = old.date_naive();
    // No rollup yet: nothing is trimmed.
    assert_eq!(openlens_storage::trim_clicks(root, "p", now).unwrap(), 0);
    let tables: Vec<_> = openlens_storage::rollup::tables()
        .into_iter()
        .map(|(n, s)| (n, arrow::array::RecordBatch::new_empty(s)))
        .collect();
    let g = openlens_storage::rollup::erasures(root, "p");
    assert!(openlens_storage::rollup::write(root, "p", day, g, &tables).unwrap());
    assert_eq!(openlens_storage::trim_clicks(root, "p", now).unwrap(), 1);
    assert_eq!(openlens_storage::trim_clicks(root, "p", now).unwrap(), 0);
    let props = all_properties(root);
    assert!(props.contains(&r#"{"$rage":true}"#.to_owned()), "{props:?}");
    assert!(
        props.contains(&r#"{"$text":"kept"}"#.to_owned()),
        "{props:?}"
    );
    assert_eq!(count_rows(root, "p").unwrap(), 2);
}

/// A compacted day is ordered by event then time (#326), so row-group
/// statistics let a query on one event skip the rest.
#[test]
fn compacted_days_are_sorted_by_event_then_time() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let t = Utc.with_ymd_and_hms(2026, 11, 20, 9, 0, 0).unwrap();
    let (mut w, _) = Writer::open(root, FlushPolicy::default()).unwrap();
    for (i, name) in ["b", "a", "c", "a"].iter().enumerate() {
        let mut e = ev("p", t - Duration::minutes(i as i64));
        e.event = (*name).into();
        w.append(&[e]).unwrap();
        w.flush().unwrap();
    }
    assert!(compact(root, "p", t + Duration::days(2)).unwrap() > 0);
    use arrow::array::{Array, StringArray, TimestampMicrosecondArray};
    let day = openlens_storage::project_dir(root, "p")
        .unwrap()
        .join("date=2026-11-20");
    let file = std::fs::read_dir(day)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|x| x == "parquet"))
        .unwrap();
    let b = parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder::try_new(
        std::fs::File::open(file).unwrap(),
    )
    .unwrap()
    .build()
    .unwrap()
    .next()
    .unwrap()
    .unwrap();
    let ev = b
        .column_by_name("event")
        .unwrap()
        .as_any()
        .downcast_ref::<StringArray>()
        .unwrap()
        .clone();
    let ts = b
        .column_by_name("timestamp")
        .unwrap()
        .as_any()
        .downcast_ref::<TimestampMicrosecondArray>()
        .unwrap()
        .clone();
    let names: Vec<&str> = (0..ev.len()).map(|i| ev.value(i)).collect();
    assert_eq!(names, ["a", "a", "b", "c"]);
    assert!(ts.value(0) < ts.value(1), "the two a's in time order");
}

/// A feedback older than 90 days loses its text, keeps its row, feature
/// and rating; a recent one keeps its text, and a day is read again only
/// when its files change (#718).
#[test]
fn old_feedback_loses_its_text_but_keeps_its_row() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let now = Utc::now();
    let (mut w, _) = Writer::open(root, FlushPolicy::default()).unwrap();
    let said = |at| {
        let mut e = ev("p", at);
        e.event = "$feedback".into();
        e.properties = r#"{"$text":"The export is slow","$about":"export","$rating":2}"#.into();
        e
    };
    w.append(&[
        said(now - Duration::days(100)),
        said(now - Duration::days(10)),
    ])
    .unwrap();
    w.flush().unwrap();
    let before = count_rows(root, "p").unwrap();
    assert_eq!(openlens_storage::trim_feedback(root, "p", now).unwrap(), 1);
    assert_eq!(openlens_storage::trim_feedback(root, "p", now).unwrap(), 0);
    let props = all_properties(root);
    assert!(
        props.contains(&r#"{"$about":"export","$rating":2}"#.to_owned()),
        "{props:?}"
    );
    assert_eq!(
        props
            .iter()
            .filter(|p| p.contains("The export is slow"))
            .count(),
        1,
        "{props:?}"
    );
    assert_eq!(count_rows(root, "p").unwrap(), before);
}

/// A mood check's answer loses its text after 90 days like a feedback,
/// and keeps its level (#1083, D-177).
#[test]
fn an_old_mood_answer_loses_its_text_and_keeps_its_level() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let now = Utc::now();
    let (mut w, _) = Writer::open(root, FlushPolicy::default()).unwrap();
    let mut e = ev("p", now - Duration::days(100));
    e.event = "$mood".into();
    e.properties = r#"{"$level":1,"$text":"Search is slow"}"#.into();
    w.append(&[e]).unwrap();
    w.flush().unwrap();
    assert_eq!(openlens_storage::trim_feedback(root, "p", now).unwrap(), 1);
    assert_eq!(all_properties(root), [r#"{"$level":1}"#.to_owned()]);
}

/// A search that found nothing loses its text after 90 days like a
/// feedback, and still counts as a search with no result (#1104, D-220).
#[test]
fn an_old_search_loses_its_text_and_keeps_its_count() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let now = Utc::now();
    let (mut w, _) = Writer::open(root, FlushPolicy::default()).unwrap();
    let search = |at| {
        let mut e = ev("p", at);
        e.event = "$search".into();
        e.properties = r#"{"$results":0,"$text":"export to pdf"}"#.into();
        e
    };
    w.append(&[
        search(now - Duration::days(100)),
        search(now - Duration::days(10)),
    ])
    .unwrap();
    w.flush().unwrap();
    assert_eq!(openlens_storage::trim_feedback(root, "p", now).unwrap(), 1);
    let props = all_properties(root);
    assert!(props.contains(&r#"{"$results":0}"#.to_owned()), "{props:?}");
    let kept = props.iter().filter(|p| p.contains("export to pdf")).count();
    assert_eq!(kept, 1, "{props:?}");
}

/// A day that cannot be read is said, and the other days are trimmed all the
/// same, whichever comes first in the folder.
#[test]
fn a_damaged_day_does_not_keep_the_others_from_being_trimmed() {
    use openlens_storage::rollup;
    for damaged in 0..3 {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let now = Utc::now();
        let days = [100, 101, 102].map(|n| now - Duration::days(n));
        let (mut w, _) = Writer::open(root, FlushPolicy::default()).unwrap();
        for t in days {
            for name in ["$click", "$feedback"] {
                let mut e = ev("p", t);
                e.event = name.into();
                e.properties = r#"{"$text":"typed"}"#.into();
                w.append(&[e]).unwrap();
            }
        }
        w.flush().unwrap();
        let tables = rollup::tables()
            .map(|(name, schema)| (name, arrow::array::RecordBatch::new_empty(schema)));
        for t in days {
            let before = rollup::erasures(root, "p");
            assert!(rollup::write(root, "p", t.date_naive(), before, &tables).unwrap());
        }
        let day = days[damaged].format("date=%Y-%m-%d").to_string();
        let day = openlens_storage::project_dir(root, "p").unwrap().join(day);
        for f in std::fs::read_dir(&day).unwrap() {
            std::fs::write(f.unwrap().path(), "no table").unwrap();
        }
        assert!(openlens_storage::trim_clicks(root, "p", now).is_err());
        assert!(openlens_storage::trim_feedback(root, "p", now).is_err());
        std::fs::remove_dir_all(&day).unwrap();
        assert_eq!(all_properties(root), ["{}"; 4], "day {damaged} is damaged");
    }
}

/// The events of a project were erased (#1412): the same ones can be stored
/// again. One that waits to be written is still known.
#[test]
fn erased_events_can_come_again() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let t = Utc.with_ymd_and_hms(2026, 11, 21, 9, 30, 0).unwrap();
    let (erased, waiting) = (ev("p1", t), ev("p2", t));
    w.append(std::slice::from_ref(&erased)).unwrap();
    assert_eq!(w.flush().unwrap(), 1);
    w.append(std::slice::from_ref(&waiting)).unwrap();
    w.forget_recent();
    w.append(&[erased, waiting]).unwrap();
    assert_eq!(w.flush().unwrap(), 2);
}
