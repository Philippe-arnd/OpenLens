//! A query whose rows are counted one by one, never held together (D-328).
//!
//! [`QueryEngine::sql`] gives its rows back as JSON, 10,000 at most: right
//! for an answer that somebody reads. Several blocks of a page can also be
//! counts over the same people, hundreds of thousands of them. In SQL, each
//! block would group these people again.

use std::sync::Arc;

use arrow::array::{Array, ArrayRef, AsArray, Int64Array, StringArray};
use arrow::datatypes::{DataType, Int64Type};
use datafusion::physical_plan::SendableRecordBatchStream;
use futures::StreamExt;

use crate::{QueryEngine, QueryError, Reads, bind, offload, plan};

/// A column of a batch: numbers, or text.
enum Column {
    Int(Int64Array),
    Text(StringArray),
}

impl Column {
    /// `a` as text when it holds some, else as whole numbers.
    fn of(a: &ArrayRef) -> Result<Self, QueryError> {
        let storage = |e: arrow::error::ArrowError| QueryError::Storage(e.to_string());
        let text = matches!(
            a.data_type(),
            DataType::Utf8 | DataType::LargeUtf8 | DataType::Utf8View | DataType::Dictionary(..)
        );
        if text {
            let a = arrow::compute::cast(a, &DataType::Utf8).map_err(storage)?;
            Ok(Self::Text(a.as_string::<i32>().clone()))
        } else {
            let a = arrow::compute::cast(a, &DataType::Int64).map_err(storage)?;
            Ok(Self::Int(a.as_primitive::<Int64Type>().clone()))
        }
    }
}

/// One row of a [`QueryEngine::fold`]: its columns by place, from 0.
pub struct Row<'a> {
    columns: &'a [Column],
    at: usize,
}

impl Row<'_> {
    /// The whole number in the column `i`. None for a NULL, a text or a
    /// column the query does not have.
    #[must_use]
    pub fn int(&self, i: usize) -> Option<i64> {
        match self.columns.get(i)? {
            Column::Int(a) => a.is_valid(self.at).then(|| a.value(self.at)),
            Column::Text(_) => None,
        }
    }

    /// The text in the column `i`. None for a NULL, a number or a column the
    /// query does not have.
    #[must_use]
    pub fn text(&self, i: usize) -> Option<&str> {
        match self.columns.get(i)? {
            Column::Text(a) => a.is_valid(self.at).then(|| a.value(self.at)),
            Column::Int(_) => None,
        }
    }
}

