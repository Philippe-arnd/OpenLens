//! Rewriting a day's files batch by batch (#1195): the rows that stay are
//! the same, whatever the size of the file and whatever stops the rewrite.

use super::*;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use arrow::array::{Array, BooleanArray, RecordBatch, StringArray};
use openlens_storage::{People, erase};
use parquet::arrow::ArrowWriter;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use parquet::file::properties::WriterProperties;

/// Enough events for a file to be read in several batches.
const EVENTS: usize = 5_000;

/// The one day these tests write.
fn day(root: &Path) -> PathBuf {
    root.join("events/project=p/date=2026-11-20")
}

/// Whom the tests erase.
fn gone() -> People {
    People::from([("gone".to_owned(), i64::MAX)])
}

/// Everything in the day's directory, hidden files too.
fn contents(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fs::read_dir(day(root))
        .unwrap()
        .map(|e| e.unwrap().path())
        .map(|p| (p.clone(), fs::read(&p).unwrap()))
        .collect()
}

/// The day's only file.
fn only_file(root: &Path) -> PathBuf {
    let mut files: Vec<PathBuf> = contents(root).into_keys().collect();
    assert_eq!(files.len(), 1, "{files:?}");
    files.remove(0)
}

fn open(file: &Path) -> ParquetRecordBatchReaderBuilder<File> {
    ParquetRecordBatchReaderBuilder::try_new(File::open(file).unwrap()).unwrap()
}

/// Every row of a file, in its order.
fn rows(file: &Path) -> RecordBatch {
    let batches: Vec<RecordBatch> = open(file).build().unwrap().map(Result::unwrap).collect();
    arrow::compute::concat_batches(&batches[0].schema(), &batches).unwrap()
}

/// [`EVENTS`] events in one file of several row groups; `leaves` says which
/// ones are of the person to erase.
fn write_day(root: &Path, leaves: impl Fn(usize) -> bool) {
    let t = Utc.with_ymd_and_hms(2026, 11, 20, 9, 0, 0).unwrap();
    let events: Vec<Event> = (0..EVENTS)
        .map(|i| {
            let mut e = ev("p", t + Duration::seconds(i as i64));
            let who = if leaves(i) { "gone" } else { "stays" };
            e.distinct_id = who.into();
            e
        })
        .collect();
    let (mut w, _) = Writer::open(root, FlushPolicy::default()).unwrap();
    w.append(&events).unwrap();
    w.flush().unwrap();
    let file = only_file(root);
    let all = rows(&file);
    let small = WriterProperties::builder()
        .set_max_row_group_row_count(Some(700))
        .build();
    let out = File::create(&file).unwrap();
    let mut w = ArrowWriter::try_new(out, all.schema(), Some(small)).unwrap();
    w.write(&all).unwrap();
    w.close().unwrap();
    assert!(open(&file).metadata().num_row_groups() > 1);
}

/// The rows that stay keep their values and their order: those before the
/// first change, those between two changes and those after the last one.
#[test]
fn a_file_of_several_row_groups_keeps_its_other_rows_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_day(root, |i| {
        (1_500..1_600).contains(&i) || (3_500..3_600).contains(&i)
    });
    let before = rows(&only_file(root));
    let people = before.column_by_name("distinct_id").unwrap();
    let people = people.as_any().downcast_ref::<StringArray>().unwrap();
    let stays: BooleanArray = (0..people.len())
        .map(|i| Some(people.value(i) != "gone"))
        .collect();
    let expected = arrow::compute::filter_record_batch(&before, &stays).unwrap();
    assert!(expected.num_rows() < before.num_rows());

    let erased = erase(root, "p", &gone()).unwrap();
    assert_eq!(erased, before.num_rows() - expected.num_rows());
    assert_eq!(rows(&only_file(root)), expected);
}

