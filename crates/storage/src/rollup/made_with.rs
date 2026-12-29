//! Which feature map a daily table was made with, and the tables to make
//! again: once another map is in force (#1212, D-271), or because events came
//! after them ([`super::late`], D-272).
//!
//! The rows of four tables depend on the map: those with a `map_version`
//! column. A reader leaves such a table when its rows are from another
//! version, and reads the day's events instead (D-040). The background pass
//! asks the same question of every closed day every ten minutes, so the
//! version is also in the footer of the file: no row is read, and an empty
//! table, which has no row to say it, answers too.

use std::fs;
use std::path::Path;

use arrow::array::RecordBatch;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use parquet::file::statistics::Statistics;

use super::late::is_late;
use super::{closed_days, day_dir, lacking, tables};
use crate::segments::last_written;
use crate::{CLICK_DETAIL_DAYS, EVENT_RETENTION_DAYS, Result, project_dir};

/// The column of the tables whose rows depend on the feature map.
const COLUMN: &str = "map_version";

/// The name of the mark, in the metadata of the file's schema. A table
/// rewritten with the schema of its file keeps it: an erasure and
/// [`super::forget_starts`] do that.
const MARK: &str = "openlens.map_version";

/// How the mark says a version.
fn said(version: Option<i64>) -> String {
    version.map_or_else(|| "none".to_owned(), |v| v.to_string())
}

/// `table`, marked as made with the feature map `version` (`None`: without
/// a map). A table whose rows do not depend on the map is left as it is.
#[must_use]
pub fn mark(mut table: RecordBatch, version: Option<i64>) -> RecordBatch {
    if table.column_by_name(COLUMN).is_some() {
        table
            .schema_metadata_mut()
            .insert(MARK.to_owned(), said(version));
    }
    table
}

/// Whether the table `name` of the day directory `dir` was made with the
/// feature map `version`. A file from before the mark says it through its
/// rows. One that says nothing (empty and without a mark, or impossible to
/// read) was not: made once more, it will say it.
fn made_with(dir: &Path, name: &str, version: Option<i64>) -> bool {
    let Some(table) = fs::File::open(dir.join(format!("{name}.parquet")))
        .ok()
        .and_then(|file| ParquetRecordBatchReaderBuilder::try_new(file).ok())
    else {
        return false;
    };
    if let Some(mark) = table.schema().metadata().get(MARK) {
        return *mark == said(version);
    }
    // Every row has the same version, so the footer gives it as the least
    // and the greatest of the column; both are absent when no row has one.
    let version = version.as_ref();
    table.metadata().row_groups().first().is_some_and(|rows| {
        rows.columns().iter().any(|column| {
            column.column_descr().name() == COLUMN
                && matches!(
                    column.statistics(),
                    Some(Statistics::Int64(s)) if s.min_opt() == version && s.max_opt() == version
                )
        })
    })
}

