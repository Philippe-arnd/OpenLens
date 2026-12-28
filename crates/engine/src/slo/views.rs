//! The uptime views of the status pages and the Uptime page (D-199),
//! computed once here, with the definitions of D-145: a check stands for
//! [`PROBE_SECS`], down time is the measured part of a *down* incident,
//! and planned maintenance is neither up nor down.

use chrono::{DateTime, Datelike, Months, Utc};
use openlens_meta::Meta;
use openlens_meta::uptime_history::PROBE_SECS;
use serde::Serialize;

use super::{DAY, Data, Span, clip, day_start, storage, total};
use crate::commands::status_page::PublicDay;
use crate::commands::{Error, uptime};

/// Slots of [`last_day`].
pub const SLOTS: i64 = 96;
/// Length of a slot, in seconds (15 minutes).
pub const SLOT_SECS: i64 = DAY / SLOTS;
/// Time without a check that is only a late or missed probe. Beyond it
/// the time counts as not measured, and nothing is drawn over it.
const LATE_SECS: i64 = 2 * PROBE_SECS;

/// One slot of the last 24 hours.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Slot {
    /// Start (Unix seconds); it lasts [`SLOT_SECS`].
    pub at: i64,
    /// `down` (any down time), else `maintenance` (any planned
    /// maintenance), else `up`, or `none` (not measured).
    pub state: &'static str,
    /// Seconds down.
    pub down_seconds: i64,
    /// Seconds with no check, planned maintenance left out.
    pub unmeasured_seconds: i64,
}

/// The last 24 hours of `env` in [`SLOTS`] slots, oldest first. They cover
/// the window of the 24-hour availability to the second: the down time of
/// the slots adds up to its down time.
///
/// # Errors
/// An odd environment name, or the store.
pub fn last_day(
    meta: &Meta,
    project: &str,
    env: &str,
    now: DateTime<Utc>,
) -> Result<Vec<Slot>, Error> {
    uptime::valid_env(env)?;
    let to = now.timestamp();
    let from = to - DAY;
    let (measured, down, maintenance) =
        Data::load(meta, project, env, from, to)?.raw_spans(from, to);
    Ok((0..SLOTS)
        .map(|k| {
            let at = from + k * SLOT_SECS;
            let part = |v: &[Span]| total(&clip(v, at, at + SLOT_SECS));
            let (down_seconds, planned) = (part(&down), part(&maintenance));
            let unmeasured_seconds = SLOT_SECS - planned - part(&measured);
            Slot {
                at,
                state: if down_seconds > 0 {
                    "down"
                } else if planned > 0 {
                    "maintenance"
                } else if unmeasured_seconds <= LATE_SECS {
                    "up"
                } else {
                    "none"
                },
                down_seconds,
                unmeasured_seconds,
            }
        })
        .collect())
}

/// The periods of [`response_times`], the default first.
pub const RANGES: [&str; 4] = ["24h", "7d", "30d", "90d"];

/// The period asked for; the default when there is none of that name.
#[must_use]
pub fn range(asked: Option<&str>) -> &'static str {
    RANGES
        .into_iter()
        .find(|r| Some(*r) == asked)
        .unwrap_or(RANGES[0])
}

/// The response times of one step of a period.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResponsePoint {
    /// The middle of the step (Unix seconds).
    pub at: i64,
    /// Median, ms.
    pub p50_ms: i64,
    /// 95th percentile, ms.
    pub p95_ms: i64,
    /// Measured without a gap since the point before: only then may a
    /// line join them.
    pub joined: bool,
}

/// Response times over one period, as measured from this server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResponseTimes {
    /// One of [`RANGES`].
    pub range: &'static str,
    /// Start (Unix seconds).
    pub from: i64,
    /// End (Unix seconds).
    pub to: i64,
    /// Length of a step, in seconds.
    pub step_seconds: i64,
    /// The steps with an answer, oldest first.
    pub points: Vec<ResponsePoint>,
}

/// The response times of `env` over `period` (#1154), planned maintenance
/// left out: 24 hours and 7 days from the raw checks, 30 and 90 days from
/// the stored days.
///
/// # Errors
/// An odd environment name, or the store.
pub fn response_times(
    meta: &Meta,
    project: &str,
    env: &str,
    period: &str,
    now: DateTime<Utc>,
) -> Result<ResponseTimes, Error> {
    uptime::valid_env(env)?;
    let to = now.timestamp();
    let period = range(Some(period));
    let raw = |days: i64, step: i64| -> Result<ResponseTimes, Error> {
        let from = to - days * DAY;
        let checks = meta.checks_in(project, env, from).map_err(storage)?;
        let windows = meta
            .maintenance_windows(project, from, to)
            .map_err(storage)?;
        let answers: Vec<(i64, i64)> = crate::maintenance::counted(&checks, &windows, env)
            .into_iter()
            .filter(|c| c.0 < to)
            .filter_map(|c| c.3.map(|ms| (c.0, ms)))
            .collect();
        Ok(ResponseTimes {
            range: period,
            from,
            to,
            step_seconds: step,
            points: raw_points(&answers, from, step),
        })
    };
    match period {
        "24h" => raw(1, SLOT_SECS),
        "7d" => raw(7, 2 * 3600),
        "30d" => day_points(meta, project, env, period, 30, now),
        _ => day_points(meta, project, env, period, 90, now),
    }
}