/// Only the files that hold a change are written again: the others keep
/// their name and their bytes.
#[test]
fn a_file_with_nothing_to_change_is_left_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let t = Utc.with_ymd_and_hms(2026, 11, 20, 9, 0, 0).unwrap();
    let (mut w, _) = Writer::open(root, FlushPolicy::default()).unwrap();
    for who in ["stays", "gone"] {
        let mut e = ev("p", t);
        e.distinct_id = who.into();
        w.append(&[e, ev("p", t)]).unwrap();
        w.flush().unwrap();
    }
    let before = contents(root);
    assert_eq!(erase(root, "p", &gone()).unwrap(), 1);
    let after = contents(root);
    let same = before
        .iter()
        .filter(|(p, bytes)| after.get(*p) == Some(*bytes))
        .count();
    assert_eq!((before.len(), same, after.len()), (2, 1, 2));
    // Nothing is left to change: no file moves.
    assert_eq!(erase(root, "p", &gone()).unwrap(), 0);
    assert!(contents(root) == after);
}

#[test]
fn a_day_with_nobody_left_has_no_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_day(root, |_| true);
    assert_eq!(erase(root, "p", &gone()).unwrap(), EVENTS);
    assert!(contents(root).is_empty());
}

/// A file that cannot be read to its end stays as it was, with nothing
/// left beside it.
#[test]
fn a_rewrite_that_fails_leaves_the_day_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_day(root, |i| i == 0);
    let file = only_file(root);
    // The last row group is damaged: the first rows are written aside
    // before the rewrite gets there.
    let (start, len) = {
        let b = open(&file);
        let m = b.metadata();
        m.row_group(m.num_row_groups() - 1).column(0).byte_range()
    };
    let mut bytes = fs::read(&file).unwrap();
    bytes[start as usize..(start + len) as usize].fill(0);
    fs::write(&file, bytes).unwrap();
    let before = contents(root);
    assert!(erase(root, "p", &gone()).is_err());
    assert!(contents(root) == before);
}

/// Someone who withdrew is erased up to that moment, by the clock of their
/// device and by the server's; what they do after they accepted again stays
/// (D-301).
#[test]
fn a_withdrawal_erases_what_came_before_it_only() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let moment = Utc.with_ymd_and_hms(2026, 11, 20, 9, 0, 0).unwrap();
    let at = |sent: i64, received: i64| {
        let mut e = ev("p", moment + Duration::seconds(sent));
        e.received_at = moment + Duration::seconds(received);
        e.distinct_id = "gone".into();
        e
    };
    let mut other = at(-60, -60);
    other.distinct_id = "stays".into();
    let (mut w, _) = Writer::open(root, FlushPolicy::default()).unwrap();
    w.append(&[
        at(-60, -60),
        // Sent before, received after: it waited on the device.
        at(-1, 30),
        // A clock ahead of the server's.
        at(10, -5),
        at(0, 0),
        at(60, 61),
        other,
    ])
    .unwrap();
    w.flush().unwrap();
    let people = People::from([("gone".to_owned(), moment.timestamp_micros())]);
    assert_eq!(erase(root, "p", &people).unwrap(), 3);
    assert_eq!(count_rows(root, "p").unwrap(), 3);
    assert_eq!(erase(root, "p", &people).unwrap(), 0);
}

/// One day that cannot be read does not keep someone in the others.
#[test]
fn a_damaged_day_does_not_stop_the_erasure_of_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (mut w, _) = Writer::open(root, FlushPolicy::default()).unwrap();
    let days: Vec<Event> = (1..=6)
        .map(|d| {
            let mut e = ev("p", Utc.with_ymd_and_hms(2026, 11, d, 9, 0, 0).unwrap());
            e.distinct_id = "gone".into();
            e
        })
        .collect();
    w.append(&days).unwrap();
    w.flush().unwrap();
    let damaged = root.join("events/project=p/date=2026-11-03/damaged.parquet");
    fs::write(&damaged, b"not a table").unwrap();
    assert!(erase(root, "p", &gone()).is_err());
    fs::remove_file(&damaged).unwrap();
    // The file next to the damaged one may have been looked at first or not.
    assert!(count_rows(root, "p").unwrap() <= 1);
}

