//! Task durations and resurrected users (docs/kpis.md).

use std::collections::BTreeMap;

use chrono::Datelike;
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde_json::Value;

use crate::keylist::among;
use crate::ranges::Range;
use crate::{Filters, Result, Span, USER, int, lit, source_from, text};

/// Time to complete one feature's tasks, last 30 days.
#[derive(Debug, Clone, serde::Serialize)]
pub struct TaskTime {
    /// Feature key.
    pub feature: String,
    /// Median seconds from the first entry to the success event.
    pub median_secs: f64,
    /// 90th percentile, in seconds.
    pub p90_secs: f64,
    /// Completed tasks measured.
    pub tasks: i64,
}

/// The days [`task_times`] covers.
const DAYS: i64 = 30;

/// The longest a task lasts, in seconds: one that took more was abandoned,
/// and the success belongs to a later attempt.
const LONGEST: i64 = 30 * 60;

/// How many days of success events one query of [`task_times`] reads. It
/// holds them in memory, so a month of a large app's is read in parts: at
/// once, they took all the memory a small server has for its queries
/// (D-267).
const DAYS_AT_ONCE: i64 = 5;

/// Characters of features and success events one query of [`task_times`]
/// writes out: a query is at most 20,000 characters, and the rest of this
/// one takes a third of them.
const NAMES_AT_ONCE: usize = 9_000;

/// A task runs from the first use of a feature to its success event, at
/// most [`LONGEST`] apart. The last 30 days, for every declared feature with
/// a success event.
///
/// The durations are counted by the second, then added up: the median and
/// the 90th percentile are those of every task, not estimates.
pub(crate) async fn task_times(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    successes: &[(String, String)],
) -> Result<Vec<TaskTime>> {
    if successes.is_empty() {
        return Ok(Vec::new());
    }
    let q = &q.with_params(&f.params()?);
    let now = chrono::Utc::now();
    // Per feature, how many tasks took each number of seconds.
    let mut lasted: BTreeMap<String, BTreeMap<i64, i64>> = BTreeMap::new();
    let mut reads = Vec::new();
    for some in parts(successes) {
        for end in (0..DAYS).step_by(DAYS_AT_ONCE as usize) {
            let days = Span {
                start: (end + DAYS_AT_ONCE).min(DAYS) * 86_400,
                end: end * 86_400,
            };
            reads.push(tasks_sql(map, f, some, days, now)?);
        }
    }
    // One after the other: side by side, they would hold a month again.
    for sql in reads {
        for r in &q.sql(project, &sql).await?.rows {
            let Some(feature) = text(r, "feature") else {
                continue;
            };
            let tasks = lasted.entry(feature).or_default();
            let read = r.get("tasks").and_then(Value::as_array);
            for (secs, n) in read.into_iter().flatten().filter_map(secs_and_tasks) {
                *tasks.entry(secs).or_default() += n;
            }
        }
    }
    Ok(lasted
        .into_iter()
        .map(|(feature, tasks)| TaskTime {
            feature,
            median_secs: quantile(&tasks, 0.5),
            p90_secs: quantile(&tasks, 0.9),
            tasks: tasks.values().sum(),
        })
        .collect())
}

/// `successes` in parts whose names fit in one query: one part, but for a
/// large map. A feature is in one part, so its tasks are counted once.
fn parts(successes: &[(String, String)]) -> Vec<&[(String, String)]> {
    let mut out = Vec::new();
    let (mut from, mut size) = (0, 0);
    for (i, (feature, event)) in successes.iter().enumerate() {
        // `('feature', 'event'), `, a quote in the event written twice.
        let row = feature.len() + event.len() + event.matches('\'').count() + 10;
        if i > from && size + row > NAMES_AT_ONCE {
            out.push(&successes[from..i]);
            (from, size) = (i, 0);
        }
        size += row;
    }
    out.push(&successes[from..]);
    out
}

/// `90:12`, 12 tasks of 90 seconds, as [`tasks_sql`] writes it.
fn secs_and_tasks(v: &Value) -> Option<(i64, i64)> {
    let (secs, n) = v.as_str()?.split_once(':')?;
    Some((secs.parse().ok()?, n.parse().ok()?))
}

