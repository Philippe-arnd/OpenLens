//! Rollups of closed days (#322): a few small Parquet files per project and
//! UTC day, written once the day is closed. The query crate computes them;
//! this module owns where they live and how people are erased from them.
//!
//! Layout: `rollups/v<ROLLUP_VERSION>/project=<p>/date=<YYYY-MM-DD>/`
//! holding one file per table of [`tables`] (`person_q.parquet`…). Rollups outlive the
//! events (D-026), so a day past retention can never be rolled up again:
//! change the schema by adding nullable columns only, and a new version
//! must convert the old tree, never drop it.
//!
//! Erasing someone removes them from every rollup: a day whose events are
//! still stored is rolled up again without them, and an older day loses
//! that person's rows in every per-person table ([`PERSON_TABLES`]); the
//! other tables keep only counts, with no one in them.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use arrow::array::{Array, BooleanArray, RecordBatch, StringArray};
use arrow::datatypes::{DataType, Field, Schema, SchemaRef, TimeUnit};
use chrono::{DateTime, NaiveDate, Utc};
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;

use crate::{Result, project_dir, sync_dir, valid_project, write_parquet_as};

/// The rollup tree's version (see the module docs before changing it).
pub const ROLLUP_VERSION: u32 = 1;

/// Width of a rollup bucket. Every real time zone offset is a multiple of
/// 15 minutes, so a reader in any zone can rebuild its local days exactly.
pub const BUCKET_MINUTES: i64 = 15;

/// A day is closed one full day after it ends (UTC), so late retries of
/// the SDKs land before it is rolled up.
pub const GRACE_DAYS: i64 = 1;

/// Changes each time stored events are erased, so a rollup computed
/// before an erasure is not written after it.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// The current erasure generation (see [`write`]).
pub fn generation() -> u64 {
    GENERATION.load(Ordering::SeqCst)
}

pub(crate) fn bump() {
    GENERATION.fetch_add(1, Ordering::SeqCst);
}

fn ts() -> DataType {
    DataType::Timestamp(TimeUnit::Microsecond, Some("UTC".into()))
}

/// `person_q`: one row per person, 15-minute bucket, environment, release
/// and role, with that person's events and errors in it and the first and
/// last event time.
pub fn person_schema() -> SchemaRef {
    Arc::new(Schema::new(vec![
        Field::new("bucket", ts(), true),
        Field::new("person", DataType::Utf8, true),
        Field::new("environment", DataType::Utf8, true),
        Field::new("release", DataType::Utf8, true),
        Field::new("role", DataType::Utf8, true),
        Field::new("events", DataType::Int64, true),
        Field::new("errors", DataType::Int64, true),
        Field::new("first_ts", ts(), true),
        Field::new("last_ts", ts(), true),
    ]))
}

/// `metric_q`: events per 15-minute bucket, environment, release, role,
/// event name and feature, with the number of distinct people.
pub fn metric_schema() -> SchemaRef {
    Arc::new(Schema::new(vec![
        Field::new("bucket", ts(), true),
        Field::new("environment", DataType::Utf8, true),
        Field::new("release", DataType::Utf8, true),
        Field::new("role", DataType::Utf8, true),
        Field::new("event", DataType::Utf8, true),
        Field::new("feature", DataType::Utf8, true),
        Field::new("events", DataType::Int64, true),
        Field::new("persons", DataType::Int64, true),
    ]))
}

/// `person_day` (#451, D-038): one row per person, environment, release,
/// role and feature of the UTC day (the day is the `date=` directory),
/// so active people per feature, role, week or month add up across days.
/// The role is the one the event carried (the map applies to it on
/// reading, as for the other tables); the feature is resolved with the
/// feature map in force when the day was rolled up, whose version is
/// `map_version` (null without a map). `events`, `errors` and `successes`
/// (task events: the map's success events, or any event with a feature
/// when it declares none) add up over any rows; `sessions` counts the
/// sessions with an event in the row, so it adds up across days for the
/// same dimensions, not across features. `interactions` counts the events
/// done on purpose (the board's bounce rule), and `first_interaction_ts`
/// and `last_interaction_ts` bound them, null when the row has none: the
/// churn line's activity (#937, D-148). They came after the table: a file
/// rolled before has none of them, which reads as null, and a reader
/// tells such a day by a null `interactions`.
pub fn person_day_schema() -> SchemaRef {
    Arc::new(Schema::new(vec![
        Field::new("person", DataType::Utf8, true),
        Field::new("environment", DataType::Utf8, true),
        Field::new("release", DataType::Utf8, true),
        Field::new("role", DataType::Utf8, true),
        Field::new("feature", DataType::Utf8, true),
        Field::new("events", DataType::Int64, true),
        Field::new("sessions", DataType::Int64, true),
        Field::new("errors", DataType::Int64, true),
        Field::new("successes", DataType::Int64, true),
        Field::new("first_ts", ts(), true),
        Field::new("last_ts", ts(), true),
        Field::new("map_version", DataType::Int64, true),
        Field::new("interactions", DataType::Int64, true),
        Field::new("first_interaction_ts", ts(), true),
        Field::new("last_interaction_ts", ts(), true),
    ]))
}

