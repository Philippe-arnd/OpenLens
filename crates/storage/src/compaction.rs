//! Compaction of one day as a streaming merge (#418, part 3).
//!
//! Compaction used to load every segment of the day, concatenate them, drop
//! repeated uuids and sort the result: four copies of the day in memory, so
//! a day of 4 M events held more than a gigabyte. Segments are now sorted
//! by (event, timestamp) when they are written, so the day is a k-way merge
//! of sorted inputs, written through one Parquet writer in row groups: about
//! one batch per input stays in memory, and what waits to be written, bounded
//! in rows and in bytes, whatever the size of the day.
//!
//! The output is every row, sorted by (event, timestamp), one per event name
//! and uuid. A resent event keeps its name, so it is stored once, and the
//! uuids seen are forgotten when the name changes (#1195): what stays in
//! memory is the uuids of one event name, not those of the day.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use arrow::array::{Array, RecordBatch, StringArray, TimestampMicrosecondArray};
use parquet::arrow::ArrowWriter;
use parquet::arrow::ProjectionMask;
use parquet::arrow::arrow_reader::{ParquetRecordBatchReader, ParquetRecordBatchReaderBuilder};

use crate::recent::uuid_key;
use crate::replaced::{replace, settle};
use crate::{Result, StorageError, event_schema, sorted, write_tmp, writer_props};

/// Rows read from each input at a time.
const READ_ROWS: usize = 8192;
/// Rows per batch handed to the writer (one row group each).
const WRITE_ROWS: usize = 64 * 1024;
/// Bytes that wait in memory before they are written, whatever the rows. A
/// protection: the properties of one event can have 64 kB, so that many rows
/// could take 4 GB. Rows of the usual width reach [`WRITE_ROWS`] first.
const WRITE_BYTES: usize = 64 * 1024 * 1024;

/// Merge the Parquet files of `dir` into one when it holds at least
/// `min_files`. Returns whether it did.
pub(crate) fn compact_dir(dir: &Path, min_files: usize) -> Result<bool> {
    let files = settle(dir)?;
    if files.len() < min_files {
        return Ok(false);
    }
    // Segments written before #418 part 3 were not sorted: sort each on its
    // own first (one small file at a time).
    let mut inputs = Vec::with_capacity(files.len());
    for f in files {
        if is_sorted(&f)? {
            inputs.push(f);
        } else {
            let batch = sorted(&read_all(&f)?)?;
            inputs.push(put(dir, |tmp| write_tmp(tmp, &batch), &[f])?);
        }
    }
    let whole = |tmp: &Path| merge(&inputs, tmp, WRITE_ROWS, WRITE_BYTES).map(|_| ());
    put(dir, whole, &inputs)?;
    Ok(true)
}

/// Put the file that `write` makes in `dir`, in place of `old`. Returns its
/// path.
fn put(dir: &Path, write: impl FnOnce(&Path) -> Result<()>, old: &[PathBuf]) -> Result<PathBuf> {
    let name = uuid::Uuid::now_v7().to_string();
    let tmp = dir.join(format!(".{name}.tmp"));
    let dst = dir.join(format!("{name}.parquet"));
    if let Err(e) = write(&tmp) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    replace(dir, &tmp, &dst, old)?;
    Ok(dst)
}

/// Every row of one (small) file.
fn read_all(path: &Path) -> Result<RecordBatch> {
    let reader = ParquetRecordBatchReaderBuilder::try_new(File::open(path)?)?.build()?;
    let mut batches = Vec::new();
    for b in reader {
        batches.push(crate::typed::conform(&b?)?);
    }
    Ok(arrow::compute::concat_batches(&event_schema(), &batches)?)
}

/// Whether a file's rows are in (event, timestamp) order, reading only
/// those two columns.
fn is_sorted(path: &Path) -> Result<bool> {
    let builder = ParquetRecordBatchReaderBuilder::try_new(File::open(path)?)?;
    let mask = ProjectionMask::columns(builder.parquet_schema(), ["event", "timestamp"]);
    let reader = builder
        .with_projection(mask)
        .with_batch_size(READ_ROWS)
        .build()?;
    // The last key of the previous batch.
    let mut last: Option<(String, i64)> = None;
    for b in reader {
        let b = b?;
        let (Some(ev), Some(ts)) = (strings(&b, "event"), times(&b, "timestamp")) else {
            return Ok(false);
        };
        let n = b.num_rows();
        for i in 0..n {
            let here = (ev.value(i), ts.value(i));
            let before = match i {
                0 => last.as_ref().map(|(e, t)| (e.as_str(), *t)),
                _ => Some((ev.value(i - 1), ts.value(i - 1))),
            };
            if before.is_some_and(|b| b > here) {
                return Ok(false);
            }
        }
        if n > 0 {
            last = Some((ev.value(n - 1).to_owned(), ts.value(n - 1)));
        }
    }
    Ok(true)
}

