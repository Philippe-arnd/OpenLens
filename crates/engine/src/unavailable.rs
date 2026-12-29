//! Days a window cannot count (#489, D-070): a closed day whose events are
//! gone from the disk (moved to the cold tier, D-031, or past the
//! retention, D-015) and whose rollups were not made with the feature map
//! in force, or lack a table the numbers read. Such a day is read from its
//! events by the per-day rule (D-040), finds none, and counts nobody; the
//! board and the map say which days those are instead of hiding them.
//!
//! A day with neither events nor rollups is not listed: rollups are only
//! written from events, so nothing was ever stored for it. Nor is a day
//! that a table has no row for because there was none to write: the rows of
//! `person_day` say it, whatever became of the table ([`Table::expects`]).

use std::collections::BTreeSet;

use chrono::{DateTime, NaiveDate, Utc};
use openlens_query::QueryEngine;

use crate::{Result, int, text};

/// A daily table that the numbers of a window read, beside `person_day`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Table<'a> {
    /// The days it gives with the map in force
    /// ([`crate::board_people::rolled_days`]). They are found by their
    /// rows, so a day it has no row for is not among them.
    rolled: &'a [NaiveDate],
    /// What a row of `person_day`, of the same map, tells this table to
    /// have rows for that day, in SQL.
    expects: &'static str,
}

impl<'a> Table<'a> {
    /// `session_day`: every session of the day.
    pub(crate) fn sessions(rolled: &'a [NaiveDate]) -> Self {
        Self {
            rolled,
            expects: "sessions > 0",
        }
    }

    /// `session_feature_day`: the sessions that used a feature.
    pub(crate) fn session_features(rolled: &'a [NaiveDate]) -> Self {
        Self {
            rolled,
            expects: "sessions > 0 AND feature IS NOT NULL",
        }
    }

    /// `success_day`: it has a row for every day, with or without a success
    /// event (D-062).
    pub(crate) fn successes(rolled: &'a [NaiveDate]) -> Self {
        Self {
            rolled,
            expects: "TRUE",
        }
    }
}

/// The days of `gone` (days with a rollup but no events) that are not in
/// every one of `rolled` (the days each table read gives with the map in
/// force), as `YYYY-MM-DD`, oldest first.
#[must_use]
pub(crate) fn pick(gone: &[NaiveDate], rolled: &[&[NaiveDate]]) -> Vec<String> {
    let sets: Vec<BTreeSet<NaiveDate>> =
        rolled.iter().map(|r| r.iter().copied().collect()).collect();
    let mut out: Vec<NaiveDate> = gone
        .iter()
        .copied()
        .filter(|d| !sets.iter().all(|s| s.contains(d)))
        .collect();
    out.sort_unstable();
    out.dedup();
    out.into_iter()
        .map(|d| d.format("%Y-%m-%d").to_string())
        .collect()
}

/// The days from `from` to the last closed day at `now` that `project`
/// cannot count: no events on disk, and not in `person_day` with the map in
/// force (its days are `people`), or not in one of the `others` that has
/// something to say of that day.
///
/// # Errors
/// The rollup or event directories could not be listed, or `person_day`
/// could not be read.
pub(crate) async fn days(
    q: &QueryEngine,
    project: &str,
    from: NaiveDate,
    people: &[NaiveDate],
    others: &[Table<'_>],
    now: DateTime<Utc>,
) -> Result<Vec<String>> {
    let to = openlens_query::last_closed(now);
    if from > to {
        return Ok(Vec::new());
    }
    let gone = q.days_without_events(project, from, to).await?;
    let mut given: Vec<Vec<NaiveDate>> = others.iter().map(|t| t.rolled.to_vec()).collect();
    // Only asked when a day would be named for one of the `others`.
    let asked = |d: &&NaiveDate| people.contains(d) && given.iter().any(|days| !days.contains(d));
    let first_last = {
        let mut days = gone.iter().filter(asked);
        days.next()
            .map(|first| (first, days.next_back().unwrap_or(first)))
    };
    if let Some((first, last)) = first_last {
        let expected: Vec<String> = others
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let rows = t.expects;
                format!("max(CASE WHEN {rows} THEN 1 ELSE 0 END) AS t{i}")
            })
            .collect();
        let sql = format!(
            "SELECT date, {} FROM person_day WHERE date >= '{first}' AND date <= '{last}' \
             GROUP BY date",
            expected.join(", ")
        );
        for r in &q.sql(project, &sql).await?.rows {
            let Some(day) = text(r, "date").and_then(|d| d.parse().ok()) else {
                continue;
            };
            for (i, days) in given.iter_mut().enumerate() {
                if int(r, &format!("t{i}")) == 0 {
                    days.push(day);
                }
            }
        }
    }
    let rolled: Vec<&[NaiveDate]> = std::iter::once(people)
        .chain(given.iter().map(Vec::as_slice))
        .collect();
    Ok(pick(&gone, &rolled))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_without_events_counts_only_when_every_table_has_it() {
        let d = |n: u32| NaiveDate::from_ymd_opt(2026, 1, n).unwrap_or_default();
        let gone = [d(3), d(1), d(2)];
        let people = [d(1), d(2)];
        let sessions = [d(1)];
        // Day 1 is rolled up in both tables; day 2 lacks its sessions, day 3
        // everything.
        assert_eq!(
            pick(&gone, &[&people, &sessions]),
            vec!["2026-01-02".to_owned(), "2026-01-03".to_owned()]
        );
        // Without a map version nothing is read from the rollups.
        assert_eq!(pick(&gone, &[&[]]).len(), 3);
        assert!(pick(&[], &[&people]).is_empty());
    }
}
