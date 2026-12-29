//! Rewriting a day's files through a function (#1195): erasing someone,
//! trimming old clicks and texts, cleaning URLs and moving events to
//! another environment.
//!
//! A file goes through batch by batch. Its batches used to be kept in a
//! list, then joined into one: the whole day was in memory twice.

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use arrow::array::RecordBatch;
use parquet::arrow::ArrowWriter;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;

use crate::{Result, event_schema, sync_dir, typed, writer_props};

/// Rewrite each Parquet file of the day directory `date` through `f`, which
/// returns the new batch and how many of its rows it changed (none: the
/// batch as it was). `f` gets every batch once, in the order of the file:
/// it may count what it sees. A file is written again only when something
/// changed, and deleted when nothing is left. Returns the total.
pub(crate) fn rewrite_day(
    date: &Path,
    f: &mut impl FnMut(&RecordBatch) -> Result<(RecordBatch, usize)>,
) -> Result<usize> {
    rewrite_files_of(date, |_| Ok(true), f)
}

/// [`rewrite_day`] for the files that `wanted` says have something to change:
/// the others are not read.
pub(crate) fn rewrite_files_of(
    date: &Path,
    wanted: impl Fn(&Path) -> Result<bool>,
    f: &mut impl FnMut(&RecordBatch) -> Result<(RecordBatch, usize)>,
) -> Result<usize> {
    let files: Vec<PathBuf> = fs::read_dir(date)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "parquet"))
        .collect();
    let mut total = 0;
    for file in files {
        if wanted(&file)? {
            total += rewrite_file(date, &file, f)?;
        }
    }
    Ok(total)
}

/// [`rewrite_day`] for one file of `dir`. On an error the file stays as it
/// was.
fn rewrite_file(
    dir: &Path,
    file: &Path,
    f: &mut impl FnMut(&RecordBatch) -> Result<(RecordBatch, usize)>,
) -> Result<usize> {
    let name = uuid::Uuid::now_v7().to_string();
    let tmp = dir.join(format!(".{name}.tmp"));
    let (changed, left) = match write_aside(file, &tmp, f) {
        Ok(done) => done,
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
    };
    if changed == 0 {
        return Ok(0);
    }
    if left == 0 {
        fs::remove_file(&tmp)?;
        fs::remove_file(file)?;
        sync_dir(dir)?;
        return Ok(changed);
    }
    replace(dir, &tmp, &dir.join(format!("{name}.parquet")), [file])?;
    Ok(changed)
}

/// Write `file` as `f` makes it into `tmp`, synced on return. Returns the
/// rows changed and the rows left. Nothing is written before the first
/// change, nor finished when no row is left.
fn write_aside(
    file: &Path,
    tmp: &Path,
    f: &mut impl FnMut(&RecordBatch) -> Result<(RecordBatch, usize)>,
) -> Result<(usize, usize)> {
    let mut writer: Option<ArrowWriter<File>> = None;
    let (mut changed, mut left) = (0, 0);
    for b in open(file)?.build()? {
        let (new, n) = f(&b?)?;
        if n > 0 && writer.is_none() {
            let mut w =
                ArrowWriter::try_new(File::create(tmp)?, event_schema(), Some(writer_props()?))?;
            // The rows before the first change come from the file again:
            // `f` has already had them.
            if left > 0 {
                for b in open(file)?.with_limit(left).build()? {
                    write(&mut w, &b?)?;
                }
            }
            writer = Some(w);
        }
        changed += n;
        left += new.num_rows();
        if let Some(w) = writer.as_mut() {
            write(w, &new)?;
        }
    }
    if let Some(w) = writer.filter(|_| left > 0) {
        w.into_inner()?.sync_all()?;
    }
    Ok((changed, left))
}

fn open(file: &Path) -> Result<ParquetRecordBatchReaderBuilder<File>> {
    Ok(ParquetRecordBatchReaderBuilder::try_new(File::open(file)?)?)
}

/// Add `batch` to the file. A batch written before the typed columns gets
/// them (#449).
fn write(w: &mut ArrowWriter<File>, batch: &RecordBatch) -> Result<()> {
    Ok(w.write(&typed::conform(batch)?)?)
}

/// Put `tmp`, finished and synced, in place as `dst`, then remove the files
/// `old` that it replaces. The new file is durable before an old one goes,
/// so a crash loses nothing:
/// - before the rename, the old files are the day. Readers, compaction and
///   backups pass over a name in `.tmp`;
/// - between the rename and the last removal, both hold the rows. The next
///   compaction of the day keeps one of each.
///
/// `dst` must be a new name: backups and the copy on S3 know a day's files
/// by their names, so a name never changes its content.
pub(crate) fn replace<P: AsRef<Path>>(
    dir: &Path,
    tmp: &Path,
    dst: &Path,
    old: impl IntoIterator<Item = P>,
) -> Result<()> {
    fs::rename(tmp, dst)?;
    sync_dir(dir)?;
    for f in old {
        fs::remove_file(f)?;
    }
    sync_dir(dir)
}
