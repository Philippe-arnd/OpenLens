//! `evidence.chart` (#1096, D-244): a measure period by period, the limits
//! of its normal variation learnt from a baseline the caller chooses, the
//! points outside them, the runs and trends asked for, and the false
//! alarms those rules cost. Never a verdict (D-200).

use std::collections::BTreeMap;

use chrono::{Duration, NaiveDate, NaiveTime, Utc};
use openlens_query::Daily;
use serde::Serialize;

use super::{Days, Measure, OLDEST_DAYS, Scope, per_day, since, today, units};
use crate::control_chart::{
    FalseAlarms, Fit, Kind, MIN_BASELINE, Rules, Sample, Stretch, false_alarms, fit, runs, trends,
};
use crate::{EngineError, Result, float, text};

/// The longest period, in days.
pub const MAX_PERIOD_DAYS: i64 = 28;
/// The most periods on a chart, baseline included.
pub const MAX_PERIODS: i64 = 120;
/// Periods of a baseline when the caller names none and they are kept.
pub const BASELINE: i64 = 12;
/// Periods watched when the caller names no first day.
pub const WATCHED: i64 = 4;

/// What a chart is drawn on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Series {
    /// A share: a p′ chart.
    Share(Measure),
    /// The users active in each period: an individuals chart.
    ActiveUsers,
}

impl Series {
    /// The key of [`Series::ActiveUsers`].
    pub const ACTIVE_USERS: &'static str = "active_users";

    /// The series of `key`.
    #[must_use]
    pub fn of(key: &str) -> Option<Self> {
        if key == Self::ACTIVE_USERS {
            return Some(Self::ActiveUsers);
        }
        Measure::of(key).map(Self::Share)
    }

    fn describe(self) -> (&'static str, &'static str, bool) {
        match self {
            Self::Share(m) => (m.key(), m.label(), m.up()),
            Self::ActiveUsers => (Self::ACTIVE_USERS, "users active in the period", true),
        }
    }
}

/// What the caller asks.
#[derive(Debug, Clone, Copy)]
pub struct Request {
    /// What is charted.
    pub series: Series,
    /// Days in a period.
    pub period_days: i64,
    /// First day watched: a change's, for example.
    pub from: Option<NaiveDate>,
    /// Last day read.
    pub to: Option<NaiveDate>,
    /// Periods of the baseline.
    pub baseline: Option<i64>,
    /// The rules.
    pub rules: Rules,
}

/// The position of the period holding `day`. Periods are counted from a
/// Monday, so the same day is in the same period at every read and a week
/// starts on Monday.
fn position(day: NaiveDate, period: i64) -> i64 {
    (day - monday()).num_days().div_euclid(period)
}

/// Monday 5 January 1970.
fn monday() -> NaiveDate {
    NaiveDate::default() + Duration::days(4)
}

/// The days of the period at `at`.
fn days(at: i64, period: i64) -> Days {
    let from = monday() + Duration::days(at * period);
    Days {
        from,
        to: from + Duration::days(period - 1),
    }
}

/// The positions of the first period of the baseline, the first watched
/// and the last. Only whole periods, ended before today; the one that
/// holds `from` is left out when it started before it (pure).
///
/// # Errors
/// Why the periods asked for cannot be charted.
pub fn plan(r: &Request, today: NaiveDate) -> std::result::Result<(i64, i64, i64), &'static str> {
    let period = r.period_days;
    if !(1..=MAX_PERIOD_DAYS).contains(&period) {
        return Err("`period_days` is 1 to 28");
    }
    let yesterday = today - Duration::days(1);
    let to = r.to.unwrap_or(yesterday).min(yesterday);
    let last = position(to + Duration::days(1), period) - 1;
    let oldest = position(today - Duration::days(OLDEST_DAYS + 1), period) + 1;
    let first = match r.from {
        Some(d) => position(d - Duration::days(1), period) + 1,
        None => last - WATCHED + 1,
    };
    if first > last {
        return Err("no whole period has ended since `from` yet");
    }
    let room = first - oldest;
    let baseline = r.baseline.unwrap_or(BASELINE.min(room));
    if baseline < MIN_BASELINE as i64 {
        return Err("a baseline needs 4 periods");
    }
    if baseline > room {
        return Err("the baseline is older than the events kept: shorten it or the period");
    }
    if last - first + 1 + baseline > MAX_PERIODS {
        return Err("a chart holds 120 periods at most");
    }
    Ok((first - baseline, first, last))
}