/// One point per step with an answer, from `(at, ms)` pairs in order.
fn raw_points(answers: &[(i64, i64)], from: i64, step: i64) -> Vec<ResponsePoint> {
    let nth = |at: i64| (at - from) / step;
    let mut out = Vec::new();
    // Where the step before starts in `answers`.
    let mut before: Option<usize> = None;
    let mut start = 0;
    for part in answers.chunk_by(|a, b| nth(a.0) == nth(b.0)) {
        let end = start + part.len();
        let mut ms: Vec<i64> = part.iter().map(|a| a.1).collect();
        ms.sort_unstable();
        let at_rank = |q: usize| ms[(ms.len() * q).div_ceil(100).saturating_sub(1)];
        out.push(ResponsePoint {
            at: from + nth(part[0].0) * step + step / 2,
            p50_ms: at_rank(50),
            p95_ms: at_rank(95),
            joined: before.is_some_and(|b| {
                answers[b..end]
                    .windows(2)
                    .all(|w| w[1].0 - w[0].0 <= LATE_SECS)
            }),
        });
        before = Some(start);
        start = end;
    }
    out
}

/// One point per stored day with an answer. A day keeps no gap of its own:
/// two days in a row are joined when each has an availability, so when
/// half of it at least was measured (D-145).
fn day_points(
    meta: &Meta,
    project: &str,
    env: &str,
    range: &'static str,
    n: u64,
    now: DateTime<Utc>,
) -> Result<ResponseTimes, Error> {
    let today = now.date_naive();
    let first = today
        .checked_sub_days(chrono::Days::new(n - 1))
        .unwrap_or(today);
    let days = uptime::days(meta, project, env, first, today, now)?.days;
    let from = day_start(first);
    let mut points = Vec::new();
    let mut whole_before = false;
    for (at, d) in (0i64..).map(|k| from + k * DAY + DAY / 2).zip(&days) {
        let times = d.stats.as_ref().and_then(|s| s.p50_ms.zip(s.p95_ms));
        let whole = times.is_some() && d.availability.is_some();
        if let Some((p50_ms, p95_ms)) = times {
            points.push(ResponsePoint {
                at,
                p50_ms,
                p95_ms,
                joined: whole && whole_before,
            });
        }
        whole_before = whole;
    }
    Ok(ResponseTimes {
        range,
        from,
        to: day_start(today) + DAY,
        step_seconds: DAY,
        points,
    })
}

/// Months of [`calendar`], this one included.
pub const MONTHS: u32 = 12;

/// One calendar month (UTC) of the calendar.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Month {
    /// `YYYY-MM`.
    pub month: String,
    /// Time up over time measured; `None` until half of the month so far
    /// is measured (D-145).
    pub availability: Option<f64>,
    /// Its days up to today, in the states of the 90 daily bars.
    pub days: Vec<PublicDay>,
}

/// The last [`MONTHS`] calendar months of `env`, day by day, oldest first
/// (#1155). A month's figure is the one of `uptime.report` over it; a day
/// without a check, also before the first one, is `none`.
///
/// # Errors
/// An odd environment name, or the store.
pub fn calendar(
    meta: &Meta,
    project: &str,
    env: &str,
    now: DateTime<Utc>,
) -> Result<Vec<Month>, Error> {
    uptime::valid_env(env)?;
    let today = now.date_naive();
    let first = today
        .with_day(1)
        .and_then(|d| d.checked_sub_months(Months::new(MONTHS - 1)))
        .unwrap_or(today);
    let days = uptime::days(meta, project, env, first, today, now)?.days;
    let mut from = day_start(first);
    let data = Data::load(meta, project, env, from, now.timestamp())?;
    let mut out = Vec::new();
    for days in days.chunk_by(|a, b| a.day.get(..7) == b.day.get(..7)) {
        let end = from + DAY * i64::try_from(days.len()).unwrap_or(0);
        let (figure, _) = data.figure("month", from, end.min(now.timestamp()));
        out.push(Month {
            month: days[0].day.get(..7).unwrap_or_default().to_owned(),
            availability: figure.availability,
            days: days.iter().map(PublicDay::of).collect(),
        });
        from = end;
    }
    Ok(out)
}
