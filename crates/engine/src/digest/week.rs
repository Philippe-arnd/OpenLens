//! The week a digest covers (#1444, D-435): Monday to Sunday in UTC, against
//! the seven days before. The last full week unless another is asked for,
//! and, for an app whose first event is in the current week, that week so
//! far.

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, Utc};
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::{Result, Span, period};

/// How many weeks before the current one can be asked for.
pub const WEEKS_BACK: i64 = 12;

/// A week, and the clock it is read at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(into = "Days")]
pub struct Week {
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    now: DateTime<Utc>,
    so_far: bool,
    past: bool,
}

/// A [`Week`] as the API gives it.
#[derive(Serialize)]
struct Days {
    /// Its first day, `YYYY-MM-DD` in UTC.
    from: String,
    /// Its last day.
    to: String,
    /// It is not over: `to` is today.
    so_far: bool,
    /// It is older than the last full one: what exists only now is left out.
    past: bool,
}

impl From<Week> for Days {
    fn from(w: Week) -> Self {
        let (from, to) = w.days();
        Self {
            from: from.to_string(),
            to: to.to_string(),
            so_far: w.so_far,
            past: w.past,
        }
    }
}

/// The seven days that end now: what a digest that was given no week is of.
impl Default for Week {
    fn default() -> Self {
        let now = Utc::now();
        Self {
            start: now - Duration::days(7),
            end: now,
            now,
            so_far: false,
            past: false,
        }
    }
}

/// The Monday of `day`'s week.
fn monday(day: NaiveDate) -> NaiveDate {
    day - Duration::days(i64::from(day.weekday().num_days_from_monday()))
}

impl Week {
    /// The full week that starts on `monday`, read at `now`.
    fn full(monday: NaiveDate, now: DateTime<Utc>, past: bool) -> Self {
        let start = monday.and_time(NaiveTime::MIN).and_utc();
        Self {
            start,
            end: start + Duration::days(7),
            now,
            so_far: false,
            past,
        }
    }

    /// The last week that is over at `now`: on a Monday, the one that ended
    /// the day before.
    #[must_use]
    pub fn last_full(now: DateTime<Utc>) -> Self {
        Self::full(monday(now.date_naive()) - Duration::days(7), now, false)
    }

    /// The week of a digest that names none, now: the last full one, or the
    /// current one so far when `project` has no data before it.
    ///
    /// # Errors
    /// The days of the project cannot be listed.
    pub async fn latest(q: &QueryEngine, project: &str) -> Result<Self> {
        let first = q.first_day(project).await?;
        Ok(Self::of_first_day(first, period::clock()))
    }

    fn of_first_day(first: Option<NaiveDate>, now: DateTime<Utc>) -> Self {
        let monday = monday(now.date_naive());
        if first.is_none_or(|d| d < monday) {
            return Self::last_full(now);
        }
        Self {
            end: now,
            so_far: true,
            ..Self::full(monday, now, false)
        }
    }

    /// The week that `asked` names by its Monday.
    ///
    /// # Errors
    /// Why it is refused, for the person: not a Monday, not over, or older
    /// than [`WEEKS_BACK`] weeks.
    pub fn asked(asked: &str) -> std::result::Result<Self, String> {
        Self::asked_at(asked, period::clock())
    }

    fn asked_at(asked: &str, now: DateTime<Utc>) -> std::result::Result<Self, String> {
        let current = monday(now.date_naive());
        let Ok(day) = asked.trim().parse::<NaiveDate>() else {
            return Err("week must be the Monday it starts on, YYYY-MM-DD".to_owned());
        };
        if day != monday(day) {
            return Err(format!(
                "week must be a Monday: {day} is in the week of {}",
                monday(day)
            ));
        }
        if day >= current {
            return Err(format!(
                "the week of {day} is not over: the last full one is that of {}",
                current - Duration::days(7)
            ));
        }
        let oldest = current - Duration::days(7 * WEEKS_BACK);
        if day < oldest {
            return Err(format!(
                "week goes back {WEEKS_BACK} weeks at most: to {oldest}"
            ));
        }
        Ok(Self::full(day, now, day < current - Duration::days(7)))
    }

    /// It is older than the last full week.
    #[must_use]
    pub const fn past(&self) -> bool {
        self.past
    }

    /// It is the current one, not over yet.
    #[must_use]
    pub const fn so_far(&self) -> bool {
        self.so_far
    }