/// One period of the chart.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Point {
    /// Its days.
    #[serde(flatten)]
    pub days: Days,
    /// The share, or the number.
    pub value: f64,
    /// Units behind a share.
    pub of: Option<i64>,
    /// Part of the baseline.
    pub baseline: bool,
    /// Its lower limit; none without limits.
    pub low: Option<f64>,
    /// Its upper limit.
    pub high: Option<f64>,
    /// Outside its limits.
    pub outside: bool,
}

/// Periods in a row that make a run or a trend.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    /// From the first day of the first to the last day of the last.
    #[serde(flatten)]
    pub days: Days,
    /// How many periods.
    pub periods: usize,
    /// `above` or `below` the centre for a run, `rising` or `falling` for
    /// a trend.
    pub side: &'static str,
}

/// The chart.
#[derive(Debug, Clone, Serialize)]
pub struct Chart {
    /// Project id.
    pub project: String,
    /// Environment.
    pub environment: String,
    /// The measure's key.
    pub measure: &'static str,
    /// What it counts, in words.
    pub label: &'static str,
    /// Whether higher is better.
    pub higher_is_better: bool,
    /// The feature, when asked.
    pub feature: Option<String>,
    /// Which chart it is.
    pub chart: Kind,
    /// Days in a period.
    pub period_days: i64,
    /// The rules looked for.
    pub rules: Rules,
    /// Periods with data in the baseline.
    pub baseline_periods: usize,
    /// The baseline's centre; none without limits.
    pub centre: Option<f64>,
    /// For a share, how many times wider than chance the periods vary; for
    /// a number, its standard deviation.
    pub variation: Option<f64>,
    /// Why there are no limits.
    pub why: Option<&'static str>,
    /// Every period with data, oldest first.
    pub points: Vec<Point>,
    /// Watched periods outside their limits.
    pub outside: usize,
    /// Runs on one side of the centre, among the periods watched.
    pub runs: Vec<Row>,
    /// Trends, among the periods watched.
    pub trends: Vec<Row>,
    /// The chance that these rules show something on a steady app.
    pub false_alarms: Option<FalseAlarms>,
}

/// One period's data: its position, its value and its units.
type Period = (i64, Sample);

