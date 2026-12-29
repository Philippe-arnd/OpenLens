//! A daily table made again while queries read it (#1212, D-271).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use arrow::array::{ArrayRef, Int64Array, RecordBatch, StringArray, new_null_array};
use openlens_query::replacing;
use openlens_storage::rollup;

use super::*;

/// A `person_day` with one event of each of `people` people.
fn person_day(people: usize) -> RecordBatch {
    let schema = rollup::person_day_schema();
    let names: Vec<String> = (0..people).map(|i| format!("person-{i}")).collect();
    let columns = schema
        .fields()
        .iter()
        .map(|f| -> ArrayRef {
            match f.name().as_str() {
                "person" => Arc::new(StringArray::from(names.clone())),
                "events" => Arc::new(Int64Array::from(vec![1; people])),
                _ => new_null_array(f.data_type(), people),
            }
        })
        .collect();
    RecordBatch::try_new(schema, columns).unwrap()
}

/// After a change of the feature map, the pass makes hundreds of tables
/// again, each under the name it had. A query that listed the old file reads
/// the new one with the size and the footer of the old one, and fails: it
/// runs once more, so its reader sees no error.
#[tokio::test]
async fn no_query_fails_while_the_daily_tables_are_made_again() {
    let dir = tempfile::tempdir().unwrap();
    let done = Arc::new(AtomicBool::new(false));
    let pass = std::thread::spawn({
        let (root, done) = (dir.path().to_owned(), done.clone());
        // Never twice the same size: the old footer does not fit the new file.
        let tables = [1, 5_000].map(|people| [("person_day", person_day(people))]);
        move || {
            while !done.load(Ordering::Relaxed) {
                for table in &tables {
                    for day in ["2026-03-01", "2026-03-02", "2026-03-03"] {
                        let (day, made) = (day.parse().unwrap(), rollup::erasures(&root, "p"));
                        replacing(|| rollup::write(&root, "p", day, made, table)).unwrap();
                    }
                }
            }
        }
    });
    let q = QueryEngine::new(dir.path(), Limits::default());
    let mut failed = Vec::new();
    for _ in 0..40 {
        let sql = "SELECT count(DISTINCT person) AS n, sum(events) AS e FROM person_day";
        if let Err(e) = q.sql("p", sql).await {
            failed.push(e.to_string());
        }
    }
    done.store(true, Ordering::Relaxed);
    pass.join().unwrap();
    assert!(failed.is_empty(), "{failed:#?}");
}