/// The tasks completed over `days`, one row per `feature`: `tasks` lists how
/// many took each number of seconds ([`secs_and_tasks`]). A row for each of
/// these numbers could go over the rows a query returns ([`crate::whole`]).
///
/// Resolving the feature of an event from the map is the costly part, so it
/// is done only for the events of a person near one of their successes
/// (#452, D-072): the half hour of the success, by the clock, or the one
/// before it. The exact condition comes last.
///
/// In each join, the small side is on the left, which DataFusion holds in
/// memory. It would swap them for the size it estimates, but it has none
/// for `half`, which comes out of an `unnest`. As an `EXISTS`, the first
/// join had two sides of the same estimated size, and held every event of
/// the month (D-267).
fn tasks_sql(
    map: Option<&FeatureMap>,
    f: &Filters,
    successes: &[(String, String)],
    days: Span,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<String> {
    let pairs = successes
        .iter()
        .map(|(k, s)| Ok(format!("({}, {})", lit(k)?, lit(s)?)))
        .collect::<Result<Vec<_>>>()?
        .join(", ");
    let success = among("event", successes.iter().map(|(_, s)| s.as_str()))?;
    // The uses before the first success of these days are read with them.
    let uses = Span {
        start: (days.start + LONGEST).min(DAYS * 86_400),
        ..days
    };
    // The role a filter names is the map's, resolved further down.
    let any_role = Filters {
        role: None,
        ..f.clone()
    };
    let half_hour =
        |ts: &str| format!("CAST(floor(date_part('epoch', {ts}) / {LONGEST}) AS BIGINT)");
    Ok(format!(
        "WITH m AS (SELECT column1 AS feature, column2 AS success FROM (VALUES {pairs})), \
         won AS (SELECT distinct_id, timestamp AS ts, event FROM {src} WHERE {won} AND {success}), \
         s AS (SELECT won.distinct_id, won.ts, m.feature FROM m JOIN won ON won.event = m.success), \
         half AS (SELECT DISTINCT distinct_id, slot FROM \
                  (SELECT distinct_id, unnest(make_array(slot, slot - 1)) AS slot FROM \
                   (SELECT distinct_id, {won_slot} AS slot FROM won) AS w) AS h), \
         near AS (SELECT x.* FROM half JOIN (SELECT * FROM events WHERE {stored}) AS x \
                  ON x.distinct_id = half.distinct_id AND {use_slot} = half.slot), \
         ev AS (SELECT distinct_id, timestamp, event, feature FROM {near} WHERE {used}), \
         e AS (SELECT ev.distinct_id, ev.timestamp AS ts, ev.feature FROM m JOIN ev ON ev.feature = m.feature \
               WHERE ev.event <> m.success), \
         t AS (SELECT s.feature, s.distinct_id, s.ts, \
                 date_part('epoch', s.ts) - date_part('epoch', min(e.ts)) AS d \
               FROM s JOIN e ON s.distinct_id = e.distinct_id AND s.feature = e.feature \
                 AND e.ts <= s.ts AND e.ts >= s.ts - INTERVAL '{LONGEST} seconds' \
               GROUP BY s.feature, s.distinct_id, s.ts) \
         SELECT feature, array_agg(concat(CAST(secs AS VARCHAR), ':', CAST(n AS VARCHAR))) AS tasks FROM \
         (SELECT feature, CAST(round(d) AS BIGINT) AS secs, count(*) AS n FROM t GROUP BY 1, 2) AS c \
         GROUP BY feature",
        src = source_from(map, "events"),
        near = source_from(map, "near"),
        won = f.clause_span(days, now)?,
        used = f.clause_span(uses, now)?,
        stored = any_role.clause_span(uses, now)?,
        won_slot = half_hour("ts"),
        use_slot = half_hour("x.timestamp"),
    ))
}

/// The `q` quantile (0 to 1) of durations, given how many there are of each,
/// between the two nearest when it falls between them; 0 when there is none.
fn quantile(durations: &BTreeMap<i64, i64>, q: f64) -> f64 {
    let at = |rank: f64| {
        let mut seen = 0;
        durations
            .iter()
            .find(|(_, n)| {
                seen += **n;
                seen as f64 > rank
            })
            .map_or(0.0, |(secs, _)| *secs as f64)
    };
    let last = durations.values().sum::<i64>() - 1;
    let rank = q * last.max(0) as f64;
    let (low, high) = (at(rank.floor()), at(rank.ceil()));
    low + (high - low) * rank.fract()
}

/// The days [`resurrected`] counts returns over.
const RETURNS: i64 = 30;

/// How many days [`resurrected`] reads for the churn window `churn`: enough
/// to be sure that someone who came back in the last [`RETURNS`] days, and
/// was not there before in the rows, had churned.
pub(crate) fn days_for_returns(churn: i64) -> i64 {
    (RETURNS + churn + 1).max(90)
}

/// Whether `f` keeps a row read [`wherever`], in SQL on its `role` and its
/// `release`.
pub(crate) fn kept_by(f: &Filters) -> &'static str {
    match (f.role.is_some(), f.release.is_some()) {
        (false, false) => "TRUE",
        (true, false) => "role = $role",
        (false, true) => "release = $release",
        (true, true) => "role = $role AND release = $release",
    }
}