/// Draw the chart of `data`, oldest first, whose periods from `first` on
/// are watched (pure).
#[must_use]
pub fn draw(s: &Scope<'_>, r: &Request, data: &[Period], first: i64) -> Chart {
    let (measure, label, higher_is_better) = r.series.describe();
    let kind = match r.series {
        Series::Share(_) => Kind::PPrime,
        Series::ActiveUsers => Kind::Individuals,
    };
    let split = data.partition_point(|(at, _)| *at < first);
    let samples: Vec<Sample> = data.iter().map(|(_, x)| *x).collect();
    let (before, after) = samples.split_at(split);
    let learnt: Option<Fit> = fit(kind, before);
    let points: Vec<Point> = data
        .iter()
        .enumerate()
        .map(|(i, (at, x))| {
            let limits = learnt.map(|f| f.limits(x, r.rules.sigmas));
            Point {
                days: days(*at, r.period_days),
                value: x.value,
                of: (kind == Kind::PPrime).then_some(x.n as i64),
                baseline: i < split,
                low: limits.map(|l| l.0),
                high: limits.map(|l| l.1),
                outside: limits.is_some_and(|(low, high)| x.value < low || x.value > high),
            }
        })
        .collect();
    let rows = |found: Vec<Stretch>, up: &'static str, down: &'static str| -> Vec<Row> {
        found
            .iter()
            .filter_map(|x| {
                let (a, b) = (points.get(split + x.first)?, points.get(split + x.last)?);
                Some(Row {
                    days: Days {
                        from: a.days.from,
                        to: b.days.to,
                    },
                    periods: x.last - x.first + 1,
                    side: if x.up { up } else { down },
                })
            })
            .collect()
    };
    let off = learnt.map(|f| f.distances(after)).unwrap_or_default();
    Chart {
        project: s.project.to_owned(),
        environment: s.f.environment.clone(),
        measure,
        label,
        higher_is_better,
        feature: s.feature.map(str::to_owned),
        chart: kind,
        period_days: r.period_days,
        rules: r.rules,
        baseline_periods: split,
        centre: learnt.map(|f| f.centre),
        variation: learnt.map(|f| f.sigma),
        why: match learnt {
            Some(_) => None,
            None if split < MIN_BASELINE => Some("the baseline has fewer than 4 periods with data"),
            None => Some("nothing varied in the baseline, so it has no normal variation"),
        },
        outside: points.iter().filter(|p| !p.baseline && p.outside).count(),
        runs: rows(runs(&off, r.rules.run), "above", "below"),
        trends: rows(trends(after, r.rules.trend), "rising", "falling"),
        false_alarms: learnt
            .filter(|_| !after.is_empty())
            .map(|f| false_alarms(&f, before, after, r.rules)),
        points,
    }
}

/// The users active in each period of `period` days since `from`; with
/// anonymous users, the average of its days (`daily`, D-322).
async fn active_users(
    s: &Scope<'_>,
    from: NaiveDate,
    period: i64,
    daily: Daily,
) -> Result<BTreeMap<i64, f64>> {
    let own = match s.feature {
        Some(k) => format!(" AND feature = {}", crate::lit(k)?),
        None => String::new(),
    };
    let sql = format!(
        "SELECT substr(CAST(date_bin(INTERVAL '{period} days', CAST(d AS TIMESTAMP), \
         TIMESTAMP '{}T00:00:00') AS VARCHAR), 1, 10) AS wk, \
         count(DISTINCT on_day(distinct_id, d)) AS n \
         FROM (SELECT {day} AS d, distinct_id FROM {src} WHERE {w} AND {user}{own}) x \
         WHERE d >= '{from}' GROUP BY 1 LIMIT 1000",
        monday(),
        day = s.f.day()?,
        src = crate::source(s.map),
        w = since(s.f, from)?,
        user = crate::USER,
    );
    let q = s.q.with_params(&s.f.params()?);
    let now = Utc::now().naive_utc();
    let average = |at: i64, n: f64| {
        let days = days(at, period);
        let ago = |d: NaiveDate| (now - d.and_time(NaiveTime::MIN)).num_seconds();
        n / daily.days(ago(days.from), ago(days.to + Duration::days(1))) as f64
    };
    Ok(q.sql(s.project, &sql)
        .await?
        .rows
        .iter()
        .filter_map(|r| {
            let d = NaiveDate::parse_from_str(&text(r, "wk")?, "%Y-%m-%d").ok()?;
            let at = position(d, period);
            Some((at, average(at, float(r, "n"))))
        })
        .collect())
}

