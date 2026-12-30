//! Performance (D-374): the share of the visits where every page showed
//! fast, answered fast and stayed still, by the public Web Vitals limits
//! ([`VITALS_GUIDE`]).
//!
//! - A visit is **good** when no measure it sent is over the good limit of
//!   its vital: one slow page is enough for a visit not to be. A browser does
//!   not send every measure, so one good measure alone makes a good visit.
//! - A visit that sent no measure is **not counted**: the share comes with
//!   how many visits it is of.
//! - A visit over midnight counts once in the window, with the worst of its
//!   days, and on each of its days in the daily values.
//!
//! It counts visits, while the p75 of the Pages page counts page loads: the
//! two move apart when a few people load many pages.
//!
//! A closed day comes from its `session_day` rows, which hold the worst value
//! of each vital per session, and the other days from their `$vital` events,
//! grouped the same way ([`openlens_query::visit_vitals_sql`]). The limits
//! are applied here, so a change of the public limits needs no new table.

use chrono::{DateTime, NaiveDate, Utc};
use openlens_query::{VISIT_VITALS, visit_vitals_sql};

use super::*;
use crate::goals::ReleasePoint;
use crate::vitals::VITALS_GUIDE;

/// The visits of a span that sent a measure, and those that did well.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Visits {
    /// Visits that sent at least one measure.
    pub visits: i64,
    /// Of them, those with no measure over its good limit.
    pub good: i64,
    /// `good` ÷ `visits`; none without a visit, never 0%.
    pub share: Option<f64>,
    /// The 95% range of `share`.
    pub share_range: Option<ranges::Range>,
}

impl Visits {
    /// `good` visits out of `visits`.
    #[must_use]
    pub fn of(good: i64, visits: i64) -> Self {
        Self {
            visits,
            good,
            share: (visits > 0).then_some(good as f64 / visits as f64),
            share_range: ranges::Range::of(good, visits),
        }
    }
}

/// One vital over the window's visits.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VitalVisits {
    /// LCP, INP or CLS.
    pub name: &'static str,
    /// The visits that sent it, and those whose worst value is good.
    #[serde(flatten)]
    pub visits: Visits,
    /// The p75 of the worst value of each visit: a visit counts once,
    /// however many pages it opened.
    pub p75: Option<f64>,
}

/// One day of the reader's zone.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct PerformanceDay {
    /// The day, `YYYY-MM-DD`.
    pub day: String,
    /// The visits of that day: no share on a day without a measure.
    #[serde(flatten)]
    pub visits: Visits,
}

/// Performance over the board's window (else the last 7 days).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Performance {
    /// The visits of the window.
    #[serde(flatten)]
    pub now: Visits,
    /// Those of the same length before; none when they sent no measure, or
    /// when a day of them has no value any more: it was counted before these
    /// values were kept, and its events are gone.
    pub before: Option<Visits>,
    /// Each vital on its own.
    pub vitals: Vec<VitalVisits>,
    /// The days of the board's curves, oldest first: the window's and as many
    /// before it. Empty for a window longer than a month.
    pub daily: Vec<PerformanceDay>,
}

/// Whether a visit did well, in SQL, from its worst values (the columns of
/// [`VISIT_VITALS`]): what Home and the pages of a feature share. For rows
/// that hold at least one value ([`MEASURED`]).
pub(crate) fn good_sql() -> String {
    VISIT_VITALS
        .iter()
        .filter_map(|(name, column)| Some((column, vitals_guide(name)?.good)))
        .map(|(column, good)| format!("coalesce({column} <= {good}, true)"))
        .collect::<Vec<_>>()
        .join(" AND ")
}

/// Whether a visit sent a measure, in SQL, from its worst values.
pub(crate) const MEASURED: &str = "coalesce(lcp, inp, cls) IS NOT NULL";

/// The worst values of rows put together, for a `GROUP BY` of the visit.
pub(crate) fn worst_sql() -> String {
    VISIT_VITALS
        .map(|(_, column)| format!("max({column}) AS {column}"))
        .join(", ")
}

/// What Performance reads.
pub(crate) struct Reads<'a> {
    /// The board's event source.
    pub src: &'a str,
    /// The canonical role of `session_day`'s raw `role`.
    pub role: &'a str,
    /// How many days back the board reads.
    pub back: i64,
    /// The board's clock.
    pub now: DateTime<Utc>,
}

