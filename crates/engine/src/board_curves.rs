//! The board's daily curves (#1059): the outcome tiles' sparklines, the
//! Trends card and the 14-day curve of the most used features.
//!
//! One point per day of the reader's zone (D-017), over the window and
//! the same length before it (D-161, D-060): the window's last day and
//! the `2 × days − 1` days before it, every day present (a quiet day is
//! zeros, not a gap in the list). The reads are the board's own (D-040,
//! D-047): the sessions block's per-session rows, the people rows, and the
//! `$vital` rows of the Speed tile, grouped by day instead of summed. A
//! window longer than [`MAX_DAYS`] draws no curve: a point a day would no
//! longer read, and the board says so.

use chrono::{DateTime, NaiveDate, Utc};

use super::*;

/// The longest window drawn as daily curves, in days.
pub const MAX_DAYS: i64 = 31;

/// One day of the curves. A count of nothing is zero; a rate of nothing
/// is none.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct CurveDay {
    /// The day, `YYYY-MM-DD`, in the reader's zone.
    pub day: String,
    /// Identified people active that day.
    pub users: i64,
    /// Sessions that started that day.
    pub sessions: i64,
    /// Of those, sessions with at least one error.
    pub errored: i64,
    /// The value number of those sessions (D-165).
    pub value: TaskValue,
    /// Largest paint at p75 that day, ms; none without a measurement.
    pub lcp_p75: Option<f64>,
}

impl CurveDay {
    /// The share of the day's sessions with an error; none without one.
    #[must_use]
    pub fn error_rate(&self) -> Option<f64> {
        (self.sessions > 0).then(|| self.errored as f64 / self.sessions as f64)
    }
}

/// A feature's users per day, and over the period before the window.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FeatureCurve {
    /// The feature's key.
    pub key: String,
    /// Distinct users per day, one per day of [`Curves::series`].
    pub daily: Vec<i64>,
    /// Distinct users over the same length before the window; none
    /// without a window to compare with (the fixed windows).
    pub before: Option<i64>,
}

/// The board's daily curves.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Curves {
    /// The window's length in days: the last `days` points of `series`
    /// are the window, the `days` before them its comparison.
    pub days: usize,
    /// `2 × days` days, oldest first.
    pub series: Vec<CurveDay>,
    /// The most used features' curves (at most [`FEATURES`]).
    pub features: Vec<FeatureCurve>,
}

impl Curves {
    /// The window's days.
    #[must_use]
    pub fn current(&self) -> &[CurveDay] {
        self.series
            .get(self.series.len().saturating_sub(self.days)..)
            .unwrap_or_default()
    }

    /// The days before the window, as many as the window's.
    #[must_use]
    pub fn previous(&self) -> &[CurveDay] {
        let n = self.series.len().saturating_sub(self.days);
        self.series.get(..n).unwrap_or_default()
    }
}

/// How many features carry a curve: the board's "What people use most".
pub const FEATURES: usize = 5;

/// What the curves read: the board's own reads.
pub(crate) struct Reads<'a> {
    /// The board's event source.
    pub src: &'a str,
    /// Who counts as a person (identified when anyone is).
    pub ident: &'a str,
    /// The board's people rows.
    pub people: &'a board_people::People<'a>,
    /// The board's sessions rows.
    pub sessions: &'a board_sessions::SessionRows<'a>,
    /// The board's clock.
    pub now: DateTime<Utc>,
}

/// The days drawn and the spans read: the window and the one before
/// (`win`), else the last 14 days as two weeks. None for a window longer
/// than [`MAX_DAYS`].
pub(crate) struct Plan {
    days: Vec<NaiveDate>,
    both: Span,
    previous: Option<Span>,
}