fn strings<'a>(b: &'a RecordBatch, name: &str) -> Option<&'a StringArray> {
    b.column_by_name(name)?.as_any().downcast_ref()
}

fn times<'a>(b: &'a RecordBatch, name: &str) -> Option<&'a TimestampMicrosecondArray> {
    b.column_by_name(name)?.as_any().downcast_ref()
}

/// One sorted input and the batch it is at.
struct Cursor {
    reader: ParquetRecordBatchReader,
    /// Index of the current batch in the merge's `held` list.
    held: usize,
    row: usize,
    rows: usize,
    /// The bytes of one row of the current batch, on average.
    width: usize,
    /// The event name of the current row, shared with the rows before it
    /// that have the same one.
    event: Rc<str>,
}

/// Merge sorted `inputs` into the Parquet file `out`, at most `most_rows`
/// or about `most_bytes` at a time. Returns the most rows written at once.
fn merge(inputs: &[PathBuf], out: &Path, most_rows: usize, most_bytes: usize) -> Result<usize> {
    let schema = event_schema();
    let mut writer =
        ArrowWriter::try_new(File::create(out)?, schema.clone(), Some(writer_props()?))?;
    // Batches still referenced by a cursor or by rows waiting to be written.
    let mut held: Vec<RecordBatch> = Vec::new();
    let mut cursors: Vec<Cursor> = Vec::new();
    let mut heap: BinaryHeap<Reverse<(Rc<str>, i64, usize)>> = BinaryHeap::new();
    for path in inputs {
        let reader = ParquetRecordBatchReaderBuilder::try_new(File::open(path)?)?
            .with_batch_size(READ_ROWS)
            .build()?;
        let mut c = Cursor {
            reader,
            held: 0,
            row: 0,
            rows: 0,
            width: 0,
            event: Rc::from(""),
        };
        if advance(&mut c, &mut held)? {
            let (e, t) = key(&held, &mut c)?;
            heap.push(Reverse((e, t, cursors.len())));
            cursors.push(c);
        }
    }
    // The uuids written under the event name `name`. Two copies of an event
    // may be far apart there: each send corrects the client's clock again.
    let mut seen: HashSet<u128> = HashSet::new();
    let mut name: Rc<str> = Rc::from("");
    let mut pending: Vec<(usize, usize)> = Vec::new();
    // The bytes read since the last write, repeated rows included: the batch
    // they are in stays in memory too.
    let (mut waiting, mut largest) = (0, 0);
    while let Some(Reverse((event, _, i))) = heap.pop() {
        if event != name {
            seen.clear();
            name = event;
        }
        let Some(c) = cursors.get_mut(i) else {
            return Err(StorageError::Io(std::io::Error::other("merge cursor")));
        };
        let uuid = held
            .get(c.held)
            .and_then(|b| strings(b, "uuid"))
            .map(|u| (u.is_null(c.row), u.value(c.row)));
        let keep = match uuid {
            Some((false, u)) => seen.insert(uuid_key(u)),
            _ => true,
        };
        if keep {
            pending.push((c.held, c.row));
        }
        waiting += c.width;
        c.row += 1;
        let more = c.row < c.rows || advance(c, &mut held)?;
        if more {
            let (e, t) = key(&held, c)?;
            heap.push(Reverse((e, t, i)));
        }
        if pending.len() >= most_rows || waiting >= most_bytes {
            largest = largest.max(pending.len());
            waiting = 0;
            flush(&mut writer, &mut held, &mut cursors, &mut pending)?;
            // The writer keeps a row group in memory until it is full.
            if writer.in_progress_size() >= most_bytes {
                writer.flush()?;
            }
        }
    }
    largest = largest.max(pending.len());
    flush(&mut writer, &mut held, &mut cursors, &mut pending)?;
    let file = writer.into_inner()?;
    file.sync_all()?;
    Ok(largest)
}

/// Load the cursor's next non-empty batch; false at the end of its file.
fn advance(c: &mut Cursor, held: &mut Vec<RecordBatch>) -> Result<bool> {
    for b in c.reader.by_ref() {
        // Segments written before the typed columns get them here (#449).
        let b = crate::typed::conform(&b?)?;
        if b.num_rows() > 0 {
            c.rows = b.num_rows();
            c.width = b.get_array_memory_size().div_ceil(c.rows);
            c.row = 0;
            c.held = held.len();
            held.push(b);
            return Ok(true);
        }
    }
    Ok(false)
}