/// The tables of the closed days of `project` to make again, the newest days
/// first: the board shows those. They were made with another feature map than
/// `version`, the one in force (`None`: no map) (D-271), or before some of the
/// events of their day came (D-272). A table that the day lacks is not among
/// them ([`lacking`]), and one that has both reasons is there once, so a pass
/// never makes one twice.
///
/// Only the days that still have their events: any other one keeps the tables
/// it has, since nothing can make them again. A day past the retention counts
/// as such, because its events may be half deleted. After
/// [`CLICK_DETAIL_DAYS`], the click trim writes the files of a day again, and
/// their dates no longer say when its events came.
pub fn outdated(
    root: &Path,
    project: &str,
    now: DateTime<Utc>,
    version: Option<i64>,
) -> Result<Vec<(NaiveDate, &'static str)>> {
    let events = project_dir(root, project)?;
    let first = |days| (now - Duration::days(days)).date_naive();
    let (oldest, dated) = (first(EVENT_RETENTION_DAYS), first(CLICK_DETAIL_DAYS));
    let tables = tables().map(|(name, schema)| (name, schema.field_with_name(COLUMN).is_ok()));
    let mut out = Vec::new();
    for day in closed_days(root, project, now)?.into_iter().rev() {
        if day < oldest {
            continue;
        }
        let day_events = events.join(format!("date={}", day.format("%Y-%m-%d")));
        let Some(stored) = last_written(&day_events) else {
            continue;
        };
        let dir = day_dir(root, project, day)?;
        let lacks = lacking(root, project, day);
        for (name, by_map) in tables {
            let late =
                || day >= dated && is_late(&dir.join(format!("{name}.parquet")), stored, now);
            let of_another_map = || by_map && !made_with(&dir, name, version);
            if !lacks.contains(&name) && (late() || of_another_map()) {
                out.push((day, name));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::Arc;

    use arrow::array::{ArrayRef, Int64Array, StringArray, new_null_array};

    use super::super::{empty, erase, forget_starts, generation, schema_of, write};
    use super::*;
    use crate::write_parquet_as;

    /// The tables whose rows depend on the feature map.
    const BY_MAP: [&str; 4] = [
        "person_day",
        "session_day",
        "session_feature_day",
        "success_day",
    ];

    fn day(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    /// The last closed day is then 18 March 2026.
    fn now() -> DateTime<Utc> {
        "2026-03-20T12:00:00Z".parse().unwrap()
    }

    /// The table `name` with one row, of bob's, made with the map `version`
    /// by a release that puts no mark.
    fn of_bob(name: &str, version: Option<i64>) -> RecordBatch {
        let schema = schema_of(name).unwrap();
        let columns = schema
            .fields()
            .iter()
            .map(|f| -> ArrayRef {
                match f.name().as_str() {
                    "person" => Arc::new(StringArray::from(vec!["bob"])),
                    COLUMN => Arc::new(Int64Array::from(vec![version])),
                    _ => new_null_array(f.data_type(), 1),
                }
            })
            .collect();
        RecordBatch::try_new(schema, columns).unwrap()
    }

    /// A day with a file of events and every daily table, empty and made
    /// with the map `version`.
    fn rolled(root: &Path, day: NaiveDate, version: Option<i64>) {
        let events = root.join(format!("events/project=p/date={day}"));
        fs::create_dir_all(&events).unwrap();
        fs::write(events.join("segment.parquet"), "").unwrap();
        let tables: Vec<_> = empty()
            .into_iter()
            .map(|(name, table)| (name, mark(table, version)))
            .collect();
        assert!(write(root, "p", day, erasures(root, "p"), &tables).unwrap());
    }

    fn all_of(days: &[&str]) -> Vec<(NaiveDate, &'static str)> {
        days.iter()
            .flat_map(|d| BY_MAP.map(|name| (day(d), name)))
            .collect()
    }

    /// The mark says it, for an empty table as well. A file from before the
    /// mark says it through its rows, and an empty one says nothing.
    #[test]
    fn a_table_says_which_map_it_was_made_with() {
        let dir = tempfile::tempdir().unwrap();
        let versions = [None, Some(4), Some(5)];
        for made in versions {
            let table = of_bob("person_day", made);
            let empty = table.slice(0, 0);
            for (what, table, says) in [
                ("marked", mark(table.clone(), made), true),
                ("marked and empty", mark(empty.clone(), made), true),
                ("not marked", table, true),
                ("not marked and empty", empty, false),
            ] {
                write_parquet_as(dir.path(), "person_day", &table).unwrap();
                for asked in versions {
                    assert_eq!(
                        made_with(dir.path(), "person_day", asked),
                        says && asked == made,
                        "{what}, made with {made:?}: is it {asked:?}?"
                    );
                }
            }
        }
        let damaged = dir.path().join("person_day.parquet");
        fs::write(damaged, "not a Parquet file").unwrap();
        assert!(!made_with(dir.path(), "person_day", None));
    }

    /// Only the tables that depend on the map, newest day first, and only
    /// for the closed days that still have their events: the others keep
    /// the tables they have.
    #[test]
    fn the_tables_made_with_another_map_are_listed_newest_day_first() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        // Not closed yet, closed, the last one kept, past the retention.
        let first = now().date_naive() - Duration::days(EVENT_RETENTION_DAYS);
        let (first, past) = (first.to_string(), first.pred_opt().unwrap());
        for d in ["2026-03-19", "2026-03-18", "2026-03-02", "2026-03-10"] {
            rolled(root, day(d), Some(4));
        }
        rolled(root, day(&first), Some(4));
        rolled(root, past, Some(4));
        // Two days whose events are gone, with and without their directory.
        for d in ["2026-03-05", "2026-03-06"] {
            rolled(root, day(d), Some(4));
            let events = root.join(format!("events/project=p/date={d}"));
            fs::remove_file(events.join("segment.parquet")).unwrap();
        }
        fs::remove_dir(root.join("events/project=p/date=2026-03-06")).unwrap();

        let days = ["2026-03-18", "2026-03-10", "2026-03-02", first.as_str()];
        for in_force in [Some(5), None] {
            let listed = outdated(root, "p", now(), in_force).unwrap();
            assert_eq!(listed, all_of(&days), "{in_force:?}");
        }
        assert!(outdated(root, "p", now(), Some(4)).unwrap().is_empty());
        // Made again, a day is done.
        rolled(root, day("2026-03-10"), Some(5));
        assert_eq!(
            outdated(root, "p", now(), Some(5)).unwrap(),
            all_of(&["2026-03-18", "2026-03-02", first.as_str()])
        );
    }

    /// A table that both gained columns and was made with another map is
    /// one that the day lacks, and only that: a pass makes it once.
    #[test]
    fn a_table_to_make_again_for_two_reasons_is_listed_once() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let d = day("2026-03-10");
        rolled(root, d, Some(4));
        // As a release before their last column wrote them.
        for name in ["person_day", "session_day"] {
            let table = mark(of_bob(name, Some(4)), Some(4));
            let before: Vec<usize> = (0..table.num_columns() - 1).collect();
            let tables = [(name, table.project(&before).unwrap())];
            assert!(write(root, "p", d, erasures(root, "p"), &tables).unwrap());
        }
        assert_eq!(lacking(root, "p", d), ["person_day", "session_day"]);
        assert_eq!(
            outdated(root, "p", now(), Some(5)).unwrap(),
            [(d, "session_feature_day"), (d, "success_day")]
        );
    }

    /// Once the events of a day are gone, its tables are still rewritten:
    /// without someone who is erased, and without how its sessions started.
    /// They keep their mark, and nothing asks for them to be made again.
    #[test]
    fn a_table_rewritten_without_its_events_keeps_its_mark() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let d = day("2024-12-01");
        let tables = BY_MAP.map(|name| (name, mark(of_bob(name, Some(4)), Some(4))));
        assert!(write(root, "p", d, erasures(root, "p"), &tables).unwrap());
        assert_eq!(forget_starts(root, "p", day("2025-01-01")).unwrap(), 1);
        let ids: HashSet<String> = ["bob".to_owned()].into();
        assert_eq!(erase(root, "p", &ids).unwrap(), 1);
        // They had bob's rows only: nothing but the mark is left to say it.
        let tables = day_dir(root, "p", d).unwrap();
        for name in BY_MAP {
            assert!(made_with(&tables, name, Some(4)), "{name}");
            assert!(!made_with(&tables, name, None), "{name}");
        }
        assert!(outdated(root, "p", now(), Some(5)).unwrap().is_empty());
    }
}
