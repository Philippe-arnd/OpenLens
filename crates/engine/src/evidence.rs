//! What the data allow to say, for an agent that concludes itself (D-200):
//! a comparison readable at any time (#1095, D-243), a control chart
//! (#1096, D-244), and what the traffic can teach (#1100, D-245).
//!
//! A [`Measure`] is a share: *k* of *n* units, each unit tied to one
//! person. Only sums leave the queries, never a person's id.

use chrono::{Duration, NaiveDate, Utc};
use openlens_event::names::MOOD;
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::{Deserialize, Serialize};

use crate::clusters::Sums;
use crate::{EngineError, Filters, Result, float, text};

pub mod budget;
pub mod chart;
pub mod compare;

/// The longest side of a comparison, in days.
pub const MAX_DAYS: i64 = 90;
/// The oldest day read: events are kept 400 days (D-015).
pub const OLDEST_DAYS: i64 = 399;
/// A session is over after 30 minutes without an event: one still open may
/// not have finished its task yet, so it is not counted.
pub(crate) const SESSION_OVER_SECS: i64 = 30 * 60;

/// A share OpenLens can compare, chart and budget for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Measure {
    /// Sessions with an error.
    Errors,
    /// Tasks completed: one task per session and feature with a success
    /// event (D-165).
    TaskCompletion,
    /// *Not great* answers to the mood check (D-177).
    NotGreat,
    /// Page loads whose LCP is over the *good* limit.
    Lcp,
    /// Interactions whose INP is over the *good* limit.
    Inp,
    /// Pages whose CLS is over the *good* limit.
    Cls,
}

impl Measure {
    /// Every measure.
    pub const ALL: [Self; 6] = [
        Self::Errors,
        Self::TaskCompletion,
        Self::NotGreat,
        Self::Lcp,
        Self::Inp,
        Self::Cls,
    ];

    /// Its key, as a caller names it.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Errors => "errors",
            Self::TaskCompletion => "task_completion",
            Self::NotGreat => "not_great",
            Self::Lcp => "lcp",
            Self::Inp => "inp",
            Self::Cls => "cls",
        }
    }

    /// The measure of `key`.
    #[must_use]
    pub fn of(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.key() == key)
    }

    /// What it is, in words.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Errors => "sessions with an error",
            Self::TaskCompletion => "tasks completed",
            Self::NotGreat => "Not great answers",
            Self::Lcp => "page loads with an LCP over 2.5 s",
            Self::Inp => "visits with an INP over 200 ms",
            Self::Cls => "visits with a CLS over 0.1",
        }
    }

    /// Whether a higher share is better.
    #[must_use]
    pub fn up(self) -> bool {
        self == Self::TaskCompletion
    }

    /// The Web Vital it reads.
    fn vital(self) -> Option<&'static str> {
        match self {
            Self::Lcp => Some("LCP"),
            Self::Inp => Some("INP"),
            Self::Cls => Some("CLS"),
            Self::Errors | Self::TaskCompletion | Self::NotGreat => None,
        }
    }
}

/// What a read is about: a project's measure, for a feature or all.
#[derive(Clone, Copy)]
pub struct Scope<'a> {
    /// The queries.
    pub q: &'a QueryEngine,
    /// Project id.
    pub project: &'a str,
    /// Its feature map.
    pub map: Option<&'a FeatureMap>,
    /// Environment and time zone.
    pub f: &'a Filters,
    /// The measure.
    pub measure: Measure,
    /// A feature's key.
    pub feature: Option<&'a str>,
}

/// The days of a window, both included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Days {
    /// First day.
    pub from: NaiveDate,
    /// Last day.
    pub to: NaiveDate,
}

impl Days {
    /// How many days.
    #[must_use]
    pub fn count(&self) -> i64 {
        (self.to - self.from).num_days() + 1
    }

    /// The SQL test that the day `d` is one of them. The dates are ours,
    /// written from [`NaiveDate`].
    pub(crate) fn holds(&self, d: &str) -> String {
        format!("{d} BETWEEN '{}' AND '{}'", self.from, self.to)
    }
}

/// Today where the reader is.
pub(crate) fn today(f: &Filters) -> NaiveDate {
    crate::replay_rate::local_today(&f.tz)
}

/// The WHERE clause of the days since `from`, with a margin of a day: the
/// callers keep the exact local days themselves.
pub(crate) fn since(f: &Filters, from: NaiveDate) -> Result<String> {
    f.clause((today(f) - from).num_days() + 2)
}

