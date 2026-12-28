//! When a session counts for a task (D-252): once it has been quiet for 30
//! minutes. Before that the task may still be completed, so the session is
//! neither a success nor a failure. Every surface that gives a completion
//! asks this question here, so that they agree.

use chrono::{DateTime, Utc};

/// A session is over after 30 minutes without an event.
pub(crate) const SESSION_OVER_SECS: i64 = 30 * 60;

/// An aggregate: 1 when one of the times `at` (a column) is in the last 30
/// minutes before `now`, else 0. Over the rows of a session on a feature,
/// it says that the session may still complete that feature's task.
pub(crate) fn still(at: &str, now: DateTime<Utc>) -> String {
    format!(
        "max(CASE WHEN {at} >= {} THEN 1 ELSE 0 END)",
        crate::before(now, SESSION_OVER_SECS)
    )
}