    /// The Mondays of the full weeks that can be asked for, the latest first.
    #[must_use]
    pub fn mondays(&self) -> Vec<NaiveDate> {
        let current = monday(self.now.date_naive());
        (1..=WEEKS_BACK)
            .map(|n| current - Duration::days(7 * n))
            .collect()
    }

    /// When its seven days are over: ahead of now for a week so far.
    #[must_use]
    pub fn whole_end(&self) -> DateTime<Utc> {
        self.start + Duration::days(7)
    }

    /// When it ends: now for a week so far.
    pub(crate) const fn end(&self) -> DateTime<Utc> {
        self.end
    }

    /// When it starts.
    pub(crate) const fn start(&self) -> DateTime<Utc> {
        self.start
    }

    /// The clock its spans are counted from.
    pub(crate) const fn now(&self) -> DateTime<Utc> {
        self.now
    }

    fn ago(&self, t: DateTime<Utc>) -> i64 {
        (self.now - t).num_seconds().max(0)
    }

    /// The span of the week, from its clock.
    pub(crate) fn span(&self) -> Span {
        Span {
            start: self.ago(self.start),
            end: self.ago(self.end),
        }
    }

    /// The seven days before it.
    pub(crate) fn before(&self) -> Span {
        Span {
            start: self.ago(self.start - Duration::days(7)),
            end: self.ago(self.start),
        }
    }

    /// Both.
    pub(crate) fn both(&self) -> Span {
        Span {
            start: self.before().start,
            end: self.span().end,
        }
    }

    /// How many days back the daily tables are read.
    pub(crate) fn back(&self) -> i64 {
        self.before().start / 86_400 + 2
    }

    /// Its first and its last day.
    #[must_use]
    pub fn days(&self) -> (NaiveDate, NaiveDate) {
        let last = self.end - Duration::seconds(1);
        (self.start.date_naive(), last.max(self.start).date_naive())
    }

    /// Its days in words.
    #[must_use]
    pub fn words(&self) -> String {
        let (from, to) = self.days();
        if self.so_far {
            format!("The week of {from} so far (UTC): the first of this app.")
        } else {
            format!("{from} to {to} (UTC), against the 7 days before.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-30 is a Wednesday.
    fn wednesday() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-30T10:00:00Z")
            .unwrap()
            .to_utc()
    }

    fn day(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    #[test]
    fn only_a_monday_of_the_last_twelve_full_weeks_is_taken() {
        let asked = |s: &str| Week::asked_at(s, wednesday());
        let mondays = Week::last_full(wednesday()).mondays();
        assert_eq!((mondays[0], mondays.len()), (day("2026-12-21"), 12));
        for m in &mondays {
            assert!(asked(&m.to_string()).is_ok(), "{m}");
        }
        let last = asked("2026-12-21").unwrap();
        assert_eq!(last, Week::last_full(wednesday()));
        assert!(!last.past());
        assert!(asked("2026-12-14").unwrap().past());
        assert_eq!(asked("2026-10-05").unwrap().days().1, day("2026-10-11"));
        for (refused, why) in [
            ("2026-12-22", "must be a Monday"),
            ("2026-12-28", "is not over"),
            ("2027-01-04", "is not over"),
            ("2026-09-28", "12 weeks at most"),
            ("yesterday", "YYYY-MM-DD"),
        ] {
            let e = asked(refused).unwrap_err();
            assert!(e.contains(why), "{refused}: {e}");
        }
    }

    #[test]
    fn a_week_and_the_one_before_are_whole_days_that_touch() {
        // The same days on the Monday after and on the Wednesday.
        let monday = wednesday() - Duration::days(2);
        for now in [monday, wednesday()] {
            let w = Week::last_full(now);
            assert_eq!(w.days(), (day("2026-12-21"), day("2026-12-27")));
            let (week, before) = (w.span(), w.before());
            assert_eq!(week.start - week.end, 7 * 86_400);
            assert_eq!(before.start - before.end, 7 * 86_400);
            assert_eq!(week.start, before.end);
        }
    }

    #[test]
    fn an_app_of_this_week_reads_it_so_far() {
        let of = |first: Option<&str>| Week::of_first_day(first.map(day), wednesday());
        for first in [None, Some("2026-12-27")] {
            assert_eq!(of(first), Week::last_full(wednesday()), "{first:?}");
        }
        let so_far = of(Some("2026-12-28"));
        assert!(so_far.so_far && so_far.span().end == 0);
        assert_eq!(so_far.days(), (day("2026-12-28"), day("2026-12-30")));
    }
}
