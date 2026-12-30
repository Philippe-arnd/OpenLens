//! The weekly retention cohorts (D-017, D-137): people by the week of their
//! first visit ever, and the weeks they came back in. One count for the
//! board and for People › Retention, whatever each reads it from.
//!
//! A week is a number: how many of the Mondays shown come after it. 1 is
//! this week, 2 the one before; 0 is the next one, where a clock an hour
//! ahead can put an event. A change of the clock moves a Monday like any
//! other instant, so every week is that of the reader.

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};

use crate::board_range::{start_of, zone};
use crate::{Filters, Result, RetentionRow};

/// Weeks a cohort is followed for, its own included; also the cohorts shown.
const SHOWN: usize = 8;

/// The Mondays the weeks shown start on, in the reader's time zone.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Mondays {
    /// The instants they start at (µs since 1970), the next one first.
    starts: [i64; SHOWN + 1],
    /// The one this week started on.
    this: NaiveDate,
}

impl Mondays {
    /// Around `now`, for the reader of `f`.
    pub(crate) fn at(f: &Filters, now: DateTime<Utc>) -> Result<Self> {
        let zone = zone(&f.tz)?;
        let today = now.with_timezone(&zone).date_naive();
        let this = today - Duration::days(i64::from(today.weekday().num_days_from_monday()));
        let mut starts = [0; SHOWN + 1];
        let mut monday = this + Duration::days(7);
        for s in &mut starts {
            *s = start_of(zone, monday).timestamp_micros();
            monday -= Duration::days(7);
        }
        Ok(Self { starts, this })
    }

    /// The week of the instant `t` (µs since 1970).
    pub(crate) fn week(&self, t: i64) -> i64 {
        self.starts.iter().map(|s| i64::from(t < *s)).sum()
    }

    /// [`Mondays::week`] of the SQL expression `t`.
    pub(crate) fn week_sql(&self, t: &str) -> String {
        let after: Vec<String> = self
            .starts
            .iter()
            .map(|s| format!("CAST({t} < {s} AS BIGINT)"))
            .collect();
        format!("({})", after.join(" + "))
    }
}

/// The instant `secs` seconds before `now`, as a SQL timestamp literal
/// (UTC, to the microsecond).
pub(crate) fn before(now: DateTime<Utc>, secs: i64) -> String {
    let t = now - Duration::seconds(secs);
    format!(
        "CAST('{}' AS TIMESTAMP)",
        t.format("%Y-%m-%dT%H:%M:%S%.6fZ")
    )
}

/// `t`, a timestamp in SQL, as µs since 1970.
pub(crate) fn micros(t: &str) -> String {
    format!("arrow_cast({t}, 'Int64')")
}

/// The people of each cohort, and those of them active 1, 2 … weeks later.
#[derive(Debug, Clone, Default)]
pub(crate) struct Cohorts([[i64; SHOWN]; SHOWN + 1]);

impl Cohorts {
    /// Count `people` with an event in each of `weeks` (bit `w` for the
    /// week `w`) and whose first visit ever was in the week `first`, when it
    /// is known. An earlier event makes it earlier.
    ///
    /// Under a filter, the first event of someone can come after the week of
    /// their first visit: they are in the cohort all the same.
    pub(crate) fn add(&mut self, weeks: i64, first: Option<i64>, people: i64) {
        if weeks <= 0 {
            return;
        }
        let oldest = i64::from(weeks.ilog2());
        let came = first.map_or(oldest, |w| w.max(oldest));
        let Some(cohort) = usize::try_from(came).ok().and_then(|c| self.0.get_mut(c)) else {
            // Before the weeks shown.
            return;
        };
        let mut week = came;
        for (after, n) in cohort.iter_mut().enumerate() {
            if after == 0 || (week >= 0 && (weeks >> week) & 1 == 1) {
                *n += people;
            }
            week -= 1;
        }
    }

    /// One row per cohort with someone in it, the oldest first.
    pub(crate) fn rows(&self, mondays: &Mondays) -> Vec<RetentionRow> {
        let mut out = Vec::new();
        // Weeks that have started since the cohort's own.
        for (since, [users, back @ ..]) in (-1_i64..).zip(&self.0) {
            if *users == 0 {
                continue;
            }
            let share = |n: &i64| *n as f64 / *users as f64;
            let measured = usize::try_from(since).unwrap_or(0);
            out.push(RetentionRow {
                week: (mondays.this - Duration::days(7 * since))
                    .format("%Y-%m-%d")
                    .to_string(),
                users: *users,
                weeks: back.iter().take(measured).map(share).collect(),
            });
        }
        out.reverse();
        out
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn paris(now: &str) -> Mondays {
        let f = Filters {
            tz: "Europe/Paris".into(),
            ..Filters::default()
        };
        Mondays::at(&f, now.parse().unwrap()).unwrap()
    }

    /// The clocks went back on Sunday 2026-10-25: the Monday after starts at
    /// 23:00 UTC, the one before at 22:00.
    #[test]
    fn a_week_starts_on_the_readers_monday_on_both_sides_of_a_clock_change() {
        let m = paris("2026-11-04T10:00:00Z");
        let week = |t: &str| {
            let t: DateTime<Utc> = t.parse().unwrap();
            m.week(t.timestamp_micros())
        };
        assert_eq!(week("2026-11-04T10:00:00Z"), 1);
        assert_eq!(week("2026-10-25T23:00:00Z"), 2);
        assert_eq!(week("2026-10-25T22:59:59Z"), 3);
        assert_eq!(week("2026-10-18T22:00:00Z"), 3);
        assert_eq!(week("2026-10-18T21:59:59Z"), 4);
        // An hour ahead, on Sunday evening.
        assert_eq!(week("2026-11-08T23:30:00Z"), 0);
        // Before the weeks shown, however long before.
        assert_eq!(week("2026-01-01T00:00:00Z"), SHOWN as i64 + 1);
    }

    #[test]
    fn a_cohort_holds_who_came_that_week_and_who_came_back() {
        let m = paris("2026-11-04T10:00:00Z");
        let mut c = Cohorts::default();
        // Came three weeks ago (4), back the week after (3) and now (1).
        c.add(0b1_1010, None, 2);
        // First seen that week too, and only there today.
        c.add(0b10, Some(4), 1);
        // Already there before the weeks shown.
        c.add(0b10, Some(9), 5);
        // No event.
        c.add(0, Some(2), 5);
        // New this week.
        c.add(0b10, Some(1), 7);
        let rows = c.rows(&m);
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert_eq!((rows[0].week.as_str(), rows[0].users), ("2026-10-12", 3));
        let shares: Vec<i64> = rows[0]
            .weeks
            .iter()
            .map(|s| (s * 3.0).round() as i64)
            .collect();
        assert_eq!(shares, [2, 0, 3]);
        assert_eq!((rows[1].week.as_str(), rows[1].users), ("2026-11-02", 7));
        assert!(rows[1].weeks.is_empty());
    }
}
