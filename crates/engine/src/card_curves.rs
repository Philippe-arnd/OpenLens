//! The curve of one card of Next actions (#1321): one value a day over the
//! last [`DAYS`] closed days, and over as many before them.
//!
//! It reads the daily tables only, never the events (D-384): opening a card
//! costs the same whatever the size of the app. A day that these tables do
//! not hold, or that was rolled up with another feature map when the value
//! depends on it, is a gap and not a zero. Days are UTC days, as those of the
//! tables.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Duration, NaiveDate, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;
use serde_json::Value;

use crate::{Filters, Result, USER, board_people, board_sessions, goals, lit, text};

/// The days of the curve; as many before them are its comparison.
pub const DAYS: i64 = 28;

/// What a curve draws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Drawn {
    /// The users a day of the feature with this key.
    Feature(String),
    /// A KPI ([`goals::KPIS`]) a day.
    Kpi(String),
}

/// One day of a curve.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Point {
    /// The day, `YYYY-MM-DD`, in UTC.
    pub day: String,
    /// Its value; none when the day was not measured.
    pub value: Option<f64>,
}

/// The curve of a card.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CardCurve {
    /// What a point is.
    pub label: String,
    /// The values are shares (0 to 1).
    pub share: bool,
    /// The last [`DAYS`] closed days, oldest first.
    pub days: Vec<Point>,
    /// The [`DAYS`] days before them, oldest first.
    pub previous: Vec<Point>,
}

/// How the days of a curve are read.
struct Plan {
    /// A row a day: `date` and `value`.
    sql: String,
    /// The days measured, for a count: one without a row is then a zero. None
    /// for a share, which has no value on a day without a row.
    counted: Option<Vec<NaiveDate>>,
}

/// The curve of `what` for `project` at `now`, in production: none for a KPI
/// that the daily tables do not hold, and when no day has a value.
///
/// # Errors
/// A failed query.
pub async fn read(
    q: &QueryEngine,
    project: &str,
    map: Option<(&FeatureMap, i64)>,
    what: &Drawn,
    now: DateTime<Utc>,
) -> Result<Option<CardCurve>> {
    let f = Filters::default();
    let q = &q.with_params(&f.params()?);
    let last = openlens_query::last_closed(now);
    let first = last - Duration::days(2 * DAYS - 1);
    let Some(plan) = plan(q, project, map, what, (first, last), now).await? else {
        return Ok(None);
    };
    let values: BTreeMap<String, f64> = q
        .sql(project, &plan.sql)
        .await?
        .rows
        .iter()
        .filter_map(|r| Some((text(r, "date")?, r.get("value").and_then(Value::as_f64)?)))
        .collect();
    let counted: Option<BTreeSet<NaiveDate>> = plan.counted.map(|d| d.into_iter().collect());
    let mut days: Vec<Point> = first
        .iter_days()
        .take_while(|d| *d <= last)
        .map(|d| {
            let day = d.format("%Y-%m-%d").to_string();
            let value = values.get(&day).copied();
            Point {
                value: match &counted {
                    Some(c) if c.contains(&d) => Some(value.unwrap_or(0.0)),
                    Some(_) => None,
                    None => value,
                },
                day,
            }
        })
        .collect();
    if days.iter().all(|p| p.value.is_none()) {
        return Ok(None);
    }
    let current = days.split_off(days.len() / 2);
    let (label, share) = match what {
        Drawn::Feature(key) => {
            let name = map
                .and_then(|(m, _)| m.features.iter().find(|f| f.key == *key))
                .map_or(key.as_str(), |f| f.name.as_str());
            (format!("People who used {name}, per day"), false)
        }
        Drawn::Kpi(k) => {
            let (label, _, share) = goals::kpi_info(k);
            (label, share)
        }
    };
    Ok(Some(CardCurve {
        label,
        share,
        days: current,
        previous: days,
    }))
}

async fn plan(
    q: &QueryEngine,
    project: &str,
    map: Option<(&FeatureMap, i64)>,
    what: &Drawn,
    (first, last): (NaiveDate, NaiveDate),
    now: DateTime<Utc>,
) -> Result<Option<Plan>> {
    let back = (now.date_naive() - first).num_days() + 1;
    let version = map.map(|(_, v)| v);
    let w = format!(
        "date >= '{first}' AND date <= '{last}' AND environment = $env \
         AND NOT is_internal(person)"
    );
    let users = |only: &str| {
        format!(
            "SELECT date, count(DISTINCT distinct_id) AS value FROM \
             (SELECT person AS distinct_id, date FROM person_day WHERE {w}{only}) AS people \
             WHERE {USER} GROUP BY date"
        )
    };
    // A session that crosses midnight counts on the day it started.
    let sessions = |of: &str| {
        format!(
            "SELECT date, avg(CASE WHEN {of} THEN 1.0 ELSE 0.0 END) AS value FROM \
             (SELECT session_id, min(date) AS date, sum(errors) AS errors, \
              sum(interactions) AS n FROM session_day WHERE {w} GROUP BY session_id) AS s \
             GROUP BY date"
        )
    };
    let kpi = match what {
        Drawn::Feature(key) => {
            let of = "person_day";
            let days = board_people::rolled_days_back(q, project, of, version, now, back).await?;
            return Ok(Some(Plan {
                sql: users(&format!(" AND feature = {}", lit(key)?)),
                counted: Some(days),
            }));
        }
        Drawn::Kpi(k) => k.as_str(),
    };
    Ok(match kpi {
        "dau" => Some(Plan {
            sql: users(""),
            // Who was there does not depend on the map.
            counted: Some(
                board_people::days_of_any_map(q, project, now, back)
                    .await?
                    .0,
            ),
        }),
        "error_rate" => Some(Plan {
            sql: sessions("errors > 0"),
            counted: None,
        }),
        "bounce_rate" => Some(Plan {
            sql: sessions("n <= 1"),
            counted: None,
        }),
        "task_completion" => {
            let Some((declared, _)) = board_sessions::success_features(map.map(|(m, _)| m), None)?
            else {
                return Ok(None);
            };
            let of = "session_feature_day";
            let days = board_people::rolled_days_back(q, project, of, version, now, back).await?;
            if days.is_empty() {
                return Ok(None);
            }
            let list: Vec<String> = days.iter().map(|d| format!("'{d}'")).collect();
            Some(Plan {
                sql: format!(
                    "SELECT date, avg(CASE WHEN ok > 0 THEN 1.0 ELSE 0.0 END) AS value FROM \
                     (SELECT session_id, feature, min(date) AS date, sum(successes) AS ok \
                      FROM session_feature_day WHERE {w} AND date IN ({}) AND {declared} \
                      GROUP BY session_id, feature) AS t GROUP BY date",
                    list.join(", ")
                ),
                counted: None,
            })
        }
        _ => None,
    })
}