/// The tables that gained columns after days were rolled up, with the
/// last column each gained (#937, D-148): a day whose file lacks it is
/// rolled up again, as if the table were missing, while it still has its
/// events.
const WIDENED: [(&str, &str); 1] = [("person_day", "last_interaction_ts")];

/// Whether the file of table `name` in the day directory `dir` was
/// written before the table gained columns ([`WIDENED`]). A file that
/// cannot be read counts as such, so it is rolled up again.
fn narrow(dir: &Path, name: &str) -> bool {
    let Some((_, column)) = WIDENED.iter().find(|(n, _)| *n == name) else {
        return false;
    };
    let Ok(file) = fs::File::open(dir.join(format!("{name}.parquet"))) else {
        return true;
    };
    match ParquetRecordBatchReaderBuilder::try_new(file) {
        Ok(b) => b.schema().field_with_name(column).is_err(),
        Err(_) => true,
    }
}

/// `session_day` (#493, D-041): one row per session, person, environment,
/// release and role of the UTC day (one row per session in practice).
/// A session crossing midnight has rows on both days, and a reader
/// re-assembles it by `session_id`: `min(first_ts)`, `max(last_ts)` and
/// the sums of `interactions` (events done on purpose, the board's bounce
/// rule), `errors` (`$error` events) and `tasks` (as in `person_day`). The
/// person is the merged one and the role the raw one, as in `person_day`;
/// `map_version` is the version of the feature map that decided the tasks.
pub fn session_day_schema() -> SchemaRef {
    Arc::new(Schema::new(vec![
        Field::new("session_id", DataType::Utf8, true),
        Field::new("person", DataType::Utf8, true),
        Field::new("environment", DataType::Utf8, true),
        Field::new("release", DataType::Utf8, true),
        Field::new("role", DataType::Utf8, true),
        Field::new("first_ts", ts(), true),
        Field::new("last_ts", ts(), true),
        Field::new("interactions", DataType::Int64, true),
        Field::new("errors", DataType::Int64, true),
        Field::new("tasks", DataType::Int64, true),
        Field::new("map_version", DataType::Int64, true),
    ]))
}

/// `session_feature_day` (#483, D-054): one row per session, person,
/// environment, release, role and feature of the UTC day, for the
/// relations between features. The feature is resolved as in `person_day`
/// (the map in force when the day was rolled up, `map_version`); events
/// without a feature or without a session have no row. A session crossing
/// midnight has rows on both days, re-assembled by `session_id` and
/// `feature` with `min(first_ts)`, `max(last_ts)` and the sums of
/// `events` and `successes` (task events as in `person_day`, counted for
/// the feature they resolve to).
pub fn session_feature_day_schema() -> SchemaRef {
    Arc::new(Schema::new(vec![
        Field::new("session_id", DataType::Utf8, true),
        Field::new("person", DataType::Utf8, true),
        Field::new("environment", DataType::Utf8, true),
        Field::new("release", DataType::Utf8, true),
        Field::new("role", DataType::Utf8, true),
        Field::new("feature", DataType::Utf8, true),
        Field::new("first_ts", ts(), true),
        Field::new("last_ts", ts(), true),
        Field::new("events", DataType::Int64, true),
        Field::new("successes", DataType::Int64, true),
        Field::new("map_version", DataType::Int64, true),
    ]))
}

