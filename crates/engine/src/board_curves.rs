//! The board's daily curves (#1059): the outcome tiles' sparklines, the
//! Trends card and the 14-day curve of the most used features.
//!
//! One point per whole day of the reader's zone (D-017), over the
//! window's length and as many days before it (D-161, D-060): the
//! window's last day (today, so far) and the `2 × days − 1` days before
//! it, every day present (a quiet day is zeros, not a gap in the list).
//! The curves read whole days, from midnight, not the window's rolling
//! hours: a day is never split between the two lines, so the curves and
//! each feature's change compare the same days, and the board says so.
//! The reads are the board's own (D-040, D-047): the sessions block's
//! per-session rows, the people rows, the `$vital` rows of the Speed
//! tile and the `$mood` answers of *How people feel* (#1118), grouped by
//! day instead of summed. A window longer than
//! [`MAX_DAYS`] draws no curve: a point a day would no longer read, and
//! the board says so.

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
    /// The mood check's answers that day (#1118): *Not great*, *Okay*,
    /// *Great*.
    pub mood: [i64; 3],
}

impl CurveDay {
    /// The share of the day's sessions with an error; none without one.
    #[must_use]
    pub fn error_rate(&self) -> Option<f64> {
        (self.sessions > 0).then_some(self.errored as f64 / self.sessions as f64)
    }

    /// The 95% range of [`Self::error_rate`] (#1097, D-240).
    #[must_use]
    pub fn error_range(&self) -> Option<ranges::Range> {
        ranges::Range::of(self.errored, self.sessions)
    }

    /// The day's net score, −100 to +100 (D-178); none with fewer than
    /// an answer that day.
    #[must_use]
    pub fn mood_net(&self) -> Option<f64> {
        let a = crate::mood_score::Answers {
            levels: self.mood,
            shown: 0,
        };
        a.net().map(|n| n.score)
    }
}

/// A feature's users per day, over the curves' last days and over the
/// days before them.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FeatureCurve {
    /// The feature's key.
    pub key: String,
    /// Distinct users per day, one per day of [`Curves::series`].
    pub daily: Vec<i64>,
    /// Distinct users over the curves' last `days` days ([`Curves::current`]).
    pub now: i64,
    /// Distinct users over the `days` days before them ([`Curves::previous`]).
    pub before: i64,
    /// The relative change between the two, with anonymous users only: both
    /// are then averages rounded to whole people, and it is made before that
    /// (D-322).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change: Option<f64>,
}

/// The board's daily curves.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Curves {
    /// The window's length in days: the last `days` points of `series`
    /// are the window, the `days` before them its comparison.
    pub days: usize,
    /// `2 × days` days, oldest first; `days` when nothing comes before them.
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
    /// The board's people rows.
    pub people: &'a board_people::People<'a>,
    /// The board's sessions rows.
    pub sessions: &'a board_sessions::SessionRows<'a>,
    /// The board's clock.
    pub now: DateTime<Utc>,
}

/// The days drawn and the spans read, from midnight to midnight in the
/// reader's zone: the window's length (else 7 days) ending on the
/// window's last day, and as many days before. None for a window longer
/// than [`MAX_DAYS`].
pub(crate) struct Plan {
    /// Every day drawn, oldest first.
    pub(crate) days: Vec<NaiveDate>,
    /// From the first of them to the end of the last.
    pub(crate) both: Span,
    /// The later half.
    pub(crate) current: Span,
    /// The earlier half.
    pub(crate) previous: Span,
    /// How many of `days` are the window's.
    window: usize,
}

impl Plan {
    /// The window's days alone, when there is nothing before them to
    /// compare with (D-373).
    pub(crate) fn alone(mut self) -> Self {
        let before = self.days.len().saturating_sub(self.window);
        self.days.drain(..before);
        self.both = self.current;
        self.previous = Span {
            start: self.current.start,
            end: self.current.start,
        };
        self
    }

    /// The plan of `win` (the window's span and its length in days) at
    /// `now` in the zone `tz`; the last 7 days without a window.
    pub(crate) fn of(
        win: Option<(Span, i64)>,
        tz: &str,
        now: DateTime<Utc>,
    ) -> Result<Option<Self>> {
        let (end, n) = win.map_or((0, 7), |(c, n)| (c.end, n));
        if !(1..=MAX_DAYS).contains(&n) {
            return Ok(None);
        }
        let zone = tz
            .parse::<chrono_tz::Tz>()
            .map_err(|_| EngineError::InvalidFilter("timezone"))?;
        // The window's last instant is in its last day (a range ends at
        // the midnight after it).
        let last = (now - Duration::seconds(end) - Duration::seconds(1))
            .with_timezone(&zone)
            .date_naive();
        let (Some(first), Some(mid), Some(next)) = (
            last.checked_sub_signed(Duration::days(2 * n - 1)),
            last.checked_sub_signed(Duration::days(n - 1)),
            last.succ_opt(),
        ) else {
            return Ok(None);
        };
        let ago = |d: NaiveDate| (now - board_range::start_of(zone, d)).num_seconds().max(0);
        let end = if end == 0 { 0 } else { ago(next) };
        let (start, middle) = (ago(first), ago(mid));
        Ok(Some(Self {
            days: first.iter_days().take_while(|d| *d <= last).collect(),
            both: Span { start, end },
            current: Span { start: middle, end },
            previous: Span { start, end: middle },
            window: usize::try_from(n).unwrap_or_default(),
        }))
    }

    /// Each day's row of `rows` (by its `date` column), in the plan's order.
    pub(crate) fn by_day<'r>(
        &self,
        rows: &'r [Map<String, Value>],
    ) -> Vec<Option<&'r Map<String, Value>>> {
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

