//! Which days of stored events each query reads (#1205), for the tests that
//! keep the board on the daily tables.
//!
//! A time measured on a shared runner varies too much to say that a page
//! became slower. What does not vary is the list of files a query is planned
//! on: it comes after the partition pruning on `date`, before anything is
//! read. An engine made by [`QueryEngine::noting`] writes it down, any other
//! one does nothing.
//!
//! A scan held to a few event names is left out: files are sorted by event
//! name, so it skips most of each one.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use datafusion::datasource::physical_plan::FileScanConfig;
use datafusion::datasource::source::DataSourceExec;
use datafusion::physical_expr::PhysicalExpr;
use datafusion::physical_expr::utils::{collect_columns, split_conjunction};
use datafusion::physical_plan::ExecutionPlan;

use crate::QueryEngine;

/// One query that ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryReads {
    /// Its SQL.
    pub sql: String,
    /// The UTC days (`YYYY-MM-DD`) whose stored events it was planned to
    /// read, whatever their name or page views included. The daily tables do
    /// not count.
    pub event_days: BTreeSet<String>,
}

/// The queries run by the engines that share it, in the order they started.
#[derive(Debug, Clone, Default)]
pub struct Reads(Arc<Mutex<Vec<QueryReads>>>);

impl Reads {
    /// The queries noted so far, which are then forgotten.
    #[must_use]
    pub fn take(&self) -> Vec<QueryReads> {
        self.0
            .lock()
            .map(|mut r| std::mem::take(&mut *r))
            .unwrap_or_default()
    }

    pub(crate) fn note(&self, sql: &str, plan: &Arc<dyn ExecutionPlan>) {
        let mut event_days = BTreeSet::new();
        days_of(plan, &mut event_days);
        if let Ok(mut r) = self.0.lock() {
            r.push(QueryReads {
                sql: sql.to_owned(),
                event_days,
            });
        }
    }
}

impl QueryEngine {
    /// This engine, which notes in `reads` what each of its queries reads.
    #[must_use]
    pub fn noting(&self, reads: &Reads) -> Self {
        Self {
            reads: Some(reads.clone()),
            ..self.clone()
        }
    }
}

/// Add the days of stored events that `plan` scans to `days`.
fn days_of(plan: &Arc<dyn ExecutionPlan>, days: &mut BTreeSet<String>) {
    if let Some(scan) = plan
        .downcast_ref::<DataSourceExec>()
        .and_then(|s| s.data_source().downcast_ref::<FileScanConfig>())
        && !scan.file_source.filter().is_some_and(|f| few_names(&f))
    {
        days.extend(
            scan.file_groups
                .iter()
                .flat_map(|g| g.files())
                .filter_map(|f| event_day(f.path().as_ref()))
                .map(str::to_owned),
        );
    }
    for child in plan.children() {
        days_of(child, days);
    }
}

/// Whether `filter` holds a scan to some event names, page views not among
/// them: they are a large part of the events of an app.
fn few_names(filter: &Arc<dyn PhysicalExpr>) -> bool {
    split_conjunction(filter).into_iter().any(|part| {
        let columns = collect_columns(part);
        let sql = part.to_string();
        columns.len() == 1
            && columns.iter().all(|c| c.name() == "event")
            && (sql.contains(" = ") || sql.contains(" IN "))
            && !["!=", "NOT ", "LIKE", "$pageview"]
                .iter()
                .any(|no| sql.contains(no))
    })
}

/// The day of a stored segment, `…/events/project=P/date=DAY/FILE`; none for
/// a file of the daily tables (`…/rollups/vN/project=P/date=DAY/FILE`).
fn event_day(path: &str) -> Option<&str> {
    let mut up = path.rsplit('/').skip(1);
    let day = up.next()?.strip_prefix("date=")?;
    up.next()?.strip_prefix("project=")?;
    (up.next()? == "events").then_some(day)
}

#[cfg(test)]
mod tests {
    use super::event_day;

    #[test]
    fn a_daily_table_is_not_a_read_of_the_events() {
        assert_eq!(
            event_day("srv/data/events/project=p/date=2026-12-01/01a2.parquet"),
            Some("2026-12-01")
        );
        // A data root that is itself under a directory named `events`.
        assert_eq!(
            event_day("events/rollups/v9/project=p/date=2026-12-01/person_day.parquet"),
            None
        );
    }
}
