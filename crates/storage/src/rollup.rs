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

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use arrow::array::{Array, BooleanArray, RecordBatch, StringArray};
use arrow::datatypes::{DataType, Field, Schema, SchemaRef, TimeUnit};
use chrono::{DateTime, NaiveDate, Utc};
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;

use crate::{
    EVENT_RETENTION_DAYS, People, Result, project_dir, sync_dir, valid_project, write_parquet_as,
};

mod erasures;
mod late;
mod made_with;
mod paths;
mod turns;
pub(crate) use erasures::made_again;
pub use erasures::{Erasures, erased, erasures};
pub use late::{forget_for_import, mark_start};
pub use made_with::{mark, outdated};
pub(crate) use paths::clean_paths;
pub(crate) use turns::changing;
pub use turns::{changes, replacing, unchanged};

/// The rollup tree's version (see the module docs before changing it).
pub const ROLLUP_VERSION: u32 = 1;

/// Width of a rollup bucket. Every real time zone offset is a multiple of
/// 15 minutes, so a reader in any zone can rebuild its local days exactly.
pub const BUCKET_MINUTES: i64 = 15;

/// A day is closed one full day after it ends (UTC), so late retries of
/// the SDKs land before it is rolled up.
pub const GRACE_DAYS: i64 = 1;

/// Changes each time stored events are erased, in any project, and each time
/// a table is replaced without someone's rows ([`replace`]).
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Whether anything was erased since: it is another number then. What keeps
/// a table computed before an erasure out is [`Erasures`].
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
/// last column each gained, each time (#937, D-148): a day whose file lacks
/// one is rolled up again, as if the table were missing, while it still has
/// its events.
const WIDENED: [(&str, &str); 3] = [
    ("person_day", "last_interaction_ts"),
    ("session_day", "landing_channel"),
    ("session_day", "vitals"),
];

