//! One measure a day (#1435): 28 whole days of UTC that end yesterday, and
//! the 28 before them, with the releases that went out. The numbers are
//! those of the board's daily curves ([`crate::board_curves`]), from the same
//! rows: a day that is over comes from its daily tables, and a measure reads
//! only the tables it needs.

use chrono::{DateTime, Timelike, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::board_curves::{self, Plan};
use crate::{
    EngineError, Filters, Long, ReleaseMarker, Result, Span, TaskValue, USER, board_people,
    board_rows, board_sessions, board_window, int, lookups, population, source,
};

/// The days of a trend, and of what it is compared with.
pub const DAYS: i64 = 28;

/// What a trend counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Measure {
    /// The users of the app.
    People,
    /// The sessions.
    Sessions,
    /// The share of the sessions with an error.
    Errors,
    /// The value number (D-165): the share of the tasks started that were
    /// finished, or of the sessions with a task when the map says of no task
    /// when it is finished.
    Finished,
    /// The users of a feature, by its current key.
    Feature(String),
}

/// A measure over a whole period.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Total {
    /// The value: a count, or a share from 0 to 1. None for a share of
    /// nothing.
    pub value: Option<f64>,
    /// What a share is taken of: sessions, or tasks started. None for a
    /// count.
    pub of: Option<i64>,
}

impl Total {
    fn share(part: i64, of: i64) -> Self {
        Self {
            value: share(part, of),
            of: Some(of),
        }
    }
}

/// One day of a trend.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct TrendDay {
    /// The day (UTC, `YYYY-MM-DD`).
    pub day: String,
    /// The value: a count, or a share from 0 to 1. None for a share of
    /// nothing.
    pub value: Option<f64>,
}

/// One measure, a day at a time.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct DailyTrend {
    /// The values are shares.
    pub share: bool,
    /// For [`Measure::Finished`]: the share of the tasks started, rather than
    /// of the sessions.
    pub completion: bool,
    /// People over the period are those of an average day (D-322).
    pub a_day: bool,
    /// The last [`DAYS`] whole days, oldest first.
    pub days: Vec<TrendDay>,
    /// As many days before them, oldest first.
    pub earlier: Vec<TrendDay>,
    /// The whole of `days`: each person once.
    pub now: Total,
    /// The whole of `earlier`.
    pub before: Total,
    /// The releases that went out over both, oldest first. None when they
    /// could not be read.
    pub releases: Option<Vec<ReleaseMarker>>,
}

impl DailyTrend {
    /// The first day with something to count: before it, nothing was
    /// measured or nobody came. None without one.
    #[must_use]
    pub fn first(&self) -> Option<&str> {
        self.earlier
            .iter()
            .chain(&self.days)
            .find(|d| d.value.is_some_and(|v| self.share || v > 0.0))
            .map(|d| d.day.as_str())
    }
}

/// The [`DAYS`] whole days of UTC that end at the last midnight.
pub(crate) fn span(now: DateTime<Utc>) -> Span {
    let end = i64::from(now.num_seconds_from_midnight());
    Span {
        start: end + DAYS * 86_400,
        end,
    }
}

fn share(part: i64, of: i64) -> Option<f64> {
    (of > 0).then_some(part as f64 / of as f64)
}

/// `measure` of `project` for the filters `f`, at `now`.
///
/// # Errors
/// A failed query, or a filter that is not acceptable. Releases that cannot
/// be read are said, and fail nothing.
pub async fn read(
    q: &QueryEngine,
    project: &str,
    map: Option<(&FeatureMap, i64)>,
    measure: &Measure,
    f: &Filters,
    now: DateTime<Utc>,
) -> Result<DailyTrend> {
    // The span is in whole seconds: with a part of one, the first day would
    // start after midnight, and be read from its events.
    let now = DateTime::from_timestamp(now.timestamp(), 0).unwrap_or(now);
    let f = Filters {
        tz: "UTC".into(),
        ..f.clone()
    };
    let plan =
        Plan::of(Some((span(now), DAYS)), &f.tz, now)?.ok_or(EngineError::InvalidFilter("days"))?;
    let long = Long::of(q, project, &f, map.map(|(_, v)| v)).await;
    let (points, releases) = futures::join!(
        points(q, project, map, measure, &f, &plan, now),
        long.releases(&f.environment, &f.tz),
    );
    let mut out = points?;
    out.releases = releases.ok().map(|t| {
        let all = t.releases(&[], &[]).releases;
        board_window::markers(&all, &f.environment, &f.tz, plan.both, now)
    });
    Ok(out)
}