/// Read the chart `r` of the scope `s`: one query.
///
/// # Errors
/// When the periods cannot be charted, or the events cannot be read.
pub async fn read(s: &Scope<'_>, r: &Request) -> Result<Chart> {
    // The days of people are those of UTC with anonymous users.
    let (daily, f) = match r.series {
        Series::ActiveUsers => {
            let daily = s.q.daily(s.project).await?;
            (daily, s.f.on_days_of(daily))
        }
        Series::Share(_) => (Daily::default(), s.f.clone()),
    };
    let s = &Scope { f: &f, ..*s };
    let (start, first, last) = plan(r, today(s.f)).map_err(EngineError::InvalidFilter)?;
    let from = days(start, r.period_days).from;
    let data: Vec<Period> = match r.series {
        Series::Share(measure) => {
            let s = Scope { measure, ..*s };
            let units = units(&s, from, "false", None)?;
            let q = s.q.with_params(&s.f.params()?);
            let mut per: BTreeMap<i64, (f64, f64)> = BTreeMap::new();
            for d in per_day(&q, s.project, &units, "0").await? {
                let e = per.entry(position(d.day, r.period_days)).or_default();
                e.0 += d.k;
                e.1 += d.n;
            }
            per.into_iter()
                .filter(|(at, (_, n))| (start..=last).contains(at) && *n > 0.0)
                .map(|(at, (k, n))| (at, Sample { value: k / n, n }))
                .collect()
        }
        Series::ActiveUsers => {
            let per = active_users(s, from, r.period_days, daily).await?;
            // The app's first period may have started late: it counts only
            // when the app was there before the chart.
            let seen = per.keys().next().copied().unwrap_or(last + 1);
            let seen = if seen > start { seen + 1 } else { start };
            (seen..=last)
                .map(|at| {
                    let value = per.get(&at).copied().unwrap_or(0.0);
                    (at, Sample { value, n: 1.0 })
                })
                .collect()
        }
    };
    let mut chart = draw(s, r, &data, first);
    if daily.on() {
        chart.label = "users active on an average day of the period";
    }
    Ok(chart)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn ask(period_days: i64) -> Request {
        Request {
            series: Series::ActiveUsers,
            period_days,
            from: None,
            to: None,
            baseline: None,
            rules: Rules::default(),
        }
    }

    #[test]
    fn periods_are_whole_start_on_mondays_and_do_not_move_between_reads() {
        // 2026-12-28 is a Monday.
        let (start, first, last) = plan(&ask(7), d("2026-12-28")).unwrap();
        assert_eq!(days(last, 7).to, d("2026-12-27"));
        assert_eq!(days(first, 7).from, d("2026-11-30"));
        assert_eq!((first - start, last - first + 1), (BASELINE, WATCHED));
        // Six days later, the week under way is still left out.
        assert_eq!(
            plan(&ask(7), d("2027-01-03")).unwrap(),
            (start, first, last)
        );
        // A change on a Wednesday: its own week holds both, left out.
        let since = Request {
            from: Some(d("2026-12-09")),
            ..ask(7)
        };
        let (_, first, _) = plan(&since, d("2026-12-28")).unwrap();
        assert_eq!(days(first, 7).from, d("2026-12-14"));
        let monday = Request {
            from: Some(d("2026-12-07")),
            ..ask(7)
        };
        let (_, first, _) = plan(&monday, d("2026-12-28")).unwrap();
        assert_eq!(days(first, 7).from, d("2026-12-07"));
    }

    #[test]
    fn what_cannot_be_charted_is_refused() {
        let now = d("2026-12-28");
        let ok = |r: Request| plan(&r, now).is_ok();
        assert!(ok(ask(28)), "the baseline shrinks to what is kept");
        assert!(!ok(ask(0)) && !ok(ask(29)));
        let base = |n| Request {
            baseline: Some(n),
            ..ask(7)
        };
        assert!(ok(base(4)) && !ok(base(3)) && !ok(base(80)));
        let from = |s: &str| Request {
            from: Some(d(s)),
            ..ask(7)
        };
        assert!(!ok(from("2026-12-26")), "no whole week since");
        assert!(!ok(from("2025-01-01")), "no room for a baseline");
        let daily = Request {
            from: Some(d("2026-06-01")),
            ..ask(1)
        };
        assert!(!ok(daily), "too many points");
    }
}