/// The addresses stored before capture cleaned them hold what it drops now
/// (#290, D-302). A file with nothing to clean is not written again.
#[test]
fn stored_addresses_lose_what_capture_drops() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let t = Utc.with_ymd_and_hms(2026, 11, 20, 9, 0, 0).unwrap();
    let page = |url: Option<&str>, path: Option<&str>| {
        let mut e = ev("p", t);
        (e.url, e.path) = (url.map(str::to_owned), path.map(str::to_owned));
        e
    };
    let (mut w, _) = Writer::open(root, FlushPolicy::default()).unwrap();
    w.append(&[
        page(
            Some("https://app.test/reset?token=abc&utm_source=mail#top"),
            Some("/reset?token=abc#top"),
        ),
        page(Some("https://app.test/"), Some("/")),
        page(None, Some("?token=abc")),
    ])
    .unwrap();
    w.flush().unwrap();
    assert!(clean_urls(root, "p").unwrap() > 0);
    let all = rows(&only_file(root));
    let texts = |name: &str| {
        let column = all.column_by_name(name).unwrap();
        let column = column.as_any().downcast_ref::<StringArray>().unwrap();
        let mut texts: Vec<Option<String>> = column.iter().map(|t| t.map(str::to_owned)).collect();
        texts.sort();
        texts
    };
    let some = |text: &str| Some(text.to_owned());
    let urls = [
        None,
        some("https://app.test/"),
        some("https://app.test/reset?utm_source=mail"),
    ];
    assert_eq!(texts("url"), urls);
    assert_eq!(texts("path"), [None, some("/"), some("/reset")]);
    let before = contents(root);
    assert_eq!(clean_urls(root, "p").unwrap(), 0);
    assert!(contents(root) == before);
}

/// So do the errors stored before capture cut the addresses they quote
/// (D-335), in their text and in the columns read from it. Nothing else of
/// them changes, nor what other events say.
#[test]
fn stored_errors_lose_the_query_strings_they_quote() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let t = Utc.with_ymd_and_hms(2026, 11, 20, 9, 0, 0).unwrap();
    let sent = |event: &str, properties: &str| {
        let mut e = ev("p", t);
        (e.event, e.properties) = (event.into(), properties.into());
        e
    };
    let quoted = r#"{"$message":"No \"x\" at https://app.test/reset?token=abc","$source":"https://app.test/a.js?v=1","$stack":"at f (https://app.test/reset?token=abc:3:14)","n":1}"#;
    let clean = r#"{"$message":"Plain","$stack":"at f (https://app.test/a.js:1:2)"}"#;
    let other = r#"{"note":"https://app.test/?kept=1"}"#;
    let (mut w, _) = Writer::open(root, FlushPolicy::default()).unwrap();
    w.append(&[
        sent("$error", quoted),
        sent("$error", clean),
        sent("$error", "not an object"),
        sent("export", other),
    ])
    .unwrap();
    w.flush().unwrap();
    assert_eq!(clean_urls(root, "p").unwrap(), 1);
    let all = rows(&only_file(root));
    let texts = |name: &str| {
        let column = all.column_by_name(name).unwrap();
        let column = column.as_any().downcast_ref::<StringArray>().unwrap();
        let mut texts: Vec<String> = column.iter().flatten().map(str::to_owned).collect();
        texts.sort();
        texts
    };
    let cut = r#"{"$message":"No \"x\" at https://app.test/reset","$source":"https://app.test/a.js","$stack":"at f (https://app.test/reset:3:14)","n":1}"#;
    let mut left = [cut, clean, other, "not an object"];
    left.sort_unstable();
    assert_eq!(texts("properties"), left);
    let message = r#"No \"x\" at https://app.test/reset"#;
    assert_eq!(texts("error_message"), [message, "Plain"]);
    assert_eq!(texts("error_source"), ["https://app.test/a.js"]);
    assert_eq!(
        texts("error_stack"),
        [
            "at f (https://app.test/a.js:1:2)",
            "at f (https://app.test/reset:3:14)"
        ]
    );
    let before = contents(root);
    assert_eq!(clean_urls(root, "p").unwrap(), 0);
    assert!(contents(root) == before);
}