/// `success_day` (#452, D-062): one row per person, environment,
/// release, role and success event of the UTC day, for the success events
/// the feature map declares (the map in force when the day was rolled up,
/// `map_version`): how many there were (`events`) and the first one
/// (`first_ts`). Every day also has one row with nothing but its
/// `map_version`, so a day rolled without any success event is still
/// known to be rolled; readers never count it (it has no environment).
pub fn success_day_schema() -> SchemaRef {
    Arc::new(Schema::new(vec![
        Field::new("person", DataType::Utf8, true),
        Field::new("environment", DataType::Utf8, true),
        Field::new("release", DataType::Utf8, true),
        Field::new("role", DataType::Utf8, true),
        Field::new("event", DataType::Utf8, true),
        Field::new("events", DataType::Int64, true),
        Field::new("first_ts", ts(), true),
        Field::new("map_version", DataType::Int64, true),
    ]))
}

/// The dimensions every page rollup is split by.
fn page_dims() -> Vec<Field> {
    vec![
        Field::new("path", DataType::Utf8, true),
        Field::new("environment", DataType::Utf8, true),
        Field::new("release", DataType::Utf8, true),
        Field::new("role", DataType::Utf8, true),
    ]
}

fn with_dims(rest: Vec<Field>) -> SchemaRef {
    let mut f = page_dims();
    f.extend(rest);
    Arc::new(Schema::new(f))
}

/// `click_q` (#324): clicks per page and click-map cell (50 columns of 2 %
/// of the viewport, 20-pixel rows), with rage clicks and the viewport
/// widths to average.
pub fn click_schema() -> SchemaRef {
    with_dims(vec![
        Field::new("cx", DataType::Int64, true),
        Field::new("cy", DataType::Int64, true),
        Field::new("clicks", DataType::Int64, true),
        Field::new("rages", DataType::Int64, true),
        Field::new("vw_sum", DataType::Float64, true),
        Field::new("vw_n", DataType::Int64, true),
    ])
}

/// `label_q` (#324): the most clicked labels of each page (at most
/// [`TOP_LABELS`] rows per page and day), the hotspots of the pages view.
pub fn label_schema() -> SchemaRef {
    with_dims(vec![
        Field::new("label", DataType::Utf8, true),
        Field::new("clicks", DataType::Int64, true),
        Field::new("rages", DataType::Int64, true),
    ])
}

/// `scroll_q` (#324): sessions per page by deepest scroll, in 10 % steps
/// (`depth` 0 to 10), which add up exactly across days.
pub fn scroll_schema() -> SchemaRef {
    with_dims(vec![
        Field::new("depth", DataType::Int64, true),
        Field::new("sessions", DataType::Int64, true),
    ])
}

/// Labels kept per page and day in `label_q`.
pub const TOP_LABELS: usize = 20;

/// The tables with a row per person: erasing someone removes their rows
/// from them (D-026).
pub const PERSON_TABLES: [&str; 5] = [
    "person_q",
    "person_day",
    "session_day",
    "session_feature_day",
    "success_day",
];

/// The rollup tables: name and schema.
pub fn tables() -> [(&'static str, SchemaRef); 9] {
    [
        ("person_q", person_schema()),
        ("person_day", person_day_schema()),
        ("session_day", session_day_schema()),
        ("session_feature_day", session_feature_day_schema()),
        ("success_day", success_day_schema()),
        ("metric_q", metric_schema()),
        ("click_q", click_schema()),
        ("label_q", label_schema()),
        ("scroll_q", scroll_schema()),
    ]
}

/// Every rollup table, empty (a day with nothing to roll up, and tests).
pub fn empty() -> Vec<(&'static str, RecordBatch)> {
    tables()
        .into_iter()
        .map(|(n, s)| (n, RecordBatch::new_empty(s)))
        .collect()
}

fn tree(root: &Path) -> PathBuf {
    root.join("rollups").join(format!("v{ROLLUP_VERSION}"))
}

/// Directory of a project's rollups (partitioned by `date=`).
pub fn rollups_dir(root: &Path, project: &str) -> Result<PathBuf> {
    if !valid_project(project) {
        return Err(crate::StorageError::InvalidProject);
    }
    Ok(tree(root).join(format!("project={project}")))
}

fn day_dir(root: &Path, project: &str, day: NaiveDate) -> Result<PathBuf> {
    Ok(rollups_dir(root, project)?.join(format!("date={}", day.format("%Y-%m-%d"))))
}

/// Whether `day` has every rollup table.
pub fn has(root: &Path, project: &str, day: NaiveDate) -> Result<bool> {
    let dir = day_dir(root, project, day)?;
    Ok(tables()
        .iter()
        .all(|(name, _)| dir.join(format!("{name}.parquet")).is_file()))
}

/// The tables `day` lacks, in [`tables`] order: all of them for a day
/// never rolled up, only the newer ones for a day rolled up by an older
/// release (#451), so the pass computes just those. A table rolled up
/// before it gained columns ([`WIDENED`]) is lacking too (D-148).
pub fn lacking(root: &Path, project: &str, day: NaiveDate) -> Vec<&'static str> {
    let dir = day_dir(root, project, day).ok();
    tables()
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| {
            dir.as_ref()
                .is_none_or(|d| !d.join(format!("{name}.parquet")).is_file() || narrow(d, name))
        })
        .collect()
}