impl Reads<'_> {
    /// One row per visit and UTC day over `span`: `session_id`, `day`,
    /// `events` (its measures), `first_ts`, `last_ts` and its worst values.
    /// The days of `rolled` entirely inside the span come from `session_day`.
    fn rows(&self, f: &Filters, span: Span, rolled: &[NaiveDate]) -> Result<String> {
        self.rows_by("", f, span, rolled)
    }

    /// [`Self::rows`] with the column `by` first, which ends with a comma:
    /// then one row for each of its values too.
    fn rows_by(&self, by: &str, f: &Filters, span: Span, rolled: &[NaiveDate]) -> Result<String> {
        let (skip, closed) = board_people::split_span(rolled, self.now, span, f, self.role);
        let worst = VISIT_VITALS.map(|(_, column)| column).join(", ");
        let mut rows = format!(
            "SELECT {by}session_id, day, vitals AS events, first_ts, last_ts, {worst} FROM \
             (SELECT {by}session_id, date AS day, min(timestamp) AS first_ts, \
              max(timestamp) AS last_ts, {} FROM {} WHERE {}{skip} AND event = '$vital' \
              AND session_id IS NOT NULL GROUP BY {by}session_id, date) AS e WHERE {MEASURED}",
            visit_vitals_sql(),
            self.src,
            f.clause_span(span, self.now)?,
        );
        if let Some(w) = closed {
            rows.push_str(&format!(
                " UNION ALL SELECT {by}session_id, date AS day, vitals AS events, first_ts, last_ts, \
                 {worst} FROM session_day WHERE {w} AND {MEASURED}"
            ));
        }
        Ok(rows)
    }

    /// The visits of `span`, all together: one row.
    fn span_sql(&self, f: &Filters, span: Span, rolled: &[NaiveDate]) -> Result<String> {
        let each: String = VITALS_GUIDE
            .iter()
            .filter_map(|g| {
                let (_, c) = VISIT_VITALS.iter().find(|(name, _)| *name == g.name)?;
                Some(format!(
                    ", count({c}) AS {c}_visits, \
                     sum(CASE WHEN {c} <= {good} THEN 1 ELSE 0 END) AS {c}_good, \
                     approx_percentile_cont({c}, 0.75) AS {c}_p75",
                    good = g.good
                ))
            })
            .collect();
        Ok(format!(
            "SELECT count(*) AS visits, sum(CASE WHEN {good} THEN 1 ELSE 0 END) AS good{each} \
             FROM (SELECT session_id, {worst} FROM ({rows}) AS r GROUP BY session_id) AS v",
            good = good_sql(),
            worst = worst_sql(),
            rows = self.rows(f, span, rolled)?,
        ))
    }

    /// The visits of each of the `latest` releases over the days read, the
    /// newest first, by its first measure (`first`, in the reader's zone). A visit counts in each
    /// release it was in.
    fn releases_sql(&self, f: &Filters, latest: usize, rolled: &[NaiveDate]) -> Result<String> {
        Ok(format!(
            "SELECT release, CAST({first} AS VARCHAR) AS first, count(*) AS visits, \
             sum(CASE WHEN {good} THEN 1 ELSE 0 END) AS good \
             FROM (SELECT release, session_id, min(first_ts) AS first_ts, {worst} \
             FROM ({rows}) AS r WHERE release IS NOT NULL GROUP BY release, session_id) AS v \
             GROUP BY release ORDER BY min(first_ts) DESC, release LIMIT {latest}",
            good = good_sql(),
            worst = worst_sql(),
            rows = self.rows_by("release, ", f, Span::days(self.back), rolled)?,
            first = f.local("min(first_ts)")?,
        ))
    }

    /// The visits of each day of the reader's zone over `span`.
    fn daily_sql(&self, f: &Filters, span: Span, rolled: &[NaiveDate]) -> Result<String> {
        let ago = |secs| (self.now - Duration::seconds(secs)).date_naive();
        let columns = VISIT_VITALS.map(|(_, column)| column).join(", ");
        let days = board_people::on_local_days(
            f,
            (ago(span.start), ago(span.end)),
            &format!("session_id, {columns}"),
            &self.rows(f, span, rolled)?,
        )?;
        Ok(format!(
            "SELECT day AS date, count(*) AS visits, \
             sum(CASE WHEN {good} THEN 1 ELSE 0 END) AS good \
             FROM (SELECT session_id, day, {worst} FROM {days} GROUP BY session_id, day) AS v \
             GROUP BY day",
            good = good_sql(),
            worst = worst_sql(),
        ))
    }
}

/// The visits of a row that counts them.
pub(crate) fn visits_of(r: &Map<String, Value>) -> Visits {
    Visits::of(int(r, "good"), int(r, "visits"))
}

/// The UTC days `span` has a part of. A span that ends at midnight has none
/// of the day that starts then.
fn days_of(now: DateTime<Utc>, span: Span) -> std::ops::RangeInclusive<NaiveDate> {
    let day = |secs| (now - Duration::seconds(secs)).date_naive();
    day(span.start)..=day(span.end + 1)
}

