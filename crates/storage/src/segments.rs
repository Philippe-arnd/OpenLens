//! Facts read from segment files: file lists, row counts, environments (#447), moved out of lib.rs (#307).

use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;

use crate::replaced::current;
use crate::{Result, project_dir};

/// Every segment file of a project, without those that a new one is
/// replacing.
pub fn segment_files(root: &Path, project: &str) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut stack = vec![project_dir(root, project)?];
    while let Some(dir) = stack.pop() {
        let (dirs, here): (Vec<_>, Vec<_>) = listed(&dir)?.into_iter().partition(|p| p.is_dir());
        stack.extend(dirs);
        files.extend(current(here)?);
    }
    Ok(files)
}

/// What the directory `dir` holds; nothing when it is not there, or not any
/// more: the retention and the copy to S3 take days away while others read.
pub(crate) fn listed(dir: &Path) -> Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(dir) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    entries.map(|e| Ok(e?.path())).collect()
}

/// When the segment file `name` was written: its name is a UUID v7. `None`
/// for any other name.
pub fn written_at(name: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    let id = uuid::Uuid::try_parse(name.strip_suffix(".parquet")?).ok()?;
    let millis = (id.get_version_num() == 7).then(|| id.as_u128() >> 80)?;
    chrono::DateTime::from_timestamp_millis(i64::try_from(millis).ok()?)
}

/// The directory of the [`cold_marker`]s of every project.
pub fn cold_markers(root: &Path) -> PathBuf {
    root.join("cold")
}

/// The file that is there while the events of `day` are on S3 (D-031). The
/// server writes it. The day can still have files here: events that came
/// late, or that an import brought.
pub fn cold_marker(root: &Path, project: &str, day: chrono::NaiveDate) -> PathBuf {
    cold_markers(root)
        .join(format!("project={project}"))
        .join(format!("date={}", day.format("%Y-%m-%d")))
}

/// What one segment holds that the board shows: its row count (from the
/// footer) and the environments of its rows (from the `environment`
/// column alone, which is dictionary-encoded and small).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SegmentFacts {
    /// Rows in the segment.
    pub rows: usize,
    /// Distinct environments in the segment.
    pub environments: std::collections::BTreeSet<String>,
}

/// Read the [`SegmentFacts`] of one segment file.
pub fn segment_facts(path: &Path) -> Result<SegmentFacts> {
    let builder = ParquetRecordBatchReaderBuilder::try_new(File::open(path)?)?;
    let rows = usize::try_from(builder.metadata().file_metadata().num_rows()).unwrap_or(0);
    let mut environments = std::collections::BTreeSet::new();
    let schema = builder.parquet_schema();
    if let Some(idx) = schema
        .columns()
        .iter()
        .position(|c| c.name() == "environment")
    {
        let mask = parquet::arrow::ProjectionMask::leaves(schema, [idx]);
        for batch in builder.with_projection(mask).build()? {
            let batch = batch?;
            if let Some(col) = batch
                .column(0)
                .as_any()
                .downcast_ref::<arrow::array::StringArray>()
            {
                for v in col.iter().flatten() {
                    if !environments.contains(v) {
                        environments.insert(v.to_owned());
                    }
                }
            }
        }
    }
    Ok(SegmentFacts { rows, environments })
}

/// Count rows in all segments of a project (used by tests and `verify`).
pub fn count_rows(root: &Path, project: &str) -> Result<usize> {
    let mut total = 0;
    for p in segment_files(root, project)? {
        let meta = ParquetRecordBatchReaderBuilder::try_new(File::open(&p)?)?;
        total += usize::try_from(meta.metadata().file_metadata().num_rows()).unwrap_or(0);
    }
    Ok(total)
}

/// What one UTC day of a project's events weighs on disk (#514): enough to
/// estimate what reading it costs, without reading it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DaySize {
    /// The UTC day (its `date=` partition).
    pub day: chrono::NaiveDate,
    /// Segment files in the day.
    pub files: usize,
    /// Their size on disk, in bytes.
    pub bytes: u64,
    /// Their rows, from the Parquet footers.
    pub rows: u64,
}

/// The [`DaySize`] of each stored day of `project` from `from` to `to`
/// (UTC days, both included), oldest first. Only the file sizes and the
/// Parquet footers are read, never the rows. A day with no segment is
/// absent; a file compacted away while it is read is skipped.
pub fn day_sizes(
    root: &Path,
    project: &str,
    from: chrono::NaiveDate,
    to: chrono::NaiveDate,
) -> Result<Vec<DaySize>> {
    let mut out = Vec::new();
    for dir in listed(&project_dir(root, project)?)? {
        let Some(day) = day_of(&dir) else {
            continue;
        };
        if day < from || day > to || !dir.is_dir() {
            continue;
        }
        let mut size = DaySize {
            day,
            files: 0,
            bytes: 0,
            rows: 0,
        };
        for path in current(listed(&dir)?)? {
            let (Ok(meta), Ok(f)) = (fs::metadata(&path), File::open(&path)) else {
                continue; // compacted away since the listing
            };
            let rows = ParquetRecordBatchReaderBuilder::try_new(f)?
                .metadata()
                .file_metadata()
                .num_rows();
            size.files += 1;
            size.bytes += meta.len();
            size.rows += u64::try_from(rows).unwrap_or(0);
        }
        if size.files > 0 {
            out.push(size);
        }
    }
    out.sort_by_key(|s| s.day);
    Ok(out)
}