/// The schema of the rollup table `name`.
fn schema_of(name: &str) -> Option<SchemaRef> {
    tables()
        .into_iter()
        .find(|(n, _)| *n == name)
        .map(|(_, s)| s)
}

/// The last closed UTC day at `now` (D-025): rollups exist only up to it.
pub fn last_closed(now: DateTime<Utc>) -> NaiveDate {
    now.date_naive() - chrono::Duration::days(GRACE_DAYS + 1)
}

/// Closed days that still have their events and lack a rollup table
/// (never rolled up, or rolled up before a table was added or gained
/// columns), oldest first.
pub fn missing(root: &Path, project: &str, now: DateTime<Utc>) -> Result<Vec<NaiveDate>> {
    let pdir = project_dir(root, project)?;
    if !pdir.is_dir() {
        return Ok(Vec::new());
    }
    let last_closed = last_closed(now);
    let mut days = Vec::new();
    for entry in fs::read_dir(&pdir)? {
        let path = entry?.path();
        let Some(day) = path
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(|n| n.strip_prefix("date="))
            .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
        else {
            continue;
        };
        if path.is_dir() && day <= last_closed && !lacking(root, project, day).is_empty() {
            days.push(day);
        }
    }
    days.sort();
    Ok(days)
}

/// Write one day's rollup tables, unless events were erased since
/// `generation` was read (the caller computed the batches before that,
/// and the day will be rolled up again on the next pass). Each table is
/// replaced atomically. Returns whether the files were written. The caller
/// holds the maintenance lock.
pub fn write(
    root: &Path,
    project: &str,
    day: NaiveDate,
    generation: u64,
    batches: &[(&str, RecordBatch)],
) -> Result<bool> {
    if generation != self::generation() {
        return Ok(false);
    }
    let dir = day_dir(root, project, day)?;
    for (name, batch) in batches {
        write_parquet_as(&dir, name, batch)?;
    }
    Ok(true)
}

/// Left in a closed day's directory by an import into that day (D-272): its
/// tables, if any, were computed without the events imported.
const OUTDATED: &str = ".outdated";

/// The tables that a day's events no longer give once their click details
/// are trimmed ([`crate::CLICK_DETAIL_DAYS`]).
const CLICK_TABLES: [&str; 2] = ["click_q", "label_q"];

/// Say that events were imported into `day`, so that [`refresh`] has its
/// tables computed again. Call it once the events are in the day's files.
/// Does nothing for a day that is not closed, which has no table yet, nor
/// for one past retention, whose tables stay as they are.
pub fn outdated(root: &Path, project: &str, day: NaiveDate, now: DateTime<Utc>) -> Result<()> {
    if day > last_closed(now) || day < first_kept(now) {
        return Ok(());
    }
    let dir = day_dir(root, project, day)?;
    fs::create_dir_all(&dir)?;
    fs::write(dir.join(OUTDATED), "")?;
    sync_dir(&dir)
}

/// The first UTC day whose events are kept at `now`.
fn first_kept(now: DateTime<Utc>) -> NaiveDate {
    (now - chrono::Duration::days(crate::EVENT_RETENTION_DAYS)).date_naive()
}

