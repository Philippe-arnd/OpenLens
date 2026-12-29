//! Day files that come back from another copy (the cold tier, #326) joined
//! with the day on disk, one row per event.

use std::collections::HashSet;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use arrow::array::{Array, BooleanArray, StringArray};
use chrono::NaiveDate;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use parquet::arrow::{ArrowWriter, ProjectionMask};

use crate::recent::uuid_key;
use crate::{Result, event_schema, project_dir, sync_dir, typed, writer_props};

/// Move `files` into the day `day` of `project`, without the events the day
/// already has. A rewrite (compaction, erasure, trimming) always gives its
/// file a later UUID v7 name than the ones it replaces, so of two versions
/// of an event the one in the last file by name is kept, and what is on
/// disk comes before what comes back. Returns the events added. `files`
/// are consumed, and must be on the same filesystem as `root`; the caller
/// holds the maintenance lock.
pub fn take_back(root: &Path, project: &str, day: NaiveDate, files: &[PathBuf]) -> Result<usize> {
    let pdir = project_dir(root, project)?;
    let dir = pdir.join(format!("date={}", day.format("%Y-%m-%d")));
    let mut seen = HashSet::new();
    if dir.is_dir() {
        for entry in fs::read_dir(&dir)? {
            let file = entry?.path();
            if file.extension().is_some_and(|x| x == "parquet") {
                read_uuids(&file, &mut seen)?;
            }
        }
    }
    let mut newest_first = files.to_vec();
    newest_first.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
    let mut added = 0;
    for file in &newest_first {
        added += add(&pdir, &dir, file, &mut seen)?;
    }
    Ok(added)
}

/// Add the uuids of a file's events to `seen`.
fn read_uuids(file: &Path, seen: &mut HashSet<u128>) -> Result<()> {
    let builder = ParquetRecordBatchReaderBuilder::try_new(File::open(file)?)?;
    let mask = ProjectionMask::columns(builder.parquet_schema(), ["uuid"]);
    for batch in builder.with_projection(mask).build()? {
        let batch = batch?;
        if let Some(col) = batch
            .column_by_name("uuid")
            .and_then(|c| c.as_any().downcast_ref::<StringArray>())
        {
            seen.extend(col.iter().flatten().map(uuid_key));
        }
    }
    Ok(())
}

/// Put the events of `file` that are not in `seen` into `dir`: the file as
/// it is when all of them are new, else a new file with the others.
fn add(pdir: &Path, dir: &Path, file: &Path, seen: &mut HashSet<u128>) -> Result<usize> {
    let part = file.with_extension("part");
    let reader = ParquetRecordBatchReaderBuilder::try_new(File::open(file)?)?.build()?;
    let mut writer =
        ArrowWriter::try_new(File::create(&part)?, event_schema(), Some(writer_props()?))?;
    let (mut rows, mut kept) = (0, 0);
    for batch in reader {
        let batch = typed::conform(&batch?)?;
        rows += batch.num_rows();
        let new = match batch
            .column_by_name("uuid")
            .and_then(|c| c.as_any().downcast_ref::<StringArray>())
        {
            Some(col) => {
                let keep: BooleanArray = (0..col.len())
                    .map(|i| Some(col.is_null(i) || seen.insert(uuid_key(col.value(i)))))
                    .collect();
                arrow::compute::filter_record_batch(&batch, &keep)?
            }
            None => batch,
        };
        kept += new.num_rows();
        writer.write(&new)?;
    }
    writer.into_inner()?.sync_all()?;
    if kept > 0 {
        if !dir.is_dir() {
            fs::create_dir_all(dir)?;
            sync_dir(pdir)?;
        }
        match file.file_name() {
            Some(name) if kept == rows => fs::rename(file, dir.join(name))?,
            _ => fs::rename(&part, dir.join(format!("{}.parquet", uuid::Uuid::now_v7())))?,
        }
        sync_dir(dir)?;
    }
    for left in [file, part.as_path()] {
        if left.exists() {
            fs::remove_file(left)?;
        }
    }
    Ok(kept)
}
