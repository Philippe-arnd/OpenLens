//! Erasing people from a project's files, and cleaning the page URLs
//! stored in them. Moved out of lib.rs as is (#307).

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use arrow::array::{Array, ArrayRef, RecordBatch};

use crate::rewrite::rewrite_day;
use crate::{Result, project_dir, rollup, segments};

/// Remove every event of these people from a project's files (#230,
/// right to erasure): each day file holding one is rewritten without them.
/// Returns the number of events removed. The WAL must be flushed first,
/// and nothing else may rewrite the files meanwhile (the caller holds the
/// maintenance lock).
pub fn erase(root: &Path, project: &str, ids: &HashSet<String>) -> Result<usize> {
    if ids.is_empty() {
        return Ok(0);
    }
    let done = erase_files(root, project, ids);
    // Also when it stopped half-way: a table computed before, with what is
    // gone now, must not be written.
    if !matches!(done, Ok((0, 0))) {
        rollup::bump();
    }
    done.map(|(events, _)| events)
}

/// [`erase`]: the events removed and the days of rollups changed.
fn erase_files(root: &Path, project: &str, ids: &HashSet<String>) -> Result<(usize, usize)> {
    let pdir = project_dir(root, project)?;
    let mut removed = 0;
    if pdir.is_dir() {
        for date in fs::read_dir(&pdir)? {
            let date = date?.path();
            if !date.is_dir() {
                continue;
            }
            let day = segments::day_of(&date);
            removed += rewrite_day(&date, &mut |b: &RecordBatch| {
                let (kept, gone) = without_people(b, ids)?;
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
            })?;
        }
    }
    // The rollups hold these people too, also past retention (D-026).
    Ok((removed, rollup::erase(root, project, ids)?))
}

/// [`erase`] for one day only (a day brought back from the cold tier,
/// #326). Returns the events removed.
pub fn erase_day(
    root: &Path,
    project: &str,
    day: chrono::NaiveDate,
    ids: &HashSet<String>,
) -> Result<usize> {
    let dir = project_dir(root, project)?.join(format!("date={}", day.format("%Y-%m-%d")));
    if ids.is_empty() || !dir.is_dir() {
        return Ok(0);
    }
    let removed = rewrite_day(&dir, &mut |b: &RecordBatch| without_people(b, ids));
    if !matches!(removed, Ok(0)) {
        rollup::bump();
    }
    removed
}

/// `b` without the events of `ids`, and how many they were.
fn without_people(b: &RecordBatch, ids: &HashSet<String>) -> Result<(RecordBatch, usize)> {
    let Some(col) = b
        .column_by_name("distinct_id")
        .and_then(|c| c.as_any().downcast_ref::<arrow::array::StringArray>())
    else {
        return Ok((b.clone(), 0));
    };
    let keep: arrow::array::BooleanArray = (0..col.len())
        .map(|i| Some(col.is_null(i) || !ids.contains(col.value(i))))
        .collect();
    let gone = b.num_rows() - keep.true_count();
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
