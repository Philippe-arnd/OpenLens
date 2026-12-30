//! The hours and days a rule watches, in its own time zone (#1139). Open
//! time is counted per local day, so a daylight saving change neither
//! shifts the hours nor loses a day.

use chrono::{DateTime, Datelike, Duration, LocalResult, NaiveDate, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;

use super::Rule;

/// The days, as a rule names them.
pub const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// How many days back open time is looked for: a week of one open day,
/// twice.
const BACK_DAYS: i64 = 16;

/// When a rule watches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hours {
    tz: Tz,
    /// Hours of the local day, `[from, to)`; `to` at or before `from`
    /// ends the day after.
    from: u8,
    to: u8,
    /// Days, Monday first; the day an open span starts on.
    days: [bool; 7],
}

/// The instant of a local time. A time the clocks skip reads as the first
/// one that exists after it; one they repeat, as the first or the last.
pub(super) fn instant(tz: Tz, local: NaiveDateTime, last: bool) -> DateTime<Utc> {
    let mut t = local;
    // A clock change skips at most a few hours; Samoa once skipped a day.
    for _ in 0..=100 {
        match tz.from_local_datetime(&t) {
            LocalResult::Single(x) => return x.with_timezone(&Utc),
            LocalResult::Ambiguous(a, b) => {
                let x = if last { b } else { a };
                return x.with_timezone(&Utc);
            }
            LocalResult::None => t += Duration::minutes(15),
        }
    }
    local.and_utc()
}

impl Hours {
    /// The hours of a rule; every hour of every day when it names none.
    #[must_use]
    pub fn of(rule: &Rule) -> Self {
        let mut days = [true; 7];
        if !rule.days.is_empty() {
            for (open, name) in days.iter_mut().zip(DAYS) {
                *open = rule.days.iter().any(|d| d == name);
            }
        }
        Self {
            tz: rule
                .tz
                .as_deref()
                .and_then(|t| t.parse().ok())
                .unwrap_or(chrono_tz::UTC),
            from: rule.from_hour.unwrap_or(0).min(23),
            to: rule.to_hour.unwrap_or(24).min(24),
            days,
        }
    }

    /// It watches all the time.
    #[must_use]
    pub fn always(&self) -> bool {
        self.from == 0 && self.to == 24 && self.days == [true; 7]
    }

    /// Seconds watched in an open day.
    #[must_use]
    pub fn daily_seconds(&self) -> i64 {
        let (a, b) = (i64::from(self.from), i64::from(self.to));
        (if b > a { b - a } else { 24 - a + b }) * 3600
    }

    /// Seconds watched in a week.
    #[must_use]
    pub fn weekly_seconds(&self) -> i64 {
        self.daily_seconds() * self.days.iter().filter(|d| **d).count() as i64
    }

    /// The open span that starts on the local day `day`, if it is open.
    fn span(&self, day: NaiveDate) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
        let i = day.weekday().num_days_from_monday() as usize;
        if !self.days.get(i).copied().unwrap_or(false) {
            return None;
        }
        let midnight = day.and_time(chrono::NaiveTime::MIN);
        let end_day = if self.to > self.from { 0 } else { 24 };
        let from = instant(
            self.tz,
            midnight + Duration::hours(i64::from(self.from)),
            false,
        );
        let to = instant(
            self.tz,
            midnight + Duration::hours(end_day + i64::from(self.to)),
            // Two days in a row meet: the end of one is the start of the
            // next.
            self.to != 24 && self.to != self.from,
        );
        (from < to).then_some((from, to))
    }

    /// The open span `t` is in, if it is in one.
    #[must_use]
    pub fn open_at(&self, t: DateTime<Utc>) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
        let today = t.with_timezone(&self.tz).date_naive();
        [today, today - Duration::days(1)]
            .into_iter()
            .filter_map(|d| self.span(d))
            .find(|(a, b)| *a <= t && t < *b)
    }

    /// When the hours last started, at `t` or before; none when they never
    /// stop.
    #[must_use]
    pub fn last_opening(&self, t: DateTime<Utc>) -> Option<DateTime<Utc>> {
        if self.always() {
            return None;
        }
        let today = t.with_timezone(&self.tz).date_naive();
        (0..=BACK_DAYS)
            .filter_map(|d| self.span(today - Duration::days(d)))
            .map(|(a, _)| a)
            .find(|a| *a <= t)
    }

    /// The instant since which `secs` seconds were watched, up to `t`:
    /// the time outside the hours is not counted. None when that is more
    /// than the last two weeks hold.
    #[must_use]
    pub fn since(&self, t: DateTime<Utc>, secs: i64) -> Option<DateTime<Utc>> {
        if self.always() {
            return Some(t - Duration::seconds(secs));
        }
        let mut left = secs;
        // Spans never overlap: what a longer night adds is cut here.
        let mut upto = t;
        let today = t.with_timezone(&self.tz).date_naive();
        for back in 0..=BACK_DAYS {
            let Some((a, b)) = self.span(today - Duration::days(back)) else {
                continue;
            };
            let end = b.min(upto);
            if a >= end {
                continue;
            }
            let long = (end - a).num_seconds();
            if long >= left {
                return Some(end - Duration::seconds(left));
            }
            left -= long;
            upto = a;
        }
        None
    }

    /// The seconds watched from `from` to `to`, over the days
    /// [`Self::since`] looks back at most.
    #[must_use]
    pub fn watched(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> i64 {
        if self.always() {
            return (to - from).num_seconds().max(0);
        }
        let mut secs = 0;
        // Spans never overlap, as in [`Self::since`].
        let mut upto = to;
        let today = to.with_timezone(&self.tz).date_naive();
        for back in 0..=BACK_DAYS {
            let Some((a, b)) = self.span(today - Duration::days(back)) else {
                continue;
            };
            let (start, end) = (a.max(from), b.min(upto));
            if start < end {
                secs += (end - start).num_seconds();
            }
            if a <= from {
                break;
            }
            upto = upto.min(a);
        }
        secs
    }

    /// The same local time as `t`, `days` days before.
    #[must_use]
    pub fn days_before(&self, t: DateTime<Utc>, days: i64) -> DateTime<Utc> {
        let local = t.with_timezone(&self.tz).naive_local() - Duration::days(days);
        instant(self.tz, local, false)
    }
}