/// `f` for any role and any release: whether someone was away does not
/// depend on the role or the release they come back with ([`kept_by`]).
pub(crate) fn wherever(f: &Filters) -> Filters {
    Filters {
        role: None,
        release: None,
        ..f.clone()
    }
}

/// Users active in the last [`RETURNS`] days whose previous active day was
/// more than `churn` days earlier: they had churned and came back. Visitors
/// who come back are not users ([`USER`], #1166). `rows` is a table
/// of the last [`days_for_returns`] days for the filters [`wherever`] gives,
/// with `distinct_id`, `role`, `release`, `first_ts` and `last_ts`, one row
/// per person and UTC day at least (the board's people rows, D-040, or
/// [`event_rows`]): a UTC day spans at most two days of the reader's zone,
/// so a person's active days there are the days of its rows' first and last
/// events (#452, D-059).
///
/// Someone without an earlier day in `rows` came back too when they were
/// first seen before them, in any environment (D-275).
pub(crate) async fn resurrected(
    q: &QueryEngine,
    project: &str,
    rows: &str,
    f: &Filters,
    churn: i64,
) -> Result<i64> {
    let q = &q.with_params(&f.params()?);
    let (first, last) = (f.local("first_ts")?, f.local("last_ts")?);
    let today = f.local("now()")?;
    let sql = format!(
        "WITH r AS (SELECT distinct_id, first_ts, last_ts, \
                    CASE WHEN {kept} THEN 1 ELSE 0 END AS kept FROM {rows} WHERE {USER}), \
         d AS (SELECT distinct_id, day, max(kept) AS kept FROM \
               (SELECT distinct_id, CAST({first} AS DATE) AS day, kept FROM r \
                UNION ALL SELECT distinct_id, CAST({last} AS DATE) AS day, kept FROM r) x \
               GROUP BY distinct_id, day), \
         g AS (SELECT distinct_id, day, kept, \
               lag(day) OVER (PARTITION BY distinct_id ORDER BY day) AS prev FROM d), \
         b AS (SELECT distinct_id, prev FROM g \
               WHERE kept = 1 AND day >= CAST({today} AS DATE) - INTERVAL '{RETURNS} days' \
                 AND (prev IS NULL OR day - prev > {churn})) \
         SELECT count(DISTINCT b.distinct_id) AS n \
         FROM persons p RIGHT JOIN b ON p.person = b.distinct_id \
         WHERE b.prev IS NOT NULL OR p.first_seen < now() - INTERVAL '{days} days'",
        kept = kept_by(f),
        days = days_for_returns(churn),
    );
    Ok(q.sql(project, &sql)
        .await?
        .rows
        .first()
        .map_or(0, |r| int(r, "n")))
}

/// The events [`resurrected`] reads as its rows, one per event, for a page
/// that does not read the rollups.
pub(crate) fn event_rows(src: &str, f: &Filters, churn: i64) -> Result<String> {
    Ok(format!(
        "(SELECT distinct_id, role, release, timestamp AS first_ts, timestamp AS last_ts \
          FROM {src} WHERE {}) AS r",
        wherever(f).clause(days_for_returns(churn))?
    ))
}

/// One weekly retention cohort: users first seen that week, and the share
/// of them active again 1, 2, … weeks later (weeks start on Monday, in the
/// reader's time zone).
#[derive(Debug, Clone, serde::Serialize)]
pub struct RetentionRow {
    /// First day of the cohort week (YYYY-MM-DD).
    pub week: String,
    /// Users first seen that week, of those the filters keep since.
    pub users: i64,
    /// Share active in week 1, 2, …, up to the current week.
    pub weeks: Vec<f64>,
}

