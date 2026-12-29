//! The paths in the daily tables, cleaned of what they held before capture
//! dropped it (D-302).

use std::fs;
use std::path::Path;

use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;

use super::{replace, rollups_dir};
use crate::Result;
use crate::erasure::clean_column;

/// The tables that hold the path of a page, each with its column.
const PATHS: [(&str, &str); 4] = [
    ("session_day", "landing_path"),
    ("click_q", "path"),
    ("label_q", "path"),
    ("scroll_q", "path"),
];

/// Take the query strings and fragments out of the paths of `project`'s
/// daily tables. A table is rewritten in place, since nothing can make it
/// again once its events are gone (D-026): two of its rows can then have the
/// same path, and every reader adds them up. Returns the tables changed. The
/// caller holds the maintenance lock.
pub(crate) fn clean_paths(root: &Path, project: &str) -> Result<usize> {
    let dir = rollups_dir(root, project)?;
    if !dir.is_dir() {
        return Ok(0);
    }
    let (mut changed, mut failed) = (0, None);
    for entry in fs::read_dir(&dir)? {
        let day = entry?.path();
        for (table, column) in PATHS {
            match clean(&day, table, column) {
                Ok(done) => changed += usize::from(done),
                Err(err) => failed = failed.or(Some(err)),
            }
        }
    }
    failed.map_or(Ok(changed), Err)
}

/// [`clean_paths`] for one table of a day's directory; false when it had
/// nothing to clean.
fn clean(day: &Path, table: &str, column: &str) -> Result<bool> {
    let file = match fs::File::open(day.join(format!("{table}.parquet"))) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        opened => opened?,
    };
    let reader = ParquetRecordBatchReaderBuilder::try_new(file)?;
    let schema = reader.schema().clone();
    let (mut batches, mut changed) = (Vec::new(), 0);
    for b in reader.build()? {
        let (b, n) = clean_column(&b?, column, openlens_event::clean_path)?;
        batches.push(b);
        changed += n;
    }
    if changed == 0 {
        return Ok(false);
    }
    replace(
        day,
        table,
        &arrow::compute::concat_batches(&schema, &batches)?,
    )?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use arrow::array::{Array, ArrayRef, Int64Array, RecordBatch, StringArray};
    use arrow::datatypes::DataType;

    use super::super::{day_dir, erasures, scroll_schema, write};
    use super::*;

    /// A day whose events are gone keeps its counts, under clean paths.
    #[test]
    fn the_paths_of_a_table_lose_their_query_string() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let schema = scroll_schema();
        let paths = ["/reset?token=abc", "/reset#top", "/"];
        let columns = schema.fields().iter().map(|f| -> ArrayRef {
            match (f.name().as_str(), f.data_type()) {
                ("path", _) => Arc::new(StringArray::from(paths.to_vec())),
                (_, DataType::Utf8) => Arc::new(StringArray::from(vec!["x"; 3])),
                _ => Arc::new(Int64Array::from(vec![1; 3])),
            }
        });
        let table = RecordBatch::try_new(schema.clone(), columns.collect()).unwrap();
        let day = "2026-01-01".parse().unwrap();
        assert!(write(root, "p", day, erasures(root, "p"), &[("scroll_q", table)]).unwrap());
        assert_eq!(clean_paths(root, "p").unwrap(), 1);
        assert_eq!(clean_paths(root, "p").unwrap(), 0);
        let file = day_dir(root, "p", day).unwrap().join("scroll_q.parquet");
        let left: Vec<RecordBatch> =
            ParquetRecordBatchReaderBuilder::try_new(fs::File::open(file).unwrap())
                .unwrap()
                .build()
                .unwrap()
                .map(|b| b.unwrap())
                .collect();
        let left = arrow::compute::concat_batches(&schema, &left).unwrap();
        let path = left.column_by_name("path").unwrap();
        let path = path.as_any().downcast_ref::<StringArray>().unwrap();
        let path: Vec<Option<&str>> = path.iter().collect();
        assert_eq!(path, [Some("/reset"), Some("/reset"), Some("/")]);
    }
}