/// The closed days read from `session_day`, and those that are unknown. The
/// feature map plays no part in these values: a day rolled up with any
/// version counts.
async fn days(
    q: &QueryEngine,
    project: &str,
    r: &Reads<'_>,
) -> Result<(Vec<NaiveDate>, Vec<NaiveDate>)> {
    board_people::days_with(q, project, r.now, r.back, ("session_day", "vitals")).await
}

/// The visits of `span` alone, as [`read`] counts them (D-388).
pub(crate) async fn over(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    r: &Reads<'_>,
    span: Span,
) -> Result<Visits> {
    let (rolled, _) = days(q, project, r).await?;
    let rows = q.sql(project, &r.span_sql(f, span, &rolled)?).await?.rows;
    Ok(rows.first().map(visits_of).unwrap_or_default())
}

/// The share of good visits in each of the `latest` releases, with the day of
/// its first measure, oldest first (D-388).
pub(crate) async fn of_releases(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    r: &Reads<'_>,
    latest: usize,
) -> Result<Vec<ReleasePoint>> {
    let (rolled, _) = days(q, project, r).await?;
    let rows = q.sql(project, &r.releases_sql(f, latest, &rolled)?).await?;
    let point = |r: &Map<String, Value>| {
        let day = text(r, "first")?;
        Some(ReleasePoint {
            release: text(r, "release")?,
            day: day.get(..10).unwrap_or(&day).to_owned(),
            value: visits_of(r).share?,
        })
    };
    Ok(rows.rows.iter().rev().filter_map(point).collect())
}

/// Performance over `current`, against `previous`, with the days of `plan`.
/// None when no visit of either sent a measure.
pub(crate) async fn read(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    r: &Reads<'_>,
    (current, previous): (Span, Span),
    plan: Option<&board_curves::Plan>,
) -> Result<Option<Performance>> {
    // The days with neither value nor event are unknown.
    let (rolled, unknown) = days(q, project, r).await?;
    let now_sql = r.span_sql(f, current, &rolled)?;
    let before_sql = r.span_sql(f, previous, &rolled)?;
    let daily_sql = plan.map(|p| r.daily_sql(f, p.both, &rolled)).transpose()?;
    let daily = async {
        match &daily_sql {
            Some(sql) => q.sql(project, sql).await.map(|r| r.rows),
            None => Ok(Vec::new()),
        }
    };
    let (now, before, daily) =
        futures::try_join!(q.sql(project, &now_sql), q.sql(project, &before_sql), daily)?;
    let empty = Map::new();
    let row = now.rows.first().unwrap_or(&empty);
    let before = before.rows.first().map(visits_of).unwrap_or_default();
    let now = visits_of(row);
    if now.visits == 0 && before.visits == 0 {
        return Ok(None);
    }
    let before_days = days_of(r.now, previous);
    let covered = !unknown.iter().any(|d| before_days.contains(d));
    let vitals = VISIT_VITALS
        .iter()
        .map(|(name, c)| VitalVisits {
            name,
            visits: Visits::of(
                int(row, &format!("{c}_good")),
                int(row, &format!("{c}_visits")),
            ),
            p75: row.get(&format!("{c}_p75")).and_then(Value::as_f64),
        })
        .collect();
    let daily = plan.map_or_else(Vec::new, |p| {
        p.by_day(&daily)
            .iter()
            .zip(&p.days)
            .map(|(row, day)| PerformanceDay {
                day: day.format("%Y-%m-%d").to_string(),
                visits: row.map(visits_of).unwrap_or_default(),
            })
            .collect()
    });
    Ok(Some(Performance {
        now,
        before: Some(before).filter(|b| covered && b.visits > 0),
        vitals,
        daily,
    }))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// A day that cannot be read just after the period before says nothing
    /// against that period: a comparison was left out for it.
    #[test]
    fn a_span_that_ends_at_midnight_leaves_out_the_day_that_starts_then() {
        let day = |d: &str| d.parse::<NaiveDate>().unwrap();
        let at = |t: &str| t.parse::<DateTime<Utc>>().unwrap();
        let midnight = Span {
            start: 15 * 86_400,
            end: 8 * 86_400,
        };
        let days = days_of(at("2026-12-30T00:00:00Z"), midnight);
        assert_eq!(days, day("2026-12-15")..=day("2026-12-21"));
        // One that ends during a day has a part of it.
        let days = days_of(at("2026-12-30T10:00:00Z"), midnight);
        assert_eq!(days, day("2026-12-15")..=day("2026-12-22"));
    }
}