/// Weekly retention cohorts for users first seen in the last 8 weeks.
/// `rows` is the board's people rows of the last 90 days (D-040): a week
/// in which a person was active is the week of one of its rows' first or
/// last event, since a row is one UTC day, which spans two weeks at most
/// (#452, D-059).
pub(crate) async fn retention(
    q: &QueryEngine,
    project: &str,
    rows: &str,
    f: &Filters,
) -> Result<Vec<RetentionRow>> {
    let q = &q.with_params(&f.params()?);
    // Weeks start on Monday in the reader's time zone (D-017).
    let first = f.local("least(min(ev.first_ts), min(p.first_seen))")?;
    let here = f.local("min(ev.first_ts)")?;
    let ts = f.local("act.ts")?;
    let now = f.local("now()")?;
    let weeks_after = |week: &str| {
        format!(
            "CAST(round((date_part('epoch', {week}) - date_part('epoch', fs.cw)) / 604800) AS BIGINT)"
        )
    };
    let sql = format!(
        "WITH ev AS (SELECT distinct_id, first_ts, last_ts FROM {rows} WHERE {USER}), \
         fs AS (SELECT ev.distinct_id, date_trunc('week', {first}) AS cw, \
                  date_trunc('week', {here}) AS hw \
                FROM ev LEFT JOIN persons p ON ev.distinct_id = p.person GROUP BY ev.distinct_id), \
         act AS (SELECT distinct_id, first_ts AS ts FROM ev UNION ALL SELECT distinct_id, last_ts AS ts FROM ev), \
         a AS (SELECT DISTINCT act.distinct_id, fs.cw, \
                 {k} AS k, {k0} AS k0 \
               FROM act JOIN fs ON act.distinct_id = fs.distinct_id \
               WHERE fs.cw >= date_trunc('week', {now}) - INTERVAL '49 days') \
         SELECT substr(CAST(cw AS VARCHAR), 1, 10) AS week, k, count(*) AS users, \
           sum(CASE WHEN k = k0 THEN 1 ELSE 0 END) AS starts FROM a GROUP BY cw, k ORDER BY cw, k",
        k = weeks_after(&format!("date_trunc('week', {ts})")),
        k0 = weeks_after("fs.hw"),
    );
    let rows = q.sql(project, &sql).await?.rows;
    let mut cells: Vec<(String, i64, i64)> = Vec::new();
    // A cohort is everyone in it, each counted on the week of their first
    // row: under a filter, it can come after the week of their first visit.
    let mut sizes: BTreeMap<String, i64> = BTreeMap::new();
    for r in &rows {
        let Some(week) = text(r, "week") else {
            continue;
        };
        *sizes.entry(week.clone()).or_default() += int(r, "starts");
        cells.push((week, int(r, "k"), int(r, "users")));
    }
    cells.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
    let mut out: Vec<RetentionRow> = Vec::new();
    for (week, k, n) in cells {
        if out.last().is_none_or(|x| x.week != week) {
            out.push(RetentionRow {
                users: sizes.get(&week).copied().unwrap_or(0),
                week,
                weeks: Vec::new(),
            });
        }
        let Some(row) = out.last_mut() else { continue };
        if (1..=7).contains(&k) {
            let i = usize::try_from(k).unwrap_or(1);
            if row.weeks.len() < i {
                row.weeks.resize(i, 0.0);
            }
            row.weeks[i - 1] = n as f64 / row.users.max(1) as f64;
        }
    }
    // A cohort has as many measurable weeks as have started since it began.
    let today = f.tz.parse::<chrono_tz::Tz>().map_or_else(
        |_| chrono::Utc::now().date_naive(),
        |tz| chrono::Utc::now().with_timezone(&tz).date_naive(),
    );
    let this_week =
        today - chrono::Duration::days(i64::from(today.weekday().num_days_from_monday()));
    for row in &mut out {
        let started = chrono::NaiveDate::parse_from_str(&row.week, "%Y-%m-%d").unwrap_or(this_week);
        let n = usize::try_from((this_week - started).num_days() / 7)
            .unwrap_or(0)
            .min(7);
        row.weeks.resize(n, 0.0);
    }
    Ok(out)
}

/// The week whose return the board's retention line compares (#619): a
/// month after the first visit. Fewer weeks when no two cohorts have
/// lived that long yet.
const TREND_WEEK: usize = 4;

/// Which way week-N return went from the oldest cohort to the newest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum Trend {
    /// The newest cohort comes back less.
    Falling,
    /// The newest cohort comes back more.
    Rising,
}

/// The board's retention line (#619): week-N return of the oldest and the
/// newest cohort for which week N is over, and which way it went.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct RetentionTrend {
    /// N: the week after the first visit that is compared (1 = the week
    /// after the cohort's own week).
    pub week: usize,
    /// The oldest complete cohort's week (YYYY-MM-DD) and its week-N share.
    pub oldest: (String, f64),
    /// The 95% range of that share (#1097, D-240).
    pub oldest_range: Option<Range>,
    /// The newest complete cohort's week and its week-N share.
    pub newest: (String, f64),
    /// The 95% range of that share.
    pub newest_range: Option<Range>,
    /// None when both shares read the same at 0.1 %.
    pub trend: Option<Trend>,
}