/// Delete the tables of the days [`outdated`] marked: the next pass computes
/// them again from the events. A table that the events can no longer give is
/// kept as it is: every table of a day past retention, or of one whose
/// events are in the cold tier, and [`CLICK_TABLES`] once the clicks are
/// trimmed. Returns the days changed. The caller holds the maintenance lock.
pub fn refresh(root: &Path, project: &str, now: DateTime<Utc>) -> Result<Vec<NaiveDate>> {
    let dir = rollups_dir(root, project)?;
    let mut changed = Vec::new();
    if !dir.is_dir() {
        return Ok(changed);
    }
    let untrimmed = (now - chrono::Duration::days(crate::CLICK_DETAIL_DAYS)).date_naive();
    let cold = root.join("cold").join(format!("project={project}"));
    for entry in fs::read_dir(&dir)? {
        let path = entry?.path();
        let mark = path.join(OUTDATED);
        if !mark.is_file() {
            continue;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let day = name
            .strip_prefix("date=")
            .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
        if let Some(day) = day
            && day >= first_kept(now)
            && !cold.join(name).exists()
        {
            // A table being computed now was computed without them too.
            bump();
            for (table, _) in tables() {
                let file = path.join(format!("{table}.parquet"));
                if file.is_file() && (day >= untrimmed || !CLICK_TABLES.contains(&table)) {
                    fs::remove_file(file)?;
                }
            }
            sync_dir(&path)?;
            changed.push(day);
        }
        // Last: a crash before this does the day once more.
        fs::remove_file(&mark)?;
    }
    Ok(changed)
}

/// Delete all of a project's rollups (they are rebuilt from the events).
pub fn drop_project(root: &Path, project: &str) -> Result<()> {
    let dir = rollups_dir(root, project)?;
    if dir.is_dir() {
        fs::remove_dir_all(&dir)?;
        if let Some(parent) = dir.parent() {
            sync_dir(parent)?;
        }
    }
    Ok(())
}

/// Delete one day's rollup, because its events were rewritten (#484):
/// the next pass computes it again from them. The caller holds the
/// maintenance lock.
pub(crate) fn forget_day(root: &Path, project: &str, day: NaiveDate) -> Result<()> {
    let dir = day_dir(root, project, day)?;
    if dir.is_dir() {
        fs::remove_dir_all(&dir)?;
        if let Some(parent) = dir.parent() {
            sync_dir(parent)?;
        }
    }
    Ok(())
}

/// Remove `ids` from the project's rollups. A day that still has its
/// events is deleted, to be rolled up again from them; an older day keeps
/// its rollup without those people's rows in [`PERSON_TABLES`]. Returns
/// the days changed. The caller holds the maintenance lock.
pub(crate) fn erase(root: &Path, project: &str, ids: &HashSet<String>) -> Result<usize> {
    let dir = rollups_dir(root, project)?;
    if ids.is_empty() || !dir.is_dir() {
        return Ok(0);
    }
    let events = project_dir(root, project)?;
    let mut changed = 0;
    for entry in fs::read_dir(&dir)? {
        let day = entry?.path();
        let mut trimmed = Vec::new();
        for name in PERSON_TABLES {
            if let Some(t) = without(&day, name, ids)? {
                trimmed.push(t);
            }
        }
        if trimmed.is_empty() {
            continue;
        }
        changed += 1;
        let name = day.file_name().unwrap_or_default();
        if events.join(name).is_dir() {
            fs::remove_dir_all(&day)?;
            sync_dir(&dir)?;
        } else {
            for (name, batch) in trimmed {
                write_parquet_as(&day, name, &batch)?;
            }
        }
    }
    Ok(changed)
}

/// The table `name` of a day's directory without the rows of `ids`, or
/// `None` when it holds none of them (or does not exist).
fn without(
    day: &Path,
    name: &'static str,
    ids: &HashSet<String>,
) -> Result<Option<(&'static str, RecordBatch)>> {
    let file = day.join(format!("{name}.parquet"));
    if schema_of(name).is_none() || !file.is_file() {
        return Ok(None);
    }
    let reader = ParquetRecordBatchReaderBuilder::try_new(fs::File::open(&file)?)?;
    // The file's own columns: one written before its table gained
    // columns (D-148) keeps the ones it has.
    let schema = reader.schema().clone();
    let mut kept = Vec::new();
    let mut gone = 0;
    for b in reader.build()? {
        let b = b?;
        let Some(col) = b
            .column_by_name("person")
            .and_then(|c| c.as_any().downcast_ref::<StringArray>())
        else {
            kept.push(b);
            continue;
        };
        let keep: BooleanArray = (0..col.len())
            .map(|i| Some(col.is_null(i) || !ids.contains(col.value(i))))
            .collect();
        gone += b.num_rows() - keep.true_count();
        kept.push(arrow::compute::filter_record_batch(&b, &keep)?);
    }
    if gone == 0 {
        return Ok(None);
    }
    let merged = arrow::compute::concat_batches(&schema, &kept)?;
    Ok(Some((name, merged)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every rollup table, empty, with `person_q` replaced when given.
    fn all(person: Option<RecordBatch>) -> Vec<(&'static str, RecordBatch)> {
        tables()
            .into_iter()
            .map(|(n, schema)| match (&person, n) {
                (Some(b), "person_q") => (n, b.clone()),
                _ => (n, RecordBatch::new_empty(schema)),
            })
            .collect()
    }

    fn day(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    /// An import into a closed day has its tables made again, but never the
    /// ones that the events left cannot give.
    #[test]
    fn a_day_that_got_imported_events_is_rolled_up_again() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let now = "2026-03-10T12:00:00Z".parse().unwrap();
        let (near, far, cold) = (day("2026-03-01"), day("2026-01-01"), day("2025-10-01"));
        for d in [near, far, cold] {
            fs::create_dir_all(root.join(format!("events/project=p/date={d}"))).unwrap();
            // Another test may erase in between: the write is refused then.
            while !write(root, "p", d, generation(), &all(None)).unwrap() {}
        }
        fs::create_dir_all(root.join("cold/project=p")).unwrap();
        fs::write(root.join("cold/project=p/date=2025-10-01"), "").unwrap();
        assert!(refresh(root, "p", now).unwrap().is_empty(), "nothing new");
        for d in [near, far, cold, day("2026-03-10")] {
            outdated(root, "p", d, now).unwrap();
        }
        let mut changed = refresh(root, "p", now).unwrap();
        changed.sort();
        assert_eq!(changed, [far, near]);
        assert_eq!(lacking(root, "p", near).len(), tables().len());
        let left = lacking(root, "p", far);
        assert!(left.contains(&"person_day") && !left.contains(&"click_q"));
        assert!(has(root, "p", cold).unwrap(), "its events are on S3");
        assert!(refresh(root, "p", now).unwrap().is_empty(), "done once");
    }

    #[test]
    fn only_closed_days_without_a_rollup_are_missing() {
        let dir = tempfile::tempdir().unwrap();
        for d in ["2026-03-01", "2026-03-08", "2026-03-09", "2026-03-10"] {
            fs::create_dir_all(dir.path().join(format!("events/project=p/date={d}"))).unwrap();
        }
        let now = "2026-03-10T12:00:00Z".parse().unwrap();
        // The 9th ended at midnight but its grace day is not over yet.
        assert_eq!(
            missing(dir.path(), "p", now).unwrap(),
            [day("2026-03-01"), day("2026-03-08")]
        );
        let g = generation();
        assert!(write(dir.path(), "p", day("2026-03-01"), g, &all(None)).unwrap());
        assert_eq!(missing(dir.path(), "p", now).unwrap(), [day("2026-03-08")]);
        // An erasure in between: the stale rollup is not written.
        bump();
        assert!(!write(dir.path(), "p", day("2026-03-08"), g, &all(None)).unwrap());
        assert!(!has(dir.path(), "p", day("2026-03-08")).unwrap());
    }

    #[test]
    fn erasing_rebuilds_stored_days_and_trims_older_ones() {
        use arrow::array::{Int64Array, TimestampMicrosecondArray};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let batch = |people: &[&str]| {
            let n = people.len();
            let ts = || Arc::new(TimestampMicrosecondArray::from(vec![0; n]).with_timezone("UTC"));
            let txt = |v: Option<&str>| Arc::new(StringArray::from(vec![v; n]));
            RecordBatch::try_new(
                person_schema(),
                vec![
                    ts(),
                    Arc::new(StringArray::from(people.to_vec())),
                    txt(Some("production")),
                    txt(None),
                    txt(None),
                    Arc::new(Int64Array::from(vec![1; n])),
                    Arc::new(Int64Array::from(vec![0; n])),
                    ts(),
                    ts(),
                ],
            )
            .unwrap()
        };
        // The 1st is past retention (no events left), the 2nd still stored.
        fs::create_dir_all(root.join("events/project=p/date=2026-01-02")).unwrap();
        for d in ["2026-01-01", "2026-01-02"] {
            let tables = all(Some(batch(&["bob", "ann"])));
            assert!(write(root, "p", day(d), generation(), &tables).unwrap());
        }
        let ids: HashSet<String> = ["bob".to_owned()].into();
        assert_eq!(erase(root, "p", &ids).unwrap(), 2);
        assert!(!has(root, "p", day("2026-01-02")).unwrap());
        let old = rollups_dir(root, "p")
            .unwrap()
            .join("date=2026-01-01/person_q.parquet");
        let people: Vec<String> =
            ParquetRecordBatchReaderBuilder::try_new(fs::File::open(old).unwrap())
                .unwrap()
                .build()
                .unwrap()
                .flat_map(|b| {
                    let b = b.unwrap();
                    let c = b
                        .column(1)
                        .as_any()
                        .downcast_ref::<StringArray>()
                        .unwrap()
                        .clone();
                    (0..c.len())
                        .map(|i| c.value(i).to_owned())
                        .collect::<Vec<_>>()
                })
                .collect();
        assert_eq!(people, ["ann"]);
        // Done once: a second pass changes nothing.
        assert_eq!(erase(root, "p", &ids).unwrap(), 0);
        drop_project(root, "p").unwrap();
        assert!(!rollups_dir(root, "p").unwrap().exists());
    }

    /// A `person_day` written before its interaction columns (D-148): the
    /// day is rolled up again while it has its events, and erasing someone
    /// from it once they are gone keeps the columns it has.
    #[test]
    fn a_person_day_without_its_new_columns_is_rolled_again_and_still_erased() {
        use arrow::array::{Int64Array, TimestampMicrosecondArray};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let full = person_day_schema();
        let old: Vec<Field> = full
            .fields()
            .iter()
            .take_while(|f| f.name() != "interactions")
            .map(|f| f.as_ref().clone())
            .collect();
        let old = Arc::new(Schema::new(old));
        let cols: Vec<arrow::array::ArrayRef> = old
            .fields()
            .iter()
            .map(|f| -> arrow::array::ArrayRef {
                match (f.name().as_str(), f.data_type()) {
                    ("person", _) => Arc::new(StringArray::from(vec!["bob", "ann"])),
                    (_, DataType::Utf8) => Arc::new(StringArray::from(vec![Some("production"); 2])),
                    (_, DataType::Int64) => Arc::new(Int64Array::from(vec![1; 2])),
                    _ => Arc::new(TimestampMicrosecondArray::from(vec![0; 2]).with_timezone("UTC")),
                }
            })
            .collect();
        let narrow_day = RecordBatch::try_new(old, cols).unwrap();
        fs::create_dir_all(root.join("events/project=p/date=2026-01-02")).unwrap();
        for d in ["2026-01-01", "2026-01-02"] {
            let mut tables = all(None);
            for t in &mut tables {
                if t.0 == "person_day" {
                    t.1 = narrow_day.clone();
                }
            }
            assert!(write(root, "p", day(d), generation(), &tables).unwrap());
        }
        // Every table is there, but the stored day lacks the new columns.
        assert!(has(root, "p", day("2026-01-02")).unwrap());
        assert_eq!(lacking(root, "p", day("2026-01-02")), ["person_day"]);
        let now = "2026-01-10T12:00:00Z".parse().unwrap();
        assert_eq!(missing(root, "p", now).unwrap(), [day("2026-01-02")]);
        // The 1st is past retention: erasing bob trims its old file.
        let ids: HashSet<String> = ["bob".to_owned()].into();
        assert_eq!(erase(root, "p", &ids).unwrap(), 2);
        let file = rollups_dir(root, "p")
            .unwrap()
            .join("date=2026-01-01/person_day.parquet");
        let rows: usize = ParquetRecordBatchReaderBuilder::try_new(fs::File::open(file).unwrap())
            .unwrap()
            .build()
            .unwrap()
            .map(|b| b.unwrap().num_rows())
            .sum();
        assert_eq!(rows, 1);
        // Rolled with the new columns, the day lacks nothing.
        let tables = all(None);
        assert!(write(root, "p", day("2026-01-02"), generation(), &tables).unwrap());
        assert!(lacking(root, "p", day("2026-01-02")).is_empty());
        assert!(missing(root, "p", now).unwrap().is_empty());
    }
}