impl Plan {
    /// The plan of `win` (`current`, `previous`, length in days) at `now`
    /// in the zone `tz`.
    pub(crate) fn of(
        win: Option<(Span, Span, i64)>,
        tz: &str,
        now: DateTime<Utc>,
    ) -> Result<Option<Self>> {
        let (both, previous, n) = match win {
            Some((c, p, n)) => (
                Span {
                    start: p.start,
                    end: c.end,
                },
                Some(p),
                n,
            ),
            None => (Span::days(14), None, 7),
        };
        if !(1..=MAX_DAYS).contains(&n) {
            return Ok(None);
        }
        let zone = tz
            .parse::<chrono_tz::Tz>()
            .map_err(|_| EngineError::InvalidFilter("timezone"))?;
        let last = (now - Duration::seconds(both.end))
            .with_timezone(&zone)
            .date_naive();
        let Some(first) = last.checked_sub_signed(Duration::days(2 * n - 1)) else {
            return Ok(None);
        };
        let days = first.iter_days().take_while(|d| *d <= last).collect();
        Ok(Some(Self {
            days,
            both,
            previous,
        }))
    }

    /// Whether the rollups' UTC days are the reader's days over the plan.
    fn utc(&self, tz: &str, now: DateTime<Utc>) -> bool {
        board_people::utc_days(
            tz,
            (now - Duration::seconds(self.both.start)).date_naive(),
            now.date_naive(),
        )
    }

    /// Each day's row of `rows` (by its `date` column), in the plan's order.
    fn by_day<'r>(&self, rows: &'r [Map<String, Value>]) -> Vec<Option<&'r Map<String, Value>>> {
        self.days
            .iter()
            .map(|d| {
                let key = d.format("%Y-%m-%d").to_string();
                rows.iter()
                    .find(|r| text(r, "date").as_deref() == Some(key.as_str()))
            })
            .collect()
    }
}

/// The daily curves of the sessions, people and largest paint over the
/// plan's days, the features left for [`features`].
pub(crate) async fn read(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    r: &Reads<'_>,
    plan: Option<&Plan>,
    kept: bool,
) -> Result<Option<Curves>> {
    let Some(plan) = plan.filter(|_| !kept) else {
        return Ok(None);
    };
    let w = f.clause_span(plan.both, r.now)?;
    let day = f.day()?;
    let sessions_sql = r.sessions.daily_sql(f, plan.both)?;
    let users_sql = if plan.utc(&f.tz, r.now) {
        format!(
            "SELECT day AS date, count(DISTINCT distinct_id) AS n FROM {} WHERE {} GROUP BY 1",
            r.people.rows_in(f, plan.both)?,
            r.ident
        )
    } else {
        format!(
            "SELECT {day} AS date, count(DISTINCT distinct_id) AS n FROM {} WHERE {w} AND {} GROUP BY 1",
            r.src, r.ident
        )
    };
    let lcp_sql = format!(
        "SELECT {day} AS date, approx_percentile_cont(vital_value, 0.75) AS p75 FROM {} \
         WHERE {w} AND event = '$vital' AND vital_name = 'LCP' AND vital_value IS NOT NULL \
         AND {} GROUP BY 1",
        r.src,
        vitals::waited()
    );
    let (sessions, users, lcp) = futures::try_join!(
        q.sql(project, &sessions_sql),
        q.sql(project, &users_sql),
        q.sql(project, &lcp_sql),
    )?;
    let (s, u, l) = (
        plan.by_day(&sessions.rows),
        plan.by_day(&users.rows),
        plan.by_day(&lcp.rows),
    );
    let series = plan
        .days
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let s = s.get(i).copied().flatten();
            let n = s.map_or(0, |r| int(r, "sessions"));
            CurveDay {
                day: d.format("%Y-%m-%d").to_string(),
                users: u.get(i).copied().flatten().map_or(0, |r| int(r, "n")),
                sessions: n,
                errored: s.map_or(0, |r| int(r, "errored")),
                value: s.map_or_else(TaskValue::default, |r| board::value_of(r, n)),
                lcp_p75: l
                    .get(i)
                    .copied()
                    .flatten()
                    .and_then(|r| r.get("p75").and_then(Value::as_f64)),
            }
        })
        .collect();
    Ok(Some(Curves {
        days: plan.days.len() / 2,
        series,
        features: Vec::new(),
    }))
}