impl QueryEngine {
    /// Run one read-only SQL query on `project`'s events and `add` each of
    /// its rows, in no order, to what starts as `T::default()`. Only that and
    /// one batch of rows are held. Whole numbers and text only.
    ///
    /// It has the slot, the time limit and the second attempt of
    /// [`QueryEngine::sql`]; a second attempt starts from nothing again.
    ///
    /// The pages run one at a time: it is made for the queries that group
    /// everyone. Who waits for the one before holds no slot, so it always
    /// ends. The server's own work ([`QueryEngine::behind_pages`]) stays out
    /// of this order, or a page would wait for the turn of a background query
    /// (D-310). Its turns are its limit.
    ///
    /// # Errors
    /// Those of [`QueryEngine::sql`].
    pub async fn fold<T, F>(&self, project: &str, sql: &str, add: F) -> Result<T, QueryError>
    where
        T: Default + Send + 'static,
        F: Fn(&mut T, &Row<'_>) + Send + Sync + 'static,
    {
        let this = self.clone();
        let (project, sql) = (project.to_owned(), sql.to_owned());
        offload(async move {
            let _alone = if this.background {
                None
            } else {
                this.folds.acquire().await.ok()
            };
            let (project, sql, add) = (&project, &sql, &add);
            this.attempts(|q| async move { q.fold_here(project, sql, add).await })
                .await
        })
        .await
    }

    async fn fold_here<T, F>(&self, project: &str, sql: &str, add: &F) -> Result<T, QueryError>
    where
        T: Default + Send,
        F: Fn(&mut T, &Row<'_>) + Sync,
    {
        self.timed(
            sql,
            Box::pin(async {
                let (ctx, daily) = self.context(project).await?;
                let query = bind(plan(&ctx, sql, Some(daily)).await?, &self.params)?;
                let mut batches = start(query, self.reads.as_ref().map(|r| (r, sql))).await?;
                let mut out = T::default();
                while let Some(batch) = batches.next().await {
                    let batch = batch.map_err(|e| QueryError::Rejected(e.to_string()))?;
                    let columns: Vec<Column> = batch
                        .columns()
                        .iter()
                        .map(Column::of)
                        .collect::<Result<_, _>>()?;
                    for at in 0..batch.num_rows() {
                        let columns = &columns;
                        add(&mut out, &Row { columns, at });
                    }
                }
                Ok(out)
            }),
        )
        .await
    }
}

/// Start a query: its rows, in batches. With `reads`, note there what it is
/// planned to read, under its SQL.
pub(crate) async fn start(
    df: datafusion::dataframe::DataFrame,
    reads: Option<(&Reads, &str)>,
) -> Result<SendableRecordBatchStream, QueryError> {
    // `DataFrame::execute_stream`, with the plan at hand.
    let task = Arc::new(df.task_ctx());
    let plan = df
        .create_physical_plan()
        .await
        .map_err(|e| QueryError::Rejected(e.to_string()))?;
    if let Some((reads, sql)) = reads {
        reads.note(sql, &plan);
    }
    datafusion::physical_plan::execute_stream(plan, task)
        .map_err(|e| QueryError::Rejected(e.to_string()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use std::time::Duration;

    use crate::slots::background_turns;
    use crate::{Limits, QueryEngine, QueryError, Row};

    #[derive(Debug, Default, PartialEq)]
    struct Seen {
        rows: i64,
        sum: i64,
        named: Vec<String>,
        nulls: i64,
    }

    fn count(n: &mut i64, _: &Row<'_>) {
        *n += 1;
    }

    /// Every row is counted, past the cap on the rows of an answer, with its
    /// numbers, its texts and what is missing.
    #[tokio::test]
    async fn every_row_is_counted_whatever_the_cap_on_an_answer() {
        let dir = tempfile::tempdir().unwrap();
        let limits = Limits {
            max_rows: 10,
            ..Limits::default()
        };
        let q = QueryEngine::new(dir.path(), limits);
        let rows = "SELECT value AS n, CASE WHEN value = 7 THEN 'seven' END AS name \
                    FROM generate_series(1, 20000)";
        let answer = q.sql("p", rows).await.unwrap();
        assert!(answer.truncated);
        let seen: Seen = q
            .fold("p", rows, |s: &mut Seen, r| {
                s.rows += 1;
                s.sum += r.int(0).unwrap_or(0);
                match r.text(1) {
                    Some(name) => s.named.push(name.to_owned()),
                    None => s.nulls += 1,
                }
                // Neither the other type nor a column that is not there.
                assert!(r.text(0).is_none() && r.int(1).is_none() && r.int(2).is_none());
            })
            .await
            .unwrap();
        assert_eq!((seen.rows, seen.sum), (20_000, 20_000 * 20_001 / 2));
        assert_eq!((seen.named, seen.nulls), (vec!["seven".to_owned()], 19_999));
    }

    /// A fold is held to the rules of the other queries: it only reads, and
    /// one that fails gives its turn back.
    #[tokio::test]
    async fn a_fold_only_reads_and_gives_its_turn_back() {
        let dir = tempfile::tempdir().unwrap();
        let q = QueryEngine::new(dir.path(), Limits::default());
        for refused in ["CREATE TABLE t (a INT)", "SELECT nothing FROM nowhere"] {
            let r: Result<i64, _> = q.fold("p", refused, count).await;
            assert!(matches!(r, Err(QueryError::Rejected(_))), "{refused}");
        }
        let one = q.fold("p", "SELECT 1", count);
        let two = q.fold("p", "SELECT 1 UNION ALL SELECT 2", count);
        let (one, two) = futures::join!(one, two);
        assert_eq!((one.unwrap(), two.unwrap()), (1, 2));
    }

    /// D-310: with every background turn taken and a background fold that
    /// waits for one, a page's fold ends.
    #[tokio::test]
    async fn a_background_fold_never_holds_back_a_page() {
        let dir = tempfile::tempdir().unwrap();
        let q = QueryEngine::new(dir.path(), Limits::default());
        let turns = background_turns(q.hot_slots);
        let held = q.turns.acquire_many(turns).await.unwrap();
        let jobs = q.behind_pages();
        let job = tokio::spawn(async move { jobs.fold("p", "SELECT 1", count).await });
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!job.is_finished(), "no turn left");
        let page = q.fold("p", "SELECT 1", count);
        let page = tokio::time::timeout(Duration::from_secs(30), page).await;
        assert_eq!(page.unwrap().unwrap(), 1);
        drop(held);
        assert_eq!(job.await.unwrap().unwrap(), 1);
    }
}