/// Whether the file of table `name` in the day directory `dir` was
/// written before the table gained columns ([`WIDENED`]). A file that
/// cannot be read counts as such, so it is rolled up again.
fn narrow(dir: &Path, name: &str) -> bool {
    let mut columns = WIDENED.iter().filter(|(n, _)| *n == name).peekable();
    if columns.peek().is_none() {
        return false;
    }
    let Ok(file) = fs::File::open(dir.join(format!("{name}.parquet"))) else {
        return true;
    };
    match ParquetRecordBatchReaderBuilder::try_new(file) {
        Ok(b) => columns.any(|(_, c)| b.schema().field_with_name(c).is_err()),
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
///
/// How the session started that day came after the table (#1207, D-268):
/// `first_id` is the id its first event was *stored* with, which says
/// whether it started logged out, and `landing_ts`, `landing_path` and
/// `landing_channel` are its first page view (null without one). A reader
/// tells a day rolled up before them by a null `first_id`. They leave with
/// the day's events ([`forget_starts`]).
///
/// So did the worst `lcp`, `inp` and `cls` the session sent that day (D-374),
/// null when it sent none, and `vitals`, how many of these measures it sent:
/// 0 without one, null on a day rolled up before them. They are numbers
/// alone, without the page they were measured on, so they stay with the
/// counts.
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
        Field::new("first_id", DataType::Utf8, true),
        Field::new("landing_ts", ts(), true),
        Field::new("landing_path", DataType::Utf8, true),
        Field::new("landing_channel", DataType::Utf8, true),
        Field::new("lcp", DataType::Float64, true),
        Field::new("inp", DataType::Float64, true),
        Field::new("cls", DataType::Float64, true),
        Field::new("vitals", DataType::Int64, true),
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

pub(crate) fn tree(root: &Path) -> PathBuf {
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

/// The closed days of `project` with an events directory, oldest first.
fn closed_days(root: &Path, project: &str, now: DateTime<Utc>) -> Result<Vec<NaiveDate>> {
    let pdir = project_dir(root, project)?;
    if !pdir.is_dir() {
        return Ok(Vec::new());
    }
    let last_closed = last_closed(now);
    let mut days = Vec::new();
    for entry in fs::read_dir(&pdir)? {
        let path = entry?.path();
        if let Some(day) = crate::segments::day_of(&path)
            && day <= last_closed
            && path.is_dir()
        {
            days.push(day);
        }
    }
    days.sort_unstable();
    Ok(days)
}

/// How many days before its events are deleted a day that lacks a table
/// goes before all the others ([`missing`], D-271). A protection: one pass
/// at most is spent on them before the days that the board shows.
const LAST_CALL_DAYS: i64 = 7;

/// Whether the events of `day` are about to be deleted ([`LAST_CALL_DAYS`]).
pub fn last_call(day: NaiveDate, now: DateTime<Utc>) -> bool {
    day < (now - chrono::Duration::days(EVENT_RETENTION_DAYS - LAST_CALL_DAYS)).date_naive()
}

/// Closed days that still have their events and lack a rollup table
/// (never rolled up, or rolled up before a table was added or gained
/// columns), in the order to do them: the newest first, since the board
/// shows those (D-271). The days about to lose their events go before them,
/// oldest first: after that, nothing can roll them up any more (D-026).
///
/// A day past the retention keeps the tables it has, as in [`outdated`]. Its
/// `session_day` lacks columns ([`forget_starts`]), and an event that comes
/// that late brings its directory back: made again, the table would count
/// that event alone.
pub fn missing(root: &Path, project: &str, now: DateTime<Utc>) -> Result<Vec<NaiveDate>> {
    let oldest = (now - chrono::Duration::days(EVENT_RETENTION_DAYS)).date_naive();
    let mut days = closed_days(root, project, now)?;
    days.retain(|day| *day >= oldest && !lacking(root, project, *day).is_empty());
    let about_to_go = days.partition_point(|day| last_call(*day, now));
    days[about_to_go..].reverse();
    Ok(days)
}

/// Write one day's rollup tables, unless events of the project were erased
/// since `before` was read ([`erasures`]; the caller computed the batches
/// after that, and the next pass rolls the day up again). Each table is
/// replaced atomically. Returns whether the files were written. The caller
/// holds the maintenance lock.
pub fn write(
    root: &Path,
    project: &str,
    day: NaiveDate,
    before: Erasures,
    batches: &[(&str, RecordBatch)],
) -> Result<bool> {
    if before != erasures(root, project) {
        return Ok(false);
    }
    let dir = day_dir(root, project, day)?;
    for (name, batch) in batches {
        write_parquet_as(&dir, name, batch)?;
    }
    Ok(true)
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

/// Delete one day's rollup, because its events are rewritten (#484), without
/// someone's or in another environment: the next pass computes it again. The
/// caller holds the maintenance lock.
pub(crate) fn forget_day(root: &Path, project: &str, day: NaiveDate) -> Result<()> {
    let dir = day_dir(root, project, day)?;
    if dir.is_dir() {
        changing(|| fs::remove_dir_all(&dir))?;
        if let Some(parent) = dir.parent() {
            sync_dir(parent)?;
        }
    }
    Ok(())
}

/// Remove `people` from the project's rollups. A day that still has its
/// events is deleted, to be rolled up again from them; any day that cannot be
/// ([`made_again`]) keeps its rollup without those people's rows in
/// [`PERSON_TABLES`]. Only the days that ended before someone's moment
/// ([`People`]) are looked at: on a later one, a table is made again when an
/// event leaves it ([`forget_day`]). A table that fails does not keep the
/// others from it. Returns the days changed. The caller holds the
/// maintenance lock.
pub(crate) fn erase(
    root: &Path,
    project: &str,
    people: &People,
    now: DateTime<Utc>,
) -> Result<usize> {
    let dir = rollups_dir(root, project)?;
    if people.is_empty() || !dir.is_dir() {
        return Ok(0);
    }
    let events = project_dir(root, project)?;
    let (mut changed, mut failed) = (0, None);
    for entry in fs::read_dir(&dir)? {
        let day = entry?.path();
        let of = crate::segments::day_of(&day);
        let ended = of
            .and_then(|d| d.succ_opt()?.and_hms_opt(0, 0, 0))
            .map_or(i64::MIN, |t| t.and_utc().timestamp_micros());
        let mut trimmed = Vec::new();
        for name in PERSON_TABLES {
            match without(&day, name, people, ended) {
                Ok(t) => trimmed.extend(t),
                Err(err) => failed = failed.or(Some(err)),
            }
        }
        if trimmed.is_empty() {
            continue;
        }
        let name = day.file_name().unwrap_or_default();
        let again = of.is_none_or(|of| made_again(root, project, of, now));
        let done = if again && events.join(name).is_dir() {
            changing(|| fs::remove_dir_all(&day))
                .map_err(Into::into)
                .and_then(|()| sync_dir(&dir))
        } else {
            let mut done = Ok(());
            for (name, batch) in trimmed {
                done = done.and(replace(&day, name, &batch));
            }
            done
        };
        match done {
            Ok(()) => changed += 1,
            Err(err) => failed = failed.or(Some(err)),
        }
    }
    failed.map_or(Ok(changed), Err)
}

/// The columns of `session_day` that say how a session started (#1207).
const STARTS: [&str; 4] = ["first_id", "landing_ts", "landing_path", "landing_channel"];

/// Take [`STARTS`] out of the days before `cutoff`, whose events are gone.
/// The counts of a day stay as long as its project (D-026), but the page
/// that someone opened leaves with the event that said so (D-015, D-268).
/// A day that fails does not keep the others from it. Returns the days
/// changed. The caller holds the maintenance lock.
pub(crate) fn forget_starts(root: &Path, project: &str, cutoff: NaiveDate) -> Result<usize> {
    let dir = rollups_dir(root, project)?;
    if !dir.is_dir() {
        return Ok(0);
    }
    let (mut changed, mut failed) = (0, None);
    for entry in fs::read_dir(&dir)? {
        let path = entry?.path();
        if crate::segments::day_of(&path).is_none_or(|day| day >= cutoff) {
            continue;
        }
        match without_starts(&path) {
            Ok(true) => changed += 1,
            Ok(false) => {}
            Err(err) => failed = Some(err),
        }
    }
    failed.map_or(Ok(changed), Err)
}

/// Rewrite the `session_day` of a day's directory without [`STARTS`], as a
/// release before them wrote it. Returns whether it had any.
fn without_starts(day: &Path) -> Result<bool> {
    let file = day.join("session_day.parquet");
    if !file.is_file() {
        return Ok(false);
    }
    let reader = ParquetRecordBatchReaderBuilder::try_new(fs::File::open(&file)?)?;
    let schema = reader.schema().clone();
    let kept: Vec<usize> = (0..schema.fields().len())
        .filter(|&i| !STARTS.contains(&schema.field(i).name().as_str()))
        .collect();
    if kept.len() == schema.fields().len() {
        return Ok(false);
    }
    let mut batches = Vec::new();
    for b in reader.build()? {
        batches.push(b?.project(&kept)?);
    }
    let schema = Arc::new(schema.project(&kept)?);
    let batch = arrow::compute::concat_batches(&schema, &batches)?;
    replace(day, "session_day", &batch)?;
    Ok(true)
}

/// Write the table `name` of a day's directory over the one that queries may
/// be reading. One of them then reads the new file with the size of the old
/// one, and fails: it runs again ([`changing`]).
fn replace(day: &Path, name: &str, batch: &RecordBatch) -> Result<()> {
    bump();
    changing(|| write_parquet_as(day, name, batch)).map(|_| ())
}

/// The columns that hold someone's id: whom a row counts for and, in
/// `session_day`, the id the session started with, which can be linked to
/// someone else (D-268).
const IDS: [&str; 2] = ["person", "first_id"];

/// The table `name` of a day's directory without the rows of the `people`
/// whose moment is not before `ended`, the end of that day, or `None` when it
/// holds none of them (or does not exist).
fn without(
    day: &Path,
    name: &'static str,
    people: &People,
    ended: i64,
) -> Result<Option<(&'static str, RecordBatch)>> {
    let file = day.join(format!("{name}.parquet"));
    if schema_of(name).is_none() || !file.is_file() {
        return Ok(None);
    }
    let file = match fs::File::open(&file) {
        // An import deletes tables without the maintenance lock (D-272).
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        opened => opened?,
    };
    let reader = ParquetRecordBatchReaderBuilder::try_new(file)?;
    // The file's own columns: one written before its table gained
    // columns (D-148) keeps the ones it has.
    let schema = reader.schema().clone();
    let mut kept = Vec::new();
    let mut gone = 0;
    for b in reader.build()? {
        let b = b?;
        let of: Vec<&StringArray> = IDS
            .iter()
            .filter_map(|name| b.column_by_name(name)?.as_any().downcast_ref())
            .collect();
        let erased = |id: &str| people.get(id).is_some_and(|until| ended <= *until);
        let gone_in = |i| of.iter().any(|c| c.is_valid(i) && erased(c.value(i)));
        let keep: BooleanArray = (0..b.num_rows()).map(|i| Some(!gone_in(i))).collect();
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

    /// When the tests erase: every day they keep the events of is recent.
    fn at() -> DateTime<Utc> {
        "2026-01-10T12:00:00Z".parse().unwrap()
    }

    fn day(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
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
            [day("2026-03-08"), day("2026-03-01")]
        );
        let g = erasures(dir.path(), "p");
        assert!(write(dir.path(), "p", day("2026-03-01"), g, &all(None)).unwrap());
        assert_eq!(missing(dir.path(), "p", now).unwrap(), [day("2026-03-08")]);
        // An erasure in another project, or in another server of the same
        // process, says nothing of this one.
        erased(dir.path(), "q");
        erased(&dir.path().join("other"), "p");
        assert_eq!(erasures(dir.path(), "p"), g);
        // An erasure in between: the stale rollup is not written.
        erased(dir.path(), "p");
        assert!(!write(dir.path(), "p", day("2026-03-08"), g, &all(None)).unwrap());
        assert!(!has(dir.path(), "p", day("2026-03-08")).unwrap());
    }

    /// The board shows the newest days, so they go first. The days about to
    /// lose their events go before them: nothing can roll them up later.
    #[test]
    fn the_newest_days_are_rolled_up_first_but_for_those_about_to_expire() {
        let dir = tempfile::tempdir().unwrap();
        let now: DateTime<Utc> = "2026-03-20T12:00:00Z".parse().unwrap();
        let ago = |days| now.date_naive() - chrono::Duration::days(days);
        let safe = EVENT_RETENTION_DAYS - LAST_CALL_DAYS;
        let order = [EVENT_RETENTION_DAYS, safe + 1, 2, 30, safe].map(ago);
        for d in order {
            fs::create_dir_all(dir.path().join(format!("events/project=p/date={d}"))).unwrap();
        }
        assert_eq!(missing(dir.path(), "p", now).unwrap(), order);
    }

    /// The counts of a day stay when its events go, without how its sessions
    /// started. One event that comes years late must not have them made again
    /// from itself alone.
    #[test]
    fn a_day_past_the_retention_keeps_the_counts_it_has() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let now: DateTime<Utc> = "2026-03-20T12:00:00Z".parse().unwrap();
        let old = now.date_naive() - chrono::Duration::days(EVENT_RETENTION_DAYS + 10);
        assert!(write(root, "p", old, erasures(root, "p"), &all(None)).unwrap());
        assert_eq!(forget_starts(root, "p", now.date_naive()).unwrap(), 1);
        assert_eq!(lacking(root, "p", old), ["session_day"]);
        fs::create_dir_all(root.join(format!("events/project=p/date={old}"))).unwrap();
        assert!(missing(root, "p", now).unwrap().is_empty());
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
            assert!(write(root, "p", day(d), erasures(root, "p"), &tables).unwrap());
        }
        let ids = People::from([("bob".to_owned(), i64::MAX)]);
        let before = generation();
        assert_eq!(erase(root, "p", &ids, at()).unwrap(), 2);
        assert_ne!(generation(), before, "a query may have read the old table");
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
        assert_eq!(erase(root, "p", &ids, at()).unwrap(), 0);
        drop_project(root, "p").unwrap();
        assert!(!rollups_dir(root, "p").unwrap().exists());
    }

    /// A table that cannot be read is said, and keeps nothing else from the
    /// erasure: neither the day's other tables nor the other days.
    #[test]
    fn a_damaged_table_does_not_stop_an_erasure() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let who: arrow::array::ArrayRef = Arc::new(StringArray::from(vec!["bob", "ann"]));
        let batch = RecordBatch::try_from_iter([("person", who)]).unwrap();
        let days = ["2026-01-01", "2026-01-02"].map(day);
        for d in days {
            let tables = [("person_day", batch.clone())];
            assert!(write(root, "p", d, erasures(root, "p"), &tables).unwrap());
            let damaged = day_dir(root, "p", d).unwrap().join("person_q.parquet");
            fs::write(damaged, "no table").unwrap();
        }
        let ids = People::from([("bob".to_owned(), i64::MAX)]);
        assert!(erase(root, "p", &ids, at()).is_err());
        for d in days {
            let dir = day_dir(root, "p", d).unwrap();
            let left = without(&dir, "person_day", &ids, i64::MIN).unwrap();
            assert!(left.is_none(), "{d}: bob is still there");
        }
    }

    /// Nothing in a count says whom it includes, nor in the rows of the
    /// person an anonymous id is linked to. So every table of a day goes when
    /// it held events of who is erased, and only then: also from a day that
    /// has only some of its tables yet (#1196).
    #[test]
    fn erasing_someone_drops_the_tables_of_the_days_of_their_events() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (bobs, anns, whole) = (day("2026-01-02"), day("2026-01-03"), day("2026-01-04"));
        let view = |who: &str, day: NaiveDate| {
            let t = day.and_hms_opt(12, 0, 0).unwrap().and_utc();
            openlens_event::Event {
                uuid: format!("{who}-{day}"),
                project: "p".into(),
                event: "$pageview".into(),
                distinct_id: who.into(),
                session_id: None,
                timestamp: t,
                received_at: t,
                url: None,
                path: None,
                feature: None,
                role: None,
                account: None,
                plan: None,
                environment: "production".into(),
                release: None,
                flags: None,
                properties: "{}".into(),
            }
        };
        let (mut w, _) = crate::Writer::open(root, crate::FlushPolicy::default()).unwrap();
        w.append(&[view("bob", bobs), view("ann", bobs), view("ann", anns)])
            .unwrap();
        w.append(&[view("bob", whole)]).unwrap();
        w.flush().unwrap();
        // Every table of that day, and no row under bob's id.
        assert!(write(root, "p", whole, erasures(root, "p"), &all(None)).unwrap());
        let counts = [("metric_q", RecordBatch::new_empty(metric_schema()))];
        for d in [bobs, anns] {
            assert!(write(root, "p", d, erasures(root, "p"), &counts).unwrap());
        }
        let ids = People::from([("bob".to_owned(), i64::MAX)]);
        assert_eq!(crate::erase_at(root, "p", &ids, at()).unwrap(), 2);
        let lacks_counts = |d| lacking(root, "p", d).contains(&"metric_q");
        assert!(lacks_counts(bobs), "they counted bob's event");
        assert!(!lacks_counts(anns), "bob had no event that day");
        assert!(lacks_counts(whole), "a table may count bob for ann");
    }

    /// A session that started with an anonymous id counts for the person it
    /// is linked to. Two people can have used that id, one after the other:
    /// erasing the second takes the anonymous id with them, also out of a day
    /// whose events are not here any more.
    #[test]
    fn erasing_an_id_takes_the_sessions_that_started_with_it() {
        use arrow::array::{ArrayRef, Float64Array, Int64Array, TimestampMicrosecondArray};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let schema = session_day_schema();
        let columns = schema.fields().iter().map(|f| -> ArrayRef {
            match (f.name().as_str(), f.data_type()) {
                ("session_id", _) => Arc::new(StringArray::from(vec!["s1", "s2"])),
                ("person", _) => Arc::new(StringArray::from(vec!["bob", "bob"])),
                ("first_id", _) => Arc::new(StringArray::from(vec!["anon", "bob"])),
                (_, DataType::Utf8) => Arc::new(StringArray::from(vec!["x"; 2])),
                (_, DataType::Int64) => Arc::new(Int64Array::from(vec![1; 2])),
                (_, DataType::Float64) => Arc::new(Float64Array::from(vec![1.0; 2])),
                _ => Arc::new(TimestampMicrosecondArray::from(vec![0; 2]).with_timezone("UTC")),
            }
        });
        let sessions = RecordBatch::try_new(schema.clone(), columns.collect()).unwrap();
        let old = day("2026-01-01");
        let tables = [("session_day", sessions)];
        assert!(write(root, "p", old, erasures(root, "p"), &tables).unwrap());
        let ids = People::from(["zoe", "anon"].map(|id| (id.to_owned(), i64::MAX)));
        assert_eq!(erase(root, "p", &ids, at()).unwrap(), 1);
        let file = day_dir(root, "p", old).unwrap().join("session_day.parquet");
        let left: Vec<String> =
            ParquetRecordBatchReaderBuilder::try_new(fs::File::open(file).unwrap())
                .unwrap()
                .build()
                .unwrap()
                .flat_map(|b| {
                    let b = b.unwrap();
                    let c = b.column_by_name("session_id").unwrap();
                    let c = c.as_any().downcast_ref::<StringArray>().unwrap();
                    c.iter().flatten().map(str::to_owned).collect::<Vec<_>>()
                })
                .collect();
        assert_eq!(left, ["s2"]);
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
            assert!(write(root, "p", day(d), erasures(root, "p"), &tables).unwrap());
        }
        // Every table is there, but the stored day lacks the new columns.
        assert!(has(root, "p", day("2026-01-02")).unwrap());
        assert_eq!(lacking(root, "p", day("2026-01-02")), ["person_day"]);
        let now = "2026-01-10T12:00:00Z".parse().unwrap();
        assert_eq!(missing(root, "p", now).unwrap(), [day("2026-01-02")]);
        // The 1st is past retention: erasing bob trims its old file.
        let ids = People::from([("bob".to_owned(), i64::MAX)]);
        assert_eq!(erase(root, "p", &ids, at()).unwrap(), 2);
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
        assert!(write(root, "p", day("2026-01-02"), erasures(root, "p"), &tables).unwrap());
        assert!(lacking(root, "p", day("2026-01-02")).is_empty());
        assert!(missing(root, "p", now).unwrap().is_empty());
    }
}