/// The `date=` day of a partition directory's name.
pub(crate) fn day_of(dir: &Path) -> Option<chrono::NaiveDate> {
    dir.file_name()
        .and_then(|s| s.to_str())
        .and_then(|n| n.strip_prefix("date="))
        .and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
}

/// Whether `dir` holds a Parquet file.
pub(crate) fn has_parquet(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|entries| {
        entries
            .filter_map(|e| e.ok())
            .any(|e| e.path().extension().is_some_and(|x| x == "parquet"))
    })
}

/// When the Parquet files of `dir` were last written; `None` without one.
/// Their names say it ([`written_at`]), since a backup that is put back gives
/// every file a new date. The date is for a file with any other name.
pub(crate) fn last_written(dir: &Path) -> Option<std::time::SystemTime> {
    let named = |e: &fs::DirEntry| written_at(e.file_name().to_str()?).map(Into::into);
    fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == "parquet"))
        .filter_map(|e| named(&e).or_else(|| e.metadata().ok()?.modified().ok()))
        .max()
}

/// The UTC days of `project` from `from` to `to` (both included) that have
/// a rollup but not their events on disk, oldest first (#489): they went to
/// the cold tier (D-031), also when a few came since, or past the retention
/// (D-015). Rollups are written only from events, so a day without either
/// never had any. Only directories are listed; no file is opened.
pub fn days_without_events(
    root: &Path,
    project: &str,
    from: chrono::NaiveDate,
    to: chrono::NaiveDate,
) -> Result<Vec<chrono::NaiveDate>> {
    let pdir = project_dir(root, project)?;
    let mut out = Vec::new();
    for dir in listed(&crate::rollup::rollups_dir(root, project)?)? {
        let Some(day) = day_of(&dir) else {
            continue;
        };
        if day < from || day > to || !has_parquet(&dir) {
            continue;
        }
        if cold_marker(root, project, day).is_file()
            || !has_parquet(&pdir.join(format!("date={}", day.format("%Y-%m-%d"))))
        {
            out.push(day);
        }
    }
    out.sort_unstable();
    Ok(out)
}

/// The first UTC day `project` has events of, on this disk or on S3 only;
/// none when nothing is stored. Only directories are listed.
pub fn first_day(root: &Path, project: &str) -> Result<Option<chrono::NaiveDate>> {
    let events = listed(&project_dir(root, project)?)?;
    let tables = listed(&crate::rollup::rollups_dir(root, project)?)?;
    let days = events.iter().chain(&tables);
    Ok(days.filter_map(|dir| day_of(dir)).min())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A day is listed, then read. Its directory can go in between.
    #[test]
    fn a_directory_that_is_gone_holds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            listed(&dir.path().join("date=2026-01-02"))
                .unwrap()
                .is_empty()
        );
        std::fs::write(dir.path().join("file"), "").unwrap();
        assert_eq!(listed(dir.path()).unwrap().len(), 1);
        assert!(listed(&dir.path().join("file")).is_err(), "another error");
    }

    #[test]
    fn a_segment_says_when_it_was_written() {
        let before = chrono::Utc::now().timestamp_millis();
        let name = format!("{}.parquet", uuid::Uuid::now_v7());
        let at = written_at(&name).unwrap().timestamp_millis();
        assert!((before..=chrono::Utc::now().timestamp_millis()).contains(&at));
        for other in [
            "a.parquet",
            "0191f0c0-0000-4000-8000-000000000001.parquet",
            "0191f0c0-0000-7000-8000-000000000001",
        ] {
            assert_eq!(written_at(other), None, "{other}");
        }
    }

    /// The events of a day on S3 are not here, whatever came since: it is
    /// not counted from those few.
    #[test]
    fn a_day_on_s3_is_without_its_events_also_when_some_came_since() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let day = |d| chrono::NaiveDate::from_ymd_opt(2026, 1, d).unwrap();
        let file = |at: PathBuf| {
            fs::create_dir_all(at.parent().unwrap()).unwrap();
            fs::write(at, "").unwrap();
        };
        for d in [1, 2, 3] {
            let date = format!("date={}/x.parquet", day(d));
            file(crate::rollup::rollups_dir(root, "p").unwrap().join(&date));
            if d > 1 {
                file(project_dir(root, "p").unwrap().join(&date));
            }
        }
        file(cold_marker(root, "p", day(2)));
        let without = days_without_events(root, "p", day(1), day(3)).unwrap();
        assert_eq!(without, [day(1), day(2)]);
        assert_eq!(first_day(root, "p").unwrap(), Some(day(1)));
        assert_eq!(first_day(root, "nothing").unwrap(), None);
    }
}