/// The daily users of the features `keys` over the plan's days, and their
/// users over the period before the window.
pub(crate) async fn features(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    r: &Reads<'_>,
    plan: Option<&Plan>,
    keys: &[String],
) -> Result<Vec<FeatureCurve>> {
    let Some(plan) = plan.filter(|_| !keys.is_empty()) else {
        return Ok(Vec::new());
    };
    let list = keys
        .iter()
        .map(|k| lit(k))
        .collect::<Result<Vec<_>>>()?
        .join(", ");
    let daily_sql = if plan.utc(&f.tz, r.now) {
        format!(
            "SELECT feature AS key, day AS date, count(DISTINCT distinct_id) AS n FROM {} \
             WHERE feature IN ({list}) GROUP BY 1, 2",
            r.people.rows_in(f, plan.both)?
        )
    } else {
        format!(
            "SELECT feature AS key, {} AS date, count(DISTINCT distinct_id) AS n FROM {} \
             WHERE {} AND feature IN ({list}) GROUP BY 1, 2",
            f.day()?,
            r.src,
            f.clause_span(plan.both, r.now)?
        )
    };
    let before_sql = plan
        .previous
        .map(|p| -> Result<String> {
            Ok(format!(
                "SELECT feature AS key, count(DISTINCT distinct_id) AS n FROM {} \
                 WHERE feature IN ({list}) GROUP BY 1",
                r.people.rows_in(f, p)?
            ))
        })
        .transpose()?;
    let before = async {
        match &before_sql {
            Some(sql) => q.sql(project, sql).await.map(Some),
            None => Ok(None),
        }
    };
    let (daily, before) = futures::try_join!(q.sql(project, &daily_sql), before)?;
    Ok(keys
        .iter()
        .map(|k| {
            let mine: Vec<Map<String, Value>> = daily
                .rows
                .iter()
                .filter(|row| text(row, "key").as_deref() == Some(k.as_str()))
                .cloned()
                .collect();
            FeatureCurve {
                key: k.clone(),
                daily: plan
                    .by_day(&mine)
                    .iter()
                    .map(|row| row.map_or(0, |row| int(row, "n")))
                    .collect(),
                before: before.as_ref().map(|b| {
                    b.rows
                        .iter()
                        .find(|row| text(row, "key").as_deref() == Some(k.as_str()))
                        .map_or(0, |row| int(row, "n"))
                }),
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn last_day(win: Option<(Span, Span, i64)>, tz: &str, now: &str) -> Option<String> {
        let plan = Plan::of(win, tz, at(now)).unwrap()?;
        plan.days.last().map(ToString::to_string)
    }

    #[test]
    fn the_curves_cover_the_window_and_as_many_days_before_ending_on_its_last_day() {
        let before = Span {
            start: 14 * 86_400,
            end: 7 * 86_400,
        };
        let week = Some((Span::days(7), before, 7));
        let plan = Plan::of(week, "UTC", at("2026-12-22T10:00:00Z"))
            .unwrap()
            .unwrap();
        assert_eq!(plan.days.len(), 14);
        assert_eq!(
            last_day(week, "UTC", "2026-12-22T10:00:00Z").as_deref(),
            Some("2026-12-22")
        );
        // East of UTC, the reader's day has already turned.
        assert_eq!(
            last_day(week, "Asia/Tokyo", "2026-12-22T23:30:00Z").as_deref(),
            Some("2026-12-23")
        );
        // A window too long for a point a day draws nothing; the fixed
        // windows draw two weeks.
        let long = Span {
            start: 120 * 86_400,
            end: 60 * 86_400,
        };
        assert!(
            last_day(
                Some((Span::days(60), long, 60)),
                "UTC",
                "2026-12-22T10:00:00Z"
            )
            .is_none()
        );
        let fixed = Plan::of(None, "UTC", at("2026-12-22T10:00:00Z")).unwrap();
        assert_eq!(fixed.map(|p| p.days.len()), Some(14));
    }
}