/// Rows `uid`, `d` (its first local day), `mark` (1 when `mark` held for
/// one of its events), `k` and `n`: one per unit of the scope's measure
/// since `from`. `skip` is a feature left out of task completion (the one
/// a retirement flag hides, D-176).
pub(crate) fn units(
    s: &Scope<'_>,
    from: NaiveDate,
    mark: &str,
    skip: Option<&str>,
) -> Result<String> {
    let src = crate::source(s.map);
    let (w, day) = (since(s.f, from)?, s.f.day()?);
    let own = match s.feature {
        Some(k) => format!(" AND feature = {}", crate::lit(k)?),
        None => String::new(),
    };
    let not_server = crate::NOT_SERVER;
    let mark = format!("CASE WHEN {mark} THEN 1 ELSE 0 END");
    let over = format!(
        "HAVING max(timestamp) < {}",
        crate::before(Utc::now(), SESSION_OVER_SECS)
    );
    if let Some(name) = s.measure.vital() {
        let good = crate::vitals::vitals_guide(name).map_or(0.0, |g| g.good);
        return Ok(format!(
            "SELECT distinct_id AS uid, {day} AS d, {mark} AS mark, \
             CASE WHEN vital_value > {good} THEN 1 ELSE 0 END AS k, 1 AS n \
             FROM {src} WHERE {w} AND event = '$vital' AND vital_name = '{name}' \
             AND vital_value IS NOT NULL AND {not_server} AND {}{own}",
            crate::vitals::waited()
        ));
    }
    if s.measure == Measure::NotGreat {
        return Ok(format!(
            "SELECT uid, d, mark, CASE WHEN level = 1 THEN 1 ELSE 0 END AS k, 1 AS n FROM \
             (SELECT distinct_id AS uid, {day} AS d, {mark} AS mark, {level} AS level \
              FROM {src} WHERE {w} AND event = '{MOOD}' AND {not_server}{own}) m \
             WHERE level IS NOT NULL",
            level = crate::mood_score::level()
        ));
    }
    if s.measure == Measure::TaskCompletion {
        let (keys, task) = tasks(s, skip)?;
        return Ok(format!(
            "SELECT min(distinct_id) AS uid, min({day}) AS d, max({mark}) AS mark, \
             max(CASE WHEN {task} THEN 1 ELSE 0 END) AS k, 1 AS n \
             FROM {src} WHERE {w} AND session_id IS NOT NULL AND {not_server} \
             AND feature IN ({keys}) GROUP BY session_id, feature {over}"
        ));
    }
    Ok(format!(
        "SELECT min(distinct_id) AS uid, min({day}) AS d, max({mark}) AS mark, \
         CASE WHEN sum({errors}) > 0 THEN 1 ELSE 0 END AS k, 1 AS n \
         FROM {src} WHERE {w} AND session_id IS NOT NULL AND {not_server}{own} \
         GROUP BY session_id {over}",
        errors = crate::ERROR_COUNT
    ))
}

/// The features whose tasks count and the test of their success, as SQL
/// ([`crate::board_sessions::success_features`]).
fn tasks(s: &Scope<'_>, skip: Option<&str>) -> Result<(String, String)> {
    let none = EngineError::InvalidFilter("task_completion needs a success event in the map");
    let Some(key) = s.feature else {
        return crate::board_sessions::success_features(s.map, skip)?.ok_or(none);
    };
    let success = s
        .map
        .and_then(|m| m.features.iter().find(|x| x.key == key))
        .and_then(|x| x.success.as_deref())
        .ok_or(none)?;
    Ok((
        crate::lit(key)?,
        format!("event = {}", crate::lit(success)?),
    ))
}

/// The columns of [`Sums`], over one row `k`, `n` per person.
pub(crate) const SUMS: &str = "count(*) AS people, sum(k) AS sk, sum(n) AS sn, \
     sum(k * k) AS skk, sum(k * n) AS skn, sum(n * n) AS snn";

/// A row of [`SUMS`].
pub(crate) fn sums(r: &serde_json::Map<String, serde_json::Value>) -> Sums {
    Sums {
        people: float(r, "people"),
        k: float(r, "sk"),
        n: float(r, "sn"),
        kk: float(r, "skk"),
        kn: float(r, "skn"),
        nn: float(r, "snn"),
    }
}

/// `k` of `n` on one day of one side.
#[derive(Debug, Clone, PartialEq)]
pub struct DayCount {
    /// The side: 0 or 1.
    pub side: usize,
    /// The local day.
    pub day: NaiveDate,
    /// How many had it.
    pub k: f64,
    /// Out of how many.
    pub n: f64,
}

/// The units of `units`, per side (the SQL expression `side`, 0, 1 or
/// null) and day, oldest first.
pub(crate) async fn per_day(
    q: &QueryEngine,
    project: &str,
    units: &str,
    side: &str,
) -> Result<Vec<DayCount>> {
    let sql = format!(
        "SELECT side, d, sum(k) AS k, sum(n) AS n FROM \
         (SELECT {side} AS side, d, k, n FROM ({units}) u) s \
         WHERE side IS NOT NULL GROUP BY side, d ORDER BY d, side LIMIT 2000"
    );
    Ok(q.sql(project, &sql)
        .await?
        .rows
        .iter()
        .filter_map(|r| {
            Some(DayCount {
                side: usize::from(crate::int(r, "side") == 1),
                day: day_of(r, "d")?,
                k: float(r, "k"),
                n: float(r, "n"),
            })
        })
        .collect())
}

/// The day in column `k` of a row.
pub(crate) fn day_of(r: &serde_json::Map<String, serde_json::Value>, k: &str) -> Option<NaiveDate> {
    let d = text(r, k)?;
    NaiveDate::parse_from_str(d.get(..10).unwrap_or(&d), "%Y-%m-%d").ok()
}

/// The days `count` long that end on `to`.
pub(crate) fn ending(to: NaiveDate, count: i64) -> Days {
    Days {
        from: to - Duration::days(count - 1),
        to,
    }
}
