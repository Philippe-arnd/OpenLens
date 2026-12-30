//! The latest release of a period (#1400): what came "since the release" on
//! a page is counted from its first event.
//!
//! The closed days come from `session_day`, the others from the events. That
//! table is read whatever the feature map it was made with: a release and a
//! time do not depend on it.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::{EngineError, Result, float, text};

/// Days read before the period, to tell a release that came in it from one
/// that was there before.
const BEFORE: i64 = 30;

/// The latest release of a period.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LatestRelease {
    /// Its name.
    pub release: String,
    /// Its first event (UTC, `YYYY-MM-DDTHH:MM:SS`).
    pub from: String,
    /// The same moment.
    #[serde(skip)]
    pub at: DateTime<Utc>,
}

/// The release of `environment` that came last in the last `days` before
/// `now`; none when none came in them.
///
/// # Errors
/// A bad environment or a failed query.
pub(crate) async fn latest_release(
    q: &QueryEngine,
    project: &str,
    environment: &str,
    days: i64,
    now: DateTime<Utc>,
) -> Result<Option<LatestRelease>> {
    let from = now - Duration::days(days);
    latest_release_in(q, project, environment, (from, None), now).await
}

/// [`latest_release`] of the period that starts at `from` and ends before
/// `until` (none: now).
///
/// # Errors
/// A bad environment or a failed query.
pub(crate) async fn latest_release_in(
    q: &QueryEngine,
    project: &str,
    environment: &str,
    (from, until): (DateTime<Utc>, Option<DateTime<Utc>>),
    now: DateTime<Utc>,
) -> Result<Option<LatestRelease>> {
    let start = from;
    let since = (start - Duration::days(BEFORE)).date_naive();
    let last = openlens_query::last_closed(now);
    let mut params = openlens_sqlgen::Params::new();
    let env = params
        .set("env", environment)
        .map_err(|_| EngineError::InvalidFilter("environment"))?;
    let q = &q.with_params(&params);
    let sql = format!(
        "SELECT DISTINCT date FROM session_day WHERE date >= '{since}' AND date <= '{last}'"
    );
    let closed: Vec<String> = q
        .sql(project, &sql)
        .await?
        .rows
        .iter()
        .filter_map(|r| NaiveDate::parse_from_str(&text(r, "date")?, "%Y-%m-%d").ok())
        .map(|d| format!("'{d}'"))
        .collect();
    let w = format!(
        "date >= '{since}' AND environment = {env} AND release IS NOT NULL AND release <> ''"
    );
    let mut from = format!(
        "SELECT release, min(timestamp) AS first_ts FROM events \
         WHERE {w} AND session_id IS NOT NULL"
    );
    if closed.is_empty() {
        from.push_str(" GROUP BY release");
    } else {
        let closed = closed.join(", ");
        from.push_str(&format!(
            " AND date NOT IN ({closed}) GROUP BY release \
             UNION ALL SELECT release, min(first_ts) AS first_ts FROM session_day \
             WHERE {w} AND date IN ({closed}) GROUP BY release"
        ));
    }
    // One that came after the period is not in it.
    let ended = until.map_or_else(String::new, |t| {
        format!(" HAVING min(first_ts) < {}", crate::before(t, 0))
    });
    let sql = format!(
        "SELECT release, date_part('epoch', min(first_ts)) AS first FROM ({from}) r \
         GROUP BY release{ended} ORDER BY min(first_ts) DESC, release LIMIT 1"
    );
    let rows = q.sql(project, &sql).await?.rows;
    let latest = rows.first().and_then(|r| {
        let at = DateTime::from_timestamp(float(r, "first") as i64, 0)?;
        Some(LatestRelease {
            release: text(r, "release")?,
            from: at.format("%Y-%m-%dT%H:%M:%S").to_string(),
            at,
        })
    });
    Ok(latest.filter(|l| l.at >= start))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::whole::tests::{engine, event};

    #[tokio::test]
    async fn the_latest_release_is_the_one_that_came_last_in_the_period() {
        let mut all = Vec::new();
        for (release, env, days) in [
            ("v1", "production", 20),
            // Still in use after the next one came.
            ("v1", "production", 1),
            ("v2", "production", 5),
            ("v3", "staging", 1),
        ] {
            let mut e = event("ann", &format!("{release}-{days}"), "$pageview");
            e.timestamp = Utc::now() - Duration::days(days);
            e.release = Some(release.into());
            e.environment = env.into();
            all.push(e);
        }
        let (_dir, q) = engine(&all, 1_000);
        let of = async |env, days| {
            let l = latest_release(&q, "p", env, days, Utc::now()).await;
            l.unwrap().map(|l| l.release)
        };
        assert_eq!(of("production", 28).await.as_deref(), Some("v2"));
        assert_eq!(of("staging", 28).await.as_deref(), Some("v3"));
        // Both were there before the last three days.
        assert_eq!(of("production", 3).await, None);
        assert_eq!(of("nowhere", 28).await, None);
        // A period that ended before v2 came.
        let ago = |d| Utc::now() - Duration::days(d);
        let ended = (ago(28), Some(ago(10)));
        let l = latest_release_in(&q, "p", "production", ended, Utc::now()).await;
        assert_eq!(l.unwrap().map(|l| l.release).as_deref(), Some("v1"));
    }
}