/// The sort key of the row the cursor is at.
fn key(held: &[RecordBatch], c: &mut Cursor) -> Result<(Rc<str>, i64)> {
    let Some(b) = held.get(c.held) else {
        return Err(StorageError::Io(std::io::Error::other("merge batch")));
    };
    match (strings(b, "event"), times(b, "timestamp")) {
        (Some(e), Some(t)) => {
            let name = e.value(c.row);
            if *c.event != *name {
                c.event = Rc::from(name);
            }
            Ok((c.event.clone(), t.value(c.row)))
        }
        _ => Err(StorageError::Io(std::io::Error::other(
            "segment without event or timestamp",
        ))),
    }
}

/// Write the pending rows, then keep only the batches cursors still use.
fn flush(
    writer: &mut ArrowWriter<File>,
    held: &mut Vec<RecordBatch>,
    cursors: &mut [Cursor],
    pending: &mut Vec<(usize, usize)>,
) -> Result<()> {
    if !pending.is_empty() {
        let refs: Vec<&RecordBatch> = held.iter().collect();
        let out = arrow::compute::interleave_record_batch(&refs, pending)?;
        writer.write(&out)?;
        pending.clear();
    }
    let mut kept = Vec::with_capacity(cursors.len());
    for c in cursors.iter_mut() {
        if let Some(b) = held.get(c.held) {
            kept.push(b.clone());
            c.held = kept.len() - 1;
        }
    }
    *held = kept;
    Ok(())
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;
    use openlens_event::Event;

    use super::*;

    /// 400 events, one every two seconds from `from`, whose properties have
    /// `width` bytes.
    fn events(from: u32, width: usize) -> Vec<Event> {
        let day = NaiveDate::from_ymd_opt(2026, 11, 20).unwrap();
        let start = day.and_hms_opt(9, 0, 0).unwrap().and_utc();
        (0..400)
            .map(|i| {
                let at = start + chrono::Duration::seconds(i64::from(from + 2 * i));
                Event {
                    uuid: uuid::Uuid::now_v7().to_string(),
                    project: "p".into(),
                    event: "$pageview".into(),
                    distinct_id: "u1".into(),
                    session_id: None,
                    timestamp: at,
                    received_at: at,
                    url: None,
                    path: None,
                    feature: None,
                    role: None,
                    account: None,
                    plan: None,
                    environment: "production".into(),
                    release: None,
                    flags: None,
                    properties: format!("{{\"text\":\"{}\"}}", "x".repeat(width)),
                }
            })
            .collect()
    }

    /// A segment of these events.
    fn segment(dir: &Path, from: u32, width: usize) -> PathBuf {
        let events = events(from, width);
        let all: Vec<&Event> = events.iter().collect();
        let file = dir.join(format!("{from}.parquet"));
        write_tmp(&file, &sorted(&crate::to_batch(&all).unwrap()).unwrap()).unwrap();
        file
    }

    /// The events of a day go in segments of a bounded size, in order, and
    /// one that is longer than that still has its place.
    #[test]
    fn a_flush_makes_segments_of_a_bounded_size() {
        let mut events = events(0, 1_000);
        events[7].properties = "x".repeat(50_000);
        let all: Vec<&Event> = events.iter().collect();
        let parts = crate::parts(&all, 20_000);
        assert_eq!(parts.concat(), all);
        for part in &parts {
            let size: usize = part.iter().map(|e| e.properties.len()).sum();
            assert!(
                !part.is_empty() && (size <= 20_000 || part.len() == 1),
                "{size}"
            );
        }
        assert_eq!(crate::parts(&all, usize::MAX).len(), 1);
        assert!(crate::parts(&[], 1).is_empty());
    }

    /// Wide rows are written a few at a time, and none is lost or moved.
    #[test]
    fn what_waits_to_be_written_is_bounded_in_bytes_too() {
        let dir = tempfile::tempdir().unwrap();
        let inputs = [segment(dir.path(), 0, 4_000), segment(dir.path(), 1, 4_000)];
        let merged = |name: &str, most_bytes: usize| {
            let out = dir.path().join(name);
            let largest = merge(&inputs, &out, WRITE_ROWS, most_bytes).unwrap();
            (largest, read_all(&out).unwrap())
        };
        let (largest, whole) = merged("whole", WRITE_BYTES);
        assert_eq!((largest, whole.num_rows()), (800, 800));
        // Each row has 4,000 bytes at least.
        let (largest, in_parts) = merged("parts", 400_000);
        assert!((1..=100).contains(&largest), "{largest} rows at once");
        assert_eq!(in_parts, whole);
        assert!(is_sorted(&dir.path().join("parts")).unwrap());
    }
}
