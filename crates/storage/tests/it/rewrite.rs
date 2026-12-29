//! Rewriting a day's files batch by batch (#1195): the rows that stay are
//! the same, whatever the size of the file and whatever stops the rewrite.

use super::*;
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use arrow::array::{Array, BooleanArray, RecordBatch, StringArray};
use openlens_storage::erase;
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
fn gone() -> HashSet<String> {
    HashSet::from(["gone".to_owned()])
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
