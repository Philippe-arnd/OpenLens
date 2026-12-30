//! What a report is asked for: its filters and its span of time.

use super::*;

/// The time window of the board's period blocks (D-161, D-060).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Window {
    /// Each block keeps its fixed window (7, 14 or 30 days): what alerts,
    /// goals, the digest, Ask and shared boards read.
    #[default]
    Fixed,
    /// The last 7 × 24 hours against the 7 × 24 hours before, whatever
    /// the releases (D-161, as the portfolio's D-149): the board pages.
    /// The releases first seen in it are markers on its daily chart.
    /// It was "since the current release" (D-055), named `release`, which
    /// still reads as this one.
    #[serde(alias = "release")]
    Rolling,
    /// From the first day to the last, both included, in the reader's
    /// days (D-137), against the same length before (D-060). At most 400
    /// days, none in the future, within the 400 days kept (D-015).
    Range {
        /// First day.
        from: chrono::NaiveDate,
        /// Last day (today at the latest).
        to: chrono::NaiveDate,
    },
    /// While `release` was the environment's newest: from its first event
    /// to the first event of the next release, or now (D-060).
    Since {
        /// The release, one `releases.list` shows for the environment.
        release: String,
    },
}

/// Filters every board number honours. No other knobs (D-014).
#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct Filters {
    /// Environment (default `production`).
    pub environment: String,
    /// Raw role value, or all roles.
    pub role: Option<String>,
    /// Release, or all releases.
    pub release: Option<String>,
    /// Include the team's own users (identified with `internal: true`).
    /// Off by default: on a small app the team's clicks would weigh a lot.
    pub internal: bool,
    /// The time zone (IANA name) where a day and a week start: the
    /// reader's, else UTC (D-137). A project owns none.
    pub tz: String,
    /// The window of the board's period blocks (D-161): fixed unless a
    /// board page asks for the rolling 7 days.
    #[serde(default)]
    pub window: Window,
}

impl Default for Filters {
    fn default() -> Self {
        Self {
            environment: "production".into(),
            role: None,
            release: None,
            internal: false,
            tz: "UTC".into(),
            window: Window::Fixed,
        }
    }
}

/// Quote a user-supplied value as a SQL string literal. Values are bounded
/// and restricted to printable characters, then single quotes are doubled.
/// Bind a value from a request to a placeholder of `p` (#310).
pub(crate) fn bind(p: &mut openlens_sqlgen::Params, v: &str) -> Result<String> {
    p.bind(v).map_err(|_| EngineError::InvalidFilter("value"))
}

pub(crate) fn lit(v: &str) -> Result<String> {
    openlens_sqlgen::lit(v).map_err(|_| EngineError::InvalidFilter("value"))
}

impl Filters {
    /// The values of `clause`'s placeholders (#310).
    pub(crate) fn params(&self) -> Result<openlens_sqlgen::Params> {
        let mut p = openlens_sqlgen::Params::new();
        let bad = |_| EngineError::InvalidFilter("value");
        p.set("env", &self.environment).map_err(bad)?;
        if let Some(r) = &self.role {
            p.set("role", r).map_err(bad)?;
        }
        if let Some(r) = &self.release {
            p.set("release", r).map_err(bad)?;
        }
        Ok(p)
    }

    /// WHERE clause for these filters plus a time window of `days`.
    /// `expr` (a UTC timestamp) as wall-clock time in the reader's zone,
    /// for `date_trunc` and casts to a date.
    pub(crate) fn local(&self, expr: &str) -> Result<String> {
        if self.tz == "UTC" {
            return Ok(expr.to_owned());
        }
        if self.tz.is_empty()
            || self.tz.len() > 64
            || !self
                .tz
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/_+-".contains(&b))
        {
            return Err(EngineError::InvalidFilter("timezone"));
        }
        Ok(format!(
            "to_local_time(arrow_cast({expr}, 'Timestamp(Microsecond, Some(\"{}\"))'))",
            self.tz
        ))
    }

    /// The local day of the `timestamp` column, as `YYYY-MM-DD`.
    pub(crate) fn day(&self) -> Result<String> {
        if self.tz == "UTC" {
            return Ok("date".to_owned());
        }
        Ok(format!(
            "CAST(CAST({} AS DATE) AS VARCHAR)",
            self.local("timestamp")?
        ))
    }

    pub(crate) fn clause(&self, days: i64) -> Result<String> {
        self.clause_at(days, Utc::now())
    }

    /// [`Filters::clause`], with the window's first day taken at `now`.
    pub(crate) fn clause_at(&self, days: i64, now: chrono::DateTime<Utc>) -> Result<String> {
        self.clause_span(Span::days(days), now)
    }

    /// WHERE clause for these filters over the span `s`, its days taken
    /// at `now` (D-055).
    pub(crate) fn clause_span(&self, s: Span, now: chrono::DateTime<Utc>) -> Result<String> {
        let since = (now - Duration::seconds(s.start)).format("%Y-%m-%d");
        // The values are placeholders, filled from `params()` (#310): the
        // engine runs every query of a function on `q.with_params`.
        // The bounds are the instants `now` gives, not the query's own
        // `now()`: the span was resolved from `now` (a release window
        // starts at the release's first event), and the query runs later,
        // which moved the release's first events out of its window (#568).
        let mut w = format!(
            "date >= '{since}' AND timestamp >= {}",
            before(now, s.start)
        );
        if s.end > 0 {
            let until = (now - Duration::seconds(s.end)).format("%Y-%m-%d");
            w.push_str(&format!(
                " AND date <= '{until}' AND timestamp < {}",
                before(now, s.end)
            ));
        }
        w.push_str(" AND environment = $env");
        if self.role.is_some() {
            w.push_str(" AND role = $role");
        }
        if self.release.is_some() {
            w.push_str(" AND release = $release");
        }
        if !self.internal {
            // A lookup, not `NOT IN (SELECT … FROM persons)`: that anti join
            // was built on the events and returned them as one batch (#444).
            w.push_str(" AND NOT is_internal(distinct_id)");
        }
        Ok(w)
    }
}

/// A span of time before now: from `start` seconds ago to `end` seconds
/// ago (`end` 0: until now). The fixed windows are spans of whole days
/// ending now; a board window and its comparison are any span (D-055, D-060).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Span {
    /// Seconds before now the span starts.
    pub start: i64,
    /// Seconds before now the span ends.
    pub end: i64,
}

impl Span {
    /// The last `days` days.
    pub(crate) fn days(days: i64) -> Self {
        Self {
            start: days * 86_400,
            end: 0,
        }
    }
}

/// An SQL interval of `secs` seconds, in days when it is whole days (the
/// fixed windows' clause is unchanged).
/// The instant `secs` seconds before `now`, as a SQL timestamp literal
/// (UTC, to the microsecond).
pub(crate) fn before(now: chrono::DateTime<Utc>, secs: i64) -> String {
    let t = now - Duration::seconds(secs);
    format!(
        "CAST('{}' AS TIMESTAMP)",
        t.format("%Y-%m-%dT%H:%M:%S%.6fZ")
    )
}