/// What a crash cut short holds people's rows, and an erasure looks into
/// whole files only: the next start deletes it.
#[test]
fn a_start_deletes_what_a_crash_left_half_written() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_day(root, |i| i == 0);
    let events = day(root).join(".cut-short.tmp");
    fs::copy(only_file(root), &events).unwrap();
    let tables = openlens_storage::rollup::rollups_dir(root, "p").unwrap();
    let table = tables.join("date=2026-11-20/.person_day.tmp");
    fs::create_dir_all(table.parent().unwrap()).unwrap();
    fs::write(&table, b"cut short").unwrap();
    Writer::open(root, FlushPolicy::default()).unwrap();
    assert!(!events.exists() && !table.exists());
    assert_eq!(count_rows(root, "p").unwrap(), EVENTS);
}

/// A crash during a rewrite loses no event and repeats none. Before the new
/// file has its name, the old one is still the day. After, both are there:
/// compaction keeps one of each event, and the erasure is run again, as the
/// server does.
#[test]
fn a_crash_during_a_rewrite_loses_and_repeats_no_event() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_day(root, |i| i % 2 == 0);
    let old = only_file(root);
    let bytes = fs::read(&old).unwrap();
    // Stopped before the rename.
    let cut = day(root).join(".cut-short.tmp");
    fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
    assert_eq!(count_rows(root, "p").unwrap(), EVENTS);
    let erased = erase(root, "p", &gone()).unwrap();
    // Stopped before the removal.
    fs::write(&old, &bytes).unwrap();
    assert_eq!(compact(root, "p", Utc::now()).unwrap(), 1);
    assert_eq!(count_rows(root, "p").unwrap(), EVENTS);
    assert_eq!(erase(root, "p", &gone()).unwrap(), erased);
    assert_eq!(count_rows(root, "p").unwrap(), EVENTS - erased);
}

/// Put the day back as it was between the arrival of its only file and the
/// removal of `old`, the file that this one replaces.
fn not_removed_yet(root: &Path, old: &Path, bytes: &[u8]) {
    let new = only_file(root);
    let id = new.file_stem().unwrap().to_string_lossy();
    let name = old.file_name().unwrap().to_string_lossy();
    fs::write(old, bytes).unwrap();
    fs::write(
        day(root).join(format!(".{id}.replaces")),
        format!("{name}\n"),
    )
    .unwrap();
}

/// A crash between the arrival of the new file and the removal of the old
/// one: the old one, which holds the person who was erased, counts for
/// nothing and goes at the next start. Without a start, as when a removal
/// failed, the next compaction or erasure of the day finishes the work.
#[test]
fn a_replacement_cut_short_repeats_no_event_and_is_finished() {
    let finish: [fn(&Path); 3] = [
        |root| drop(Writer::open(root, FlushPolicy::default()).unwrap()),
        |root| assert_eq!(compact(root, "p", Utc::now()).unwrap(), 0),
        |root| assert_eq!(erase(root, "p", &gone()).unwrap(), 0),
    ];
    for finish in finish {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write_day(root, |i| i % 2 == 0);
        let old = only_file(root);
        let bytes = fs::read(&old).unwrap();
        let left = EVENTS - erase(root, "p", &gone()).unwrap();
        let done = contents(root);
        not_removed_yet(root, &old, &bytes);
        assert_eq!(count_rows(root, "p").unwrap(), left);
        let d = chrono::NaiveDate::from_ymd_opt(2026, 11, 20).unwrap();
        let sizes = openlens_storage::day_sizes(root, "p", d, d).unwrap();
        assert_eq!((sizes[0].files, sizes[0].rows), (1, left as u64));
        finish(root);
        assert!(contents(root) == done);
    }
}
