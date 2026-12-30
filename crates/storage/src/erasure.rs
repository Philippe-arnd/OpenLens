//! Erasing people from a project's files, and cleaning the page addresses
//! stored in them, those that errors quote too.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use arrow::array::{
    Array, ArrayRef, BooleanArray, RecordBatch, StringArray, TimestampMicrosecondArray,
};
use chrono::{DateTime, Utc};
use openlens_event::{address, names};
use parquet::arrow::ProjectionMask;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;

use crate::rewrite::rewrite_files_of;
use crate::{Result, project_dir, rollup, segments, typed};

/// The people to erase, each with the moment (microseconds since the Unix
/// epoch, UTC) before which their events go: `i64::MAX` for all of them
/// (D-301).
pub type People = HashMap<String, i64>;

/// The columns that say whose an event is and when it was sent: all that an
/// erasure reads of a file that holds none of its people.
const WHO_AND_WHEN: [&str; 3] = ["distinct_id", "timestamp", "received_at"];

/// Remove the events of these people from a project's files (#230,
/// right to erasure): each day file holding one is rewritten without them.
/// Returns the number of events removed. The WAL must be flushed first,
/// and nothing else may rewrite the files meanwhile (the caller holds the
/// maintenance lock).
///
/// # Errors
/// When a day or a rollup cannot be read or written: some of their events
/// may be left. The other days are erased all the same.
pub fn erase(root: &Path, project: &str, people: &People) -> Result<usize> {
    erase_at(root, project, people, Utc::now())
}

/// [`erase`], at `now`: it says which days can still be rolled up again.
///
/// # Errors
/// As [`erase`].
pub fn erase_at(root: &Path, project: &str, people: &People, now: DateTime<Utc>) -> Result<usize> {
    if people.is_empty() {
        return Ok(0);
    }
    let done = erase_files(root, project, people, now);
    // Also when it stopped half-way: a table computed before, with what is
    // gone now, must not be written.
    if !matches!(done, Ok((0, 0))) {
        rollup::erased(root, project);
    }
    done.map(|(events, _)| events)
}

/// [`erase`]: the events removed and the days of rollups changed.
fn erase_files(
    root: &Path,
    project: &str,
    people: &People,
    now: DateTime<Utc>,
) -> Result<(usize, usize)> {
    let pdir = project_dir(root, project)?;
    let (mut removed, mut failed) = (0, None);
    if pdir.is_dir() {
        for date in fs::read_dir(&pdir)? {
            let date = date?.path();
            if !date.is_dir() {
                continue;
            }
            let day = segments::day_of(&date);
            let done = rewrite_files_of(&date, holds(people), &mut |b: &RecordBatch| {
                let (kept, gone) = without_people(b, people)?;
                // Every table of the day may count them, also where their
                // rows say someone else: an anonymous id counts for the
                // person it is linked to. Before the events: a crash in
                // between leaves no count of them. A day that nothing could
                // roll up again keeps its tables, without their rows (below).
                if gone > 0
                    && let Some(day) = day
                    && rollup::made_again(root, project, day, now)
                {
                    rollup::forget_day(root, project, day)?;
                }
                Ok((kept, gone))
            });
            match done {
                Ok(n) => removed += n,
                Err(err) => failed = failed.or(Some(err)),
            }
        }
    }
    // The rollups hold these people too, also past retention (D-026).
    let tables = rollup::erase(root, project, people, now)?;
    failed.map_or(Ok((removed, tables)), Err)
}

/// [`erase`] for one day only (a day brought back from the cold tier,
/// #326). Returns the events removed.
pub fn erase_day(
    root: &Path,
    project: &str,
    day: chrono::NaiveDate,
    people: &People,
) -> Result<usize> {
    let dir = project_dir(root, project)?.join(format!("date={}", day.format("%Y-%m-%d")));
    if people.is_empty() || !dir.is_dir() {
        return Ok(0);
    }
    let removed = rewrite_files_of(&dir, holds(people), &mut |b: &RecordBatch| {
        without_people(b, people)
    });
    if !matches!(removed, Ok(0)) {
        rollup::erased(root, project);
    }
    removed
}