/// The retention line from the cohorts (#619). A cohort counts for week N
/// only when week N is over: its `weeks` then holds week N + 1 too (the
/// last entry is the week in progress, see [`RetentionRow::weeks`]), so a
/// newest cohort still living its week N is skipped, not compared on a
/// partial week. Week [`TREND_WEEK`] first, then earlier weeks; none when
/// no week has two complete cohorts with users.
#[must_use]
pub fn retention_trend(rows: &[RetentionRow]) -> Option<RetentionTrend> {
    (1..=TREND_WEEK).rev().find_map(|n| {
        let done: Vec<(&str, f64, i64)> = rows
            .iter()
            .filter(|r| r.users > 0 && r.weeks.len() > n)
            .filter_map(|r| Some((r.week.as_str(), *r.weeks.get(n - 1)?, r.users)))
            .collect();
        if done.len() < 2 {
            return None;
        }
        // Weeks are YYYY-MM-DD: their text order is their date order.
        let oldest = done.iter().min_by(|a, b| a.0.cmp(b.0))?;
        let newest = done.iter().max_by(|a, b| a.0.cmp(b.0))?;
        // Compared as printed (0.1 %), so the tag never contradicts the
        // two numbers beside it.
        let shown = |s: f64| (s * 1000.0).round();
        let trend = match shown(newest.1).total_cmp(&shown(oldest.1)) {
            std::cmp::Ordering::Less => Some(Trend::Falling),
            std::cmp::Ordering::Greater => Some(Trend::Rising),
            std::cmp::Ordering::Equal => None,
        };
        Some(RetentionTrend {
            week: n,
            oldest: (oldest.0.to_owned(), oldest.1),
            oldest_range: Range::of_share(oldest.1, oldest.2),
            newest: (newest.0.to_owned(), newest.1),
            newest_range: Range::of_share(newest.1, newest.2),
            trend,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cohort of `users` that has lived `weeks.len()` weeks since its own.
    fn row(week: &str, users: i64, weeks: &[f64]) -> RetentionRow {
        RetentionRow {
            week: week.to_owned(),
            users,
            weeks: weeks.to_vec(),
        }
    }

    #[test]
    fn the_line_compares_complete_cohorts_only() {
        let rows = [
            row("2026-10-05", 40, &[0.8, 0.7, 0.6, 0.5, 0.4, 0.3, 0.2]),
            row("2026-10-12", 30, &[0.8, 0.7, 0.6, 0.5, 0.4, 0.3]),
            row("2026-10-19", 20, &[0.8, 0.7, 0.6, 0.45, 0.4]),
            // Living its week 4 now: a partial week, not compared.
            row("2026-10-26", 10, &[0.9, 0.9, 0.9, 0.01]),
            row("2026-11-02", 0, &[0.0, 0.0, 0.0, 0.0, 0.0]),
        ];
        let t = retention_trend(&rows).unwrap();
        let (complete, partial) = (&rows[2], &rows[3]);
        assert!(t.week < complete.weeks.len());
        assert!(t.week >= partial.weeks.len(), "{t:?}");
        assert_eq!(t.newest.0, complete.week);
        assert_eq!(t.oldest.0, rows[0].week);
        assert_eq!(t.newest.1, complete.weeks[t.week - 1]);
        // Removing the partial cohort changes nothing.
        let without: Vec<_> = rows
            .iter()
            .filter(|r| r.week != partial.week)
            .cloned()
            .collect();
        assert_eq!(retention_trend(&without), Some(t));
    }

    #[test]
    fn the_tag_follows_the_comparison() {
        let at = |old: f64, new: f64| {
            let rows = [
                row("2026-10-05", 10, &[old, old]),
                row("2026-10-12", 10, &[new, new]),
            ];
            retention_trend(&rows).unwrap()
        };
        let down = at(0.6, 0.4);
        assert!(down.newest.1 < down.oldest.1);
        assert_eq!(down.trend, Some(Trend::Falling));
        let up = at(0.4, 0.6);
        assert!(up.newest.1 > up.oldest.1);
        assert_eq!(up.trend, Some(Trend::Rising));
        assert_eq!(at(0.5, 0.5).trend, None);
    }

    #[test]
    fn one_complete_cohort_makes_no_line() {
        // Week 1 is over for the first cohort only.
        let rows = [
            row("2026-11-09", 10, &[0.5, 0.2]),
            row("2026-11-16", 10, &[0.5]),
            row("2026-11-23", 10, &[]),
        ];
        assert_eq!(retention_trend(&rows), None);
        assert_eq!(retention_trend(&[]), None);
    }
}