/// The users of each day over `span`: `date` and `n`.
pub(crate) fn users_sql(
    people: &board_people::People<'_>,
    f: &Filters,
    span: Span,
) -> Result<String> {
    Ok(format!(
        "SELECT day AS date, count(DISTINCT distinct_id) AS n FROM {} WHERE {USER} GROUP BY 1",
        people.days_in(f, span, false)?
    ))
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
    let users_sql = users_sql(r.people, f, plan.both)?;
    let lcp_sql = format!(
        "SELECT {day} AS date, approx_percentile_cont(vital_value, 0.75) AS p75 FROM {} \
         WHERE {w} AND event = '$vital' AND vital_name = 'LCP' AND vital_value IS NOT NULL \
         AND {} GROUP BY 1",
        r.src,
        vitals::waited()
    );
    let mood_sql = crate::mood_score::daily_sql(r.src, &w, &day);
    let (sessions, users, lcp, mood) = futures::try_join!(
        q.sql(project, &sessions_sql),
        q.sql(project, &users_sql),
        q.sql(project, &lcp_sql),
        q.sql(project, &mood_sql),
    )?;
    let (s, u, l, m) = (
        plan.by_day(&sessions.rows),
        plan.by_day(&users.rows),
        plan.by_day(&lcp.rows),
        plan.by_day(&mood.rows),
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
                value: s.map_or_else(TaskValue::default, board_rows::value_of),
                lcp_p75: l
                    .get(i)
                    .copied()
                    .flatten()
                    .and_then(|r| r.get("p75").and_then(Value::as_f64)),
                mood: m
                    .get(i)
                    .copied()
                    .flatten()
                    .map_or([0; 3], |r| crate::mood_score::answers_of(r).levels),
            }
        })
        .collect();
    Ok(Some(Curves {
        days: plan.window,
        series,
        features: Vec::new(),
    }))
}

/// The daily users (identified, as the active users are, #1165) of the
/// features `keys` over the plan's days, and their users over the period
/// before the window.
pub(crate) async fn features(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    people: &board_people::People<'_>,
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
    let daily_sql = format!(
        "SELECT feature AS key, day AS date, count(DISTINCT distinct_id) AS n FROM {} \
         WHERE feature IN ({list}) AND {USER} GROUP BY 1, 2",
        people.days_in(f, plan.both, true)?
    );
    let users = |span: Span| -> Result<String> {
        Ok(format!(
            "SELECT feature AS key, {} AS n FROM {} \
             WHERE feature IN ({list}) AND {USER} GROUP BY 1",
            population::people_days("day"),
            people.rows_in(f, span)?
        ))
    };
    // Nothing to read when there is nothing before the window (D-373).
    let compared = plan.previous.start > plan.previous.end;
    let (now_sql, before_sql) = (users(plan.current)?, users(plan.previous)?);
    let before = async {
        if compared {
            q.sql(project, &before_sql).await.map(|r| r.rows)
        } else {
            Ok(Vec::new())
        }
    };
    let (daily, now, before) =
        futures::try_join!(q.sql(project, &daily_sql), q.sql(project, &now_sql), before)?;
    let of = |rows: &[Map<String, Value>], k: &str| {
        rows.iter()
            .find(|row| text(row, "key").as_deref() == Some(k))
            .map_or(0, |row| int(row, "n"))
    };
    // With anonymous users, each person of these counts once a day.
    let counted = q.daily(project).await?;
    Ok(keys
        .iter()
        .map(|k| {
            let (now, before) = (of(&now.rows, k), of(&before, k));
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
                now: plan.current.mean(counted, now),
                before: plan.previous.mean(counted, before),
                change: population::change(counted, (plan.current, now), (plan.previous, before)),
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

    #[test]
    fn the_curves_read_whole_days_ending_on_the_windows_last_day() {
        let now = at("2026-12-22T10:00:00Z");
        let week = Some((Span::days(7), 7));
        let plan = Plan::of(week, "UTC", now).unwrap().unwrap();
        assert_eq!(plan.days.len(), 14);
        assert_eq!(
            plan.days.last().map(ToString::to_string).as_deref(),
            Some("2026-12-22")
        );
        // From midnight 13 days ago, the window's days from midnight 6 days
        // ago: today's 10 hours and 6 whole days, no day split in two.
        assert_eq!(plan.both.start, 13 * 86_400 + 10 * 3_600);
        assert_eq!(plan.current.start, 6 * 86_400 + 10 * 3_600);
        assert_eq!(plan.previous.end, plan.current.start);
        assert_eq!((plan.both.end, plan.current.end), (0, 0));
        // East of UTC, the reader's day has already turned.
        let tokyo = Plan::of(week, "Asia/Tokyo", at("2026-12-22T23:30:00Z"))
            .unwrap()
            .unwrap();
        assert_eq!(
            tokyo.days.last().map(ToString::to_string).as_deref(),
            Some("2026-12-23")
        );
        // A range in the past ends at the midnight after its last day.
        let past = Span {
            start: 10 * 86_400 + 10 * 3_600,
            end: 3 * 86_400 + 10 * 3_600,
        };
        let range = Plan::of(Some((past, 7)), "UTC", now).unwrap().unwrap();
        assert_eq!(
            range.days.last().map(ToString::to_string).as_deref(),
            Some("2026-12-18")
        );
        assert_eq!(range.both.end, past.end);
        // A window too long for a point a day draws nothing; the fixed
        // windows draw two weeks.
        assert!(
            Plan::of(Some((Span::days(60), 60)), "UTC", now)
                .unwrap()
                .is_none()
        );
        let fixed = Plan::of(None, "UTC", now).unwrap();
        assert_eq!(fixed.map(|p| p.days.len()), Some(14));
    }
}