/// Whether a file has an event of `people` to remove. Most files of a
/// project have none, and an event's other columns are nearly all of its
/// size.
fn holds(people: &People) -> impl Fn(&Path) -> Result<bool> {
    move |file| {
        any(file, &WHO_AND_WHEN, |b| {
            staying(b, people).is_some_and(|s| s.false_count() > 0)
        })
    }
}

/// Whether `file` has rows that pass `test`, which gets these `columns` only.
fn any(file: &Path, columns: &[&str], test: impl Fn(&RecordBatch) -> bool) -> Result<bool> {
    let builder = ParquetRecordBatchReaderBuilder::try_new(fs::File::open(file)?)?;
    let mask = ProjectionMask::columns(builder.parquet_schema(), columns.iter().copied());
    for b in builder.with_projection(mask).build()? {
        if test(&b?) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Which rows of `b` an erasure of `people` leaves; `None` when it does not
/// say whose they are.
fn staying(b: &RecordBatch, people: &People) -> Option<BooleanArray> {
    let who: &StringArray = b.column_by_name("distinct_id")?.as_any().downcast_ref()?;
    let time = |name| -> Option<&TimestampMicrosecondArray> {
        b.column_by_name(name)?.as_any().downcast_ref()
    };
    let (sent, received) = (time("timestamp"), time("received_at"));
    // Older than the moment by either clock, or without a time: it goes.
    let before = |times: Option<&TimestampMicrosecondArray>, i: usize, until: i64| {
        times.is_none_or(|t| t.is_null(i) || t.value(i) < until)
    };
    let stays = |i: usize| {
        who.is_null(i)
            || people
                .get(who.value(i))
                .is_none_or(|&until| !before(sent, i, until) && !before(received, i, until))
    };
    Some((0..who.len()).map(|i| Some(stays(i))).collect())
}

/// `b` without the events of `people`, and how many they were.
fn without_people(b: &RecordBatch, people: &People) -> Result<(RecordBatch, usize)> {
    let Some(keep) = staying(b, people) else {
        return Ok((b.clone(), 0));
    };
    let gone = keep.false_count();
    Ok((arrow::compute::filter_record_batch(b, &keep)?, gone))
}

/// How capture cleans an address.
type Clean = fn(&str) -> String;

/// The columns that hold the address of a page, and how capture cleans each.
const ADDRESSES: [(&str, Clean); 2] = [
    ("url", openlens_event::clean_url),
    ("path", openlens_event::clean_path),
];

/// Clean the page addresses of a project's stored events as capture does
/// now (#290, D-302), and those its errors quote (D-335): files written
/// before that still hold query strings. So do the paths of the daily tables,
/// which outlive the events. A day that fails does not keep the others from
/// it. Returns the number of addresses, errors and tables changed. Same
/// preconditions as [`erase`].
///
/// # Errors
/// When a day or a table cannot be read or written: it keeps what it had.
pub fn clean_urls(root: &Path, project: &str) -> Result<usize> {
    let pdir = project_dir(root, project)?;
    let (mut changed, mut failed) = (0, None);
    let mut count = |done: Result<usize>| match done {
        Ok(n) => changed += n,
        Err(err) => failed = failed.take().or(Some(err)),
    };
    if pdir.is_dir() {
        for date in fs::read_dir(&pdir)? {
            let date = date?.path();
            if date.is_dir() {
                count(clean_dir(&date));
            }
        }
    }
    count(rollup::clean_paths(root, project));
    if changed > 0 || failed.is_some() {
        // A table computed with the addresses of before must not be written.
        rollup::erased(root, project);
    }
    failed.map_or(Ok(changed), Err)
}

/// [`clean_urls`] for the events of one day only (a day brought back from
/// the cold tier).
///
/// # Errors
/// When the day cannot be read or written.
pub fn clean_urls_of(root: &Path, project: &str, day: chrono::NaiveDate) -> Result<usize> {
    let dir = project_dir(root, project)?.join(format!("date={}", day.format("%Y-%m-%d")));
    if dir.is_dir() { clean_dir(&dir) } else { Ok(0) }
}

fn clean_dir(date: &Path) -> Result<usize> {
    let cleaned = |b: &RecordBatch| -> Result<(RecordBatch, usize)> {
        let (mut b, mut changed) = clean_errors(b)?;
        for (name, clean) in ADDRESSES {
            let (new, n) = clean_column(&b, name, clean)?;
            (b, changed) = (new, changed + n);
        }
        Ok((b, changed))
    };
    // What cannot be cleaned says why when the file is rewritten.
    let changes = |b: &RecordBatch| cleaned(b).map_or(true, |(_, n)| n > 0);
    let dirty = |file: &Path| -> Result<bool> {
        // `properties` are most of a file: read only where there are errors.
        Ok(any(file, &ADDRESSES.map(|(name, _)| name), changes)?
            || any(file, &["event"], |b| !errors(b).is_empty())?
                && any(file, &["event", "properties"], changes)?)
    };
    rewrite_files_of(date, dirty, &mut |b: &RecordBatch| cleaned(b))
}

/// The text column `name` of `b`.
fn text<'a>(b: &'a RecordBatch, name: &str) -> Option<&'a StringArray> {
    b.column_by_name(name)?.as_any().downcast_ref()
}