async fn points(
    q: &QueryEngine,
    project: &str,
    map: Option<(&FeatureMap, i64)>,
    measure: &Measure,
    f: &Filters,
    plan: &Plan,
    now: DateTime<Utc>,
) -> Result<DailyTrend> {
    let q = &q.with_params(&f.params()?);
    let (m, version) = (map.map(|(m, _)| m), map.map(|(_, v)| v));
    let src = source(m);
    let role = m.map_or_else(|| "role".to_owned(), |m| lookups(m).0);
    let rolled =
        |table| board_people::rolled_days_back(q, project, table, version, now, 2 * DAYS + 2);
    match measure {
        Measure::People | Measure::Feature(_) => {
            let people = board_people::People {
                src: &src,
                role,
                task: "feature IS NOT NULL",
                rolled: rolled("person_day").await?,
                now,
            };
            let daily = q.daily(project).await?;
            let (each, current, previous) = if let Measure::Feature(key) = measure {
                let keys = std::slice::from_ref(key);
                let read = board_curves::features(q, project, f, &people, Some(plan), keys).await?;
                let c = read.into_iter().next().unwrap_or_default();
                (c.daily, c.now, c.before)
            } else {
                let over = |span: Span| -> Result<String> {
                    Ok(format!(
                        "SELECT {} AS n FROM {} WHERE {USER}",
                        population::people_days("day"),
                        people.rows_in(f, span)?
                    ))
                };
                let (each, current, previous) = (
                    board_curves::users_sql(&people, f, plan.both)?,
                    over(plan.current)?,
                    over(plan.previous)?,
                );
                let (each, current, previous) = futures::try_join!(
                    q.sql(project, &each),
                    q.sql(project, &current),
                    q.sql(project, &previous),
                )?;
                let n = |rows: &[Map<String, Value>]| rows.first().map_or(0, |r| int(r, "n"));
                let each = plan.by_day(&each.rows);
                (
                    each.iter().map(|r| r.map_or(0, |r| int(r, "n"))).collect(),
                    plan.current.mean(daily, n(&current.rows)),
                    plan.previous.mean(daily, n(&previous.rows)),
                )
            };
            let count = |n: i64| Total {
                value: Some(n as f64),
                of: None,
            };
            let mut out = halves(plan, each.into_iter().map(|n| Some(n as f64)));
            (out.now, out.before) = (count(current), count(previous));
            out.a_day = daily.on();
            Ok(out)
        }
        Measure::Sessions | Measure::Errors | Measure::Finished => {
            // Only the tasks need the features of a session.
            let tasks = if *measure == Measure::Finished {
                board_sessions::success_features(m, None)?
            } else {
                None
            };
            let with_features = async {
                if tasks.is_some() {
                    rolled("session_feature_day").await
                } else {
                    Ok(Vec::new())
                }
            };
            let days = futures::try_join!(rolled("session_day"), with_features)?;
            let sessions = board_sessions::SessionRows::of(&src, role, tasks.as_ref(), days, now);
            let sql = sessions.daily_sql(f, plan.both)?;
            let read = q.sql(project, &sql).await?;
            let rows = plan.by_day(&read.rows);
            Ok(of_sessions(plan, measure, tasks.is_some(), &rows))
        }
    }
}

/// The trend of a measure of the sessions, from a row a day.
fn of_sessions(
    plan: &Plan,
    measure: &Measure,
    completion: bool,
    rows: &[Option<&Map<String, Value>>],
) -> DailyTrend {
    // What is counted that day, and of how many.
    let day = |r: &Option<&Map<String, Value>>| match (measure, r) {
        (_, None) => (0, 0),
        (Measure::Finished, Some(r)) => {
            let v: TaskValue = board_rows::value_of(r);
            (v.completed, v.started)
        }
        (Measure::Errors, Some(r)) => (int(r, "errored"), int(r, "sessions")),
        (_, Some(r)) => (int(r, "sessions"), 0),
    };
    let each: Vec<(i64, i64)> = rows.iter().map(day).collect();
    let shares = *measure != Measure::Sessions;
    let total = |half: &[(i64, i64)]| {
        let (part, of) = half
            .iter()
            .fold((0, 0), |(a, b), (part, of)| (a + part, b + of));
        if shares {
            Total::share(part, of)
        } else {
            Total {
                value: Some(part as f64),
                of: None,
            }
        }
    };
    let (earlier, days) = each.split_at(each.len() / 2);
    let value = |(part, of): &(i64, i64)| {
        if shares {
            share(*part, *of)
        } else {
            Some(*part as f64)
        }
    };
    let mut out = halves(plan, each.iter().map(value));
    (out.now, out.before) = (total(days), total(earlier));
    (out.share, out.completion) = (shares, completion);
    out
}

/// The days of `plan` with their `values`, in two halves.
fn halves(plan: &Plan, values: impl Iterator<Item = Option<f64>>) -> DailyTrend {
    let mut earlier: Vec<TrendDay> = plan
        .days
        .iter()
        .zip(values)
        .map(|(day, value)| TrendDay {
            day: day.to_string(),
            value,
        })
        .collect();
    let days = earlier.split_off(earlier.len() / 2);
    DailyTrend {
        days,
        earlier,
        ..DailyTrend::default()
    }
}
