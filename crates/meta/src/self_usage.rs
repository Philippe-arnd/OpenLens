//! OpenLens's own footprint over time (#990): one row per UTC day with
//! the process's resident memory, sampled every minute by the server
//! (samples, sum, min and max, so the day's mean is exact), the bytes
//! under the data directory at the last disk measurement, and how many
//! times the server started that day. Rows older than [`KEEP_DAYS`] days
//! are deleted on every write. Fixed values, no setting.

use chrono::{Days, NaiveDate};

use super::*;

/// The table, created next to the main schema.
pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS self_usage_days (
  day TEXT PRIMARY KEY,
  samples INTEGER NOT NULL DEFAULT 0,
  rss_sum INTEGER NOT NULL DEFAULT 0,
  rss_min INTEGER,
  rss_max INTEGER,
  data_bytes INTEGER,
  restarts INTEGER NOT NULL DEFAULT 0
);
";

/// Days of rows kept.
pub const KEEP_DAYS: u64 = 90;

/// One UTC day of OpenLens's own footprint.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SelfUsageDay {
    /// The UTC day, `YYYY-MM-DD`.
    pub day: String,
    /// Resident memory samples taken (one a minute while running).
    pub samples: i64,
    /// Smallest resident memory sampled, bytes.
    pub rss_min_bytes: Option<i64>,
    /// Mean resident memory over the samples, bytes.
    pub rss_mean_bytes: Option<i64>,
    /// Largest resident memory sampled, bytes.
    pub rss_max_bytes: Option<i64>,
    /// Bytes under the data directory at the day's last disk measurement.
    pub data_bytes: Option<i64>,
    /// Times the server started that day (the first start included).
    pub restarts: i64,
}

fn day_text(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// The first day kept at `at`: older rows go.
fn oldest_kept(at: DateTime<Utc>) -> String {
    let today = at.date_naive();
    day_text(
        today
            .checked_sub_days(Days::new(KEEP_DAYS))
            .unwrap_or(today),
    )
}

fn as_i64(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn prune(c: &Connection, at: DateTime<Utc>) -> rusqlite::Result<()> {
    c.execute(
        "DELETE FROM self_usage_days WHERE day < ?1",
        [oldest_kept(at)],
    )?;
    Ok(())
}

impl Meta {
    /// Count a start of the server on `at`'s day, and drop rows past
    /// [`KEEP_DAYS`].
    pub fn record_self_start(&self, at: DateTime<Utc>) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO self_usage_days (day, restarts) VALUES (?1, 1) \
                 ON CONFLICT(day) DO UPDATE SET restarts = restarts + 1",
                [day_text(at.date_naive())],
            )?;
            prune(c, at)?;
            Ok(())
        })
    }

    /// Add one resident memory sample (`rss` bytes) to `at`'s day, with
    /// the bytes under the data directory when measured (kept when not),
    /// and drop rows past [`KEEP_DAYS`].
    pub fn record_self_sample(
        &self,
        at: DateTime<Utc>,
        rss: u64,
        data_bytes: Option<u64>,
    ) -> Result<()> {
        let rss = as_i64(rss);
        self.with(|c| {
            c.execute(
                "INSERT INTO self_usage_days (day, samples, rss_sum, rss_min, rss_max, data_bytes) \
                 VALUES (?1, 1, ?2, ?2, ?2, ?3) \
                 ON CONFLICT(day) DO UPDATE SET samples = samples + 1, \
                 rss_sum = rss_sum + excluded.rss_sum, \
                 rss_min = min(coalesce(rss_min, excluded.rss_min), excluded.rss_min), \
                 rss_max = max(coalesce(rss_max, excluded.rss_max), excluded.rss_max), \
                 data_bytes = coalesce(excluded.data_bytes, data_bytes)",
                params![day_text(at.date_naive()), rss, data_bytes.map(as_i64)],
            )?;
            prune(c, at)?;
            Ok(())
        })
    }

    /// The days kept at `at` ([`KEEP_DAYS`] at most, and today), oldest
    /// first.
    pub fn self_usage_days(&self, at: DateTime<Utc>) -> Result<Vec<SelfUsageDay>> {
        self.read(|c| {
            let mut st = c.prepare(
                "SELECT day, samples, rss_sum, rss_min, rss_max, data_bytes, restarts \
                 FROM self_usage_days WHERE day >= ?1 ORDER BY day LIMIT ?2",
            )?;
            let rows = st
                .query_map(params![oldest_kept(at), as_i64(KEEP_DAYS + 1)], |r| {
                    let samples: i64 = r.get(1)?;
                    let sum: i64 = r.get(2)?;
                    Ok(SelfUsageDay {
                        day: r.get(0)?,
                        samples,
                        rss_min_bytes: r.get(3)?,
                        rss_mean_bytes: (samples > 0).then(|| sum / samples),
                        rss_max_bytes: r.get(4)?,
                        data_bytes: r.get(5)?,
                        restarts: r.get(6)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }
}