/// The rows of `b` that are errors.
fn errors(b: &RecordBatch) -> Vec<usize> {
    let is_error = |e: Option<&str>| e == Some(names::ERROR);
    text(b, "event").map_or_else(Vec::new, |events| {
        let rows = events.iter().enumerate();
        rows.filter(|(_, e)| is_error(*e)).map(|(i, _)| i).collect()
    })
}

/// `b` with the addresses that its errors quote cut as capture does (D-335),
/// and how many errors that changed.
fn clean_errors(b: &RecordBatch) -> Result<(RecordBatch, usize)> {
    let Some(properties) = text(b, "properties") else {
        return Ok((b.clone(), 0));
    };
    let cut: HashMap<usize, String> = errors(b)
        .into_iter()
        .filter(|&i| properties.is_valid(i))
        .filter_map(|i| Some((i, address::cut_in_stored_error(properties.value(i))?)))
        .collect();
    if cut.is_empty() {
        return Ok((b.clone(), 0));
    }
    let new: StringArray = properties
        .iter()
        .enumerate()
        .map(|(i, old)| cut.get(&i).map(String::as_str).or(old))
        .collect();
    let mut cols = b.columns().to_vec();
    cols[b.schema().index_of("properties")?] = Arc::new(new) as ArrayRef;
    let b = RecordBatch::try_new(b.schema(), cols)?;
    Ok((typed::reread_errors(&b)?, cut.len()))
}

/// `b` with `clean` applied to its text column `name`, and how many rows
/// that changed. A text with nothing left is no text, as at capture.
pub(crate) fn clean_column(
    b: &RecordBatch,
    name: &str,
    clean: Clean,
) -> Result<(RecordBatch, usize)> {
    let column = b.schema().index_of(name).ok().and_then(|i| {
        let texts: &StringArray = b.column(i).as_any().downcast_ref()?;
        Some((i, texts))
    });
    let Some((idx, texts)) = column else {
        return Ok((b.clone(), 0));
    };
    let mut changed = 0;
    let cleaned: StringArray = texts
        .iter()
        .map(|text| {
            let new = clean(text?);
            changed += usize::from(Some(new.as_str()) != text);
            Some(new).filter(|t| !t.is_empty())
        })
        .collect();
    if changed == 0 {
        return Ok((b.clone(), 0));
    }
    let mut cols = b.columns().to_vec();
    cols[idx] = Arc::new(cleaned) as ArrayRef;
    Ok((RecordBatch::try_new(b.schema(), cols)?, changed))
}
