//! Erasing people from a project's files, and cleaning the page URLs
//! stored in them. Moved out of lib.rs as is (#307).

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use arrow::array::{
    Array, ArrayRef, BooleanArray, RecordBatch, StringArray, TimestampMicrosecondArray,
};
use parquet::arrow::ProjectionMask;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;

use crate::rewrite::{rewrite_day, rewrite_files_of};
use crate::{Result, project_dir, rollup, segments};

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
    if people.is_empty() {
        return Ok(0);
    }
    let done = erase_files(root, project, people);
    // Also when it stopped half-way: a table computed before, with what is
    // gone now, must not be written.
    if !matches!(done, Ok((0, 0))) {
        rollup::bump();
    }
    done.map(|(events, _)| events)
}

/// [`erase`]: the events removed and the days of rollups changed.
fn erase_files(root: &Path, project: &str, people: &People) -> Result<(usize, usize)> {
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
                // between leaves no count of them.
                if gone > 0
                    && let Some(day) = day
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
    let tables = rollup::erase(root, project, people)?;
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
        rollup::bump();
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

/// Clean the page URL of every stored event with
/// [`openlens_event::clean_url`] (#290): files written before URLs were
/// cleaned at capture still hold query strings. Returns the number of
/// URLs changed. Same preconditions as [`erase`].
pub fn clean_urls(root: &Path, project: &str) -> Result<usize> {
    rewrite_files(root, project, |b| {
        let Some((idx, col)) = b.schema().index_of("url").ok().and_then(|i| {
            b.column(i)
                .as_any()
                .downcast_ref::<arrow::array::StringArray>()
                .map(|c| (i, c.clone()))
        }) else {
            return Ok((b.clone(), 0));
        };
        let mut changed = 0;
        let cleaned: arrow::array::StringArray = col
            .iter()
            .map(|v| {
                v.map(|u| {
                    let c = openlens_event::clean_url(u);
                    if c != u {
                        changed += 1;
                    }
                    c
                })
            })
            .collect();
        if changed == 0 {
            return Ok((b.clone(), 0));
        }
        let mut cols = b.columns().to_vec();
        cols[idx] = Arc::new(cleaned) as ArrayRef;
        Ok((RecordBatch::try_new(b.schema(), cols)?, changed))
    })
}

/// Rewrite each day file of a project through `f`, which returns the new
/// batch and how many rows it changed. A file is rewritten only when
/// something changed, and deleted when nothing is left. Returns the total.
fn rewrite_files(
    root: &Path,
    project: &str,
    mut f: impl FnMut(&RecordBatch) -> Result<(RecordBatch, usize)>,
) -> Result<usize> {
    let pdir = project_dir(root, project)?;
    if !pdir.is_dir() {
        return Ok(0);
    }
    let mut total = 0;
    for date in fs::read_dir(&pdir)? {
        let date = date?.path();
        if date.is_dir() {
            total += rewrite_day(&date, &mut f)?;
        }
    }
    Ok(total)
}
