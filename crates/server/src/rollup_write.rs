//! The blocking half of a rollup pass (#676): the maintenance lock (a std
//! mutex an erasure can hold for minutes) and the Parquet write run on a
//! blocking thread, never on an async worker, so `/capture` keeps its
//! workers while an erasure runs.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use chrono::NaiveDate;

use crate::{AppState, privacy};

/// What became of one table of a closed day (#1196).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Written.
    Written,
    /// Events were erased, moved or imported while it was computed, so it
    /// was not written. The next pass computes it again: this is not a
    /// failure.
    Refused,
    /// Not computed or not written; the log names the table and says why.
    Failed,
    /// The pass must stop: the lock is poisoned, the server is stopping or
    /// the feature map cannot be read.
    Stop,
}

/// Write the table `name` of a closed day with `write` (given the data
/// directory and the project), under the maintenance lock, on a blocking
/// thread. A failed write is logged.
pub(crate) async fn table<F>(
    state: &AppState,
    project: &str,
    day: NaiveDate,
    name: &'static str,
    write: F,
) -> Outcome
where
    F: FnOnce(&Path, &str) -> openlens_storage::Result<bool> + Send + 'static,
{
    let (st, id) = (state.clone(), project.to_owned());
    let done = tokio::task::spawn_blocking(move || {
        let Ok(_guard) = privacy::MAINTENANCE.lock() else {
            return Outcome::Stop;
        };
        // Caught here, the lock still held: a write that crashes must not
        // leave it unusable for the other tables, nor for an erasure.
        let write = AssertUnwindSafe(|| write(&st.data_dir, &id));
        let done = openlens_query::replacing(|| catch_unwind(write));
        let Ok(done) = done else {
            tracing::error!(project = %id, %day, table = name, "rollup write crashed");
            return Outcome::Failed;
        };
        match done {
            Ok(true) => {
                st.boards.closed().days_changed(&id, [day]);
                Outcome::Written
            }
            Ok(false) => Outcome::Refused,
            Err(err) => {
                tracing::warn!(project = %id, %day, table = name, %err, "rollup not written");
                Outcome::Failed
            }
        }
    });
    match done.await {
        Ok(outcome) => outcome,
        Err(err) => {
            tracing::error!(project, %err, "rollup write stopped");
            Outcome::Stop
        }
    }
}
