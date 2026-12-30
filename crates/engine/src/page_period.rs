//! The period a page or a command reads, and the one before it (D-373), from
//! the same query fields as the board. One reading for all of them: for the
//! same fields, two pages show the same first and last day.
//!
//! A page whose data cannot be read that far back asks for
//! [`PagePeriod::at_most`], which keeps the end and says that it was cut.
//!
//! Retention, Acquisition and Releases have windows of their own.

use chrono::{DateTime, NaiveDate, Utc};
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::board_range::{start_of, zone};
use crate::board_window::{BoardWindow, DAY, Resolved, whole_seconds_up};
use crate::{Filters, Result, Span, Window};

/// The period of a page, resolved at one instant.
#[derive(Debug, Clone, Serialize)]
pub struct PagePeriod {
    /// As shown: "Last 28 days", "Since 2026-12-20", "Today so far".
    pub label: String,
    /// The first day, in the reader's zone (`YYYY-MM-DD`).
    pub from: String,
    /// The last day, included.
    pub to: String,
    /// When it starts (UTC, `YYYY-MM-DD HH:MM`).
    pub since: String,
    /// When it ends (UTC); none: now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
    /// Its length in days, rounded up.
    pub days: i64,
    /// The most days this page reads, when the period asked for was longer
    /// and was cut to them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_most: Option<i64>,
    /// The release of a period asked with `since`.
    #[serde(skip)]
    release: Option<String>,
    #[serde(skip)]
    current: Span,
    #[serde(skip)]
    previous: Option<Span>,
    #[serde(skip)]
    now: DateTime<Utc>,
    #[serde(skip)]
    zone: chrono_tz::Tz,
}

fn minute(t: DateTime<Utc>) -> String {
    t.format("%Y-%m-%d %H:%M").to_string()
}

impl Filters {
    /// The period these filters ask for in `project`, read now. A window that
    /// leaves each number its own ([`Window::Fixed`]) gives the last `fixed`
    /// × 24 hours.
    ///
    /// # Errors
    /// A failed query, an invalid time zone, or a range or a release that the
    /// board refuses, with the same message.
    pub async fn period(&self, q: &QueryEngine, project: &str, fixed: i64) -> Result<PagePeriod> {
        self.period_at(q, project, fixed, crate::period::clock())
            .await
    }

    /// [`Filters::period`] read at `now`, in whole seconds.
    pub(crate) async fn period_at(
        &self,
        q: &QueryEngine,
        project: &str,
        fixed: i64,
        now: DateTime<Utc>,
    ) -> Result<PagePeriod> {
        // With anonymous users the days are those of UTC, as on the board
        // (D-322).
        let f = &self.on_days_of(q.daily(project).await?);
        let r = match &f.window {
            Window::Fixed => rolling(fixed.max(1), now),
            Window::Rolling => crate::board_window::window(now),
            Window::Whole { days } => {
                let first = crate::period::first_day(q, project, &f.tz, now).await?;
                crate::period::whole(&f.tz, *days, first, now)?
            }
            Window::Range { from, to } => crate::board_range::range(&f.tz, *from, *to, now)?,
            Window::Since { release } => {
                let env = &f.environment;
                let states =
                    crate::releases::traffic(q, project, &f.tz, Some(env.as_str())).await?;
                let releases = states.releases(&[], &[]).releases;
                crate::board_range::since(&releases, env, &f.tz, release, now)?
            }
        };
        Ok(PagePeriod::new(r, zone(&f.tz)?, now))
    }
}

/// The last `days` × 24 hours at `now` against as many before.
fn rolling(days: i64, now: DateTime<Utc>) -> Resolved {
    let current = Span::days(days);
    Resolved {
        window: BoardWindow {
            since: minute(now - chrono::Duration::seconds(current.start)),
            days,
            label: format!("Last {days} days"),
            ..BoardWindow::default()
        },
        current,
        previous: Span {
            start: 2 * days * DAY,
            end: current.start,
        },
        newest: Vec::new(),
    }
}

impl PagePeriod {
    fn new(r: Resolved, zone: chrono_tz::Tz, now: DateTime<Utc>) -> Self {
        let previous = r.compared().then_some(r.previous);
        let (from, to) = days_of(r.current, zone, now);
        Self {
            label: r.window.label,
            from: from.to_string(),
            to: to.to_string(),
            since: r.window.since,
            until: r.window.until,
            days: r.window.days,
            at_most: None,
            release: r.window.release,
            current: r.current,
            previous,
            now,
            zone,
        }
    }

    /// This period, or its last `days` days when it is longer: for a page
    /// that cannot read further back. It ends where the period asked for
    /// ends, and [`PagePeriod::at_most`] says that it was cut.
    #[must_use]
    pub fn at_most(self, days: i64) -> Self {
        let days = days.max(1);
        if self.days <= days {
            return self;
        }
        let (_, to) = days_of(self.current, self.zone, self.now);
        let from = to - chrono::Duration::days(days - 1);
        let ago = |d: NaiveDate| whole_seconds_up(self.now - start_of(self.zone, d));
        let current = Span {
            start: ago(from).max(self.current.end + 1),
            end: self.current.end,
        };
        let before = Span {
            // As long as a last day that is not over, else whole days too.
            start: if current.end == 0 {
                2 * current.start
            } else {
                ago(from - chrono::Duration::days(days))
            },
            end: current.start,
        };
        // The days before are there when the period asked for holds them.
        let known = self.previous.is_some() || before.start <= self.current.start;
        Self {
            label: if days == 1 {
                format!("On {to} (1 day)")
            } else {
                format!("From {from} to {to} ({days} days)")
            },
            from: from.to_string(),
            to: to.to_string(),
            since: minute(start_of(self.zone, from)),
            days,
            at_most: Some(days),
            current,
            previous: known.then_some(before),
            ..self
        }
    }

    /// Whether there is a period before to compare with: the data go back
    /// that far.
    #[must_use]
    pub fn compared(&self) -> bool {
        self.previous.is_some()
    }

    /// The SQL condition of `f` over the period, on the columns of `events`.
    /// Its values are placeholders: run it with the parameters of `f`.
    ///
    /// # Errors
    /// An invalid filter.
    pub fn clause(&self, f: &Filters) -> Result<String> {
        f.clause_span(self.current, self.now)
    }

    /// [`PagePeriod::clause`] over the period before; none without one.
    ///
    /// # Errors
    /// An invalid filter.
    pub fn clause_before(&self, f: &Filters) -> Result<Option<String>> {
        self.previous
            .map(|s| f.clause_span(s, self.now))
            .transpose()
    }

    /// Today, when the period ends just before it: what a page offers beside
    /// a period of whole days.
    #[must_use]
    pub fn today(&self) -> Option<NaiveDate> {
        let today = self.now.with_timezone(&self.zone).date_naive();
        let (_, last) = days_of(self.current, self.zone, self.now);
        (last.succ_opt() == Some(today)).then_some(today)
    }

    /// The seconds before now that the period spans.
    pub(crate) fn span(&self) -> Span {
        self.current
    }

    /// Its first and its last day, and today, in the reader's zone.
    pub(crate) fn dates(&self) -> (NaiveDate, NaiveDate, NaiveDate) {
        let (first, last) = days_of(self.current, self.zone, self.now);
        (first, last, self.now.with_timezone(&self.zone).date_naive())
    }

    /// When the day `d` of the reader's zone starts.
    pub(crate) fn start_of(&self, d: NaiveDate) -> DateTime<Utc> {
        start_of(self.zone, d)
    }

    /// The same for the period before; none when the data do not go back
    /// that far.
    pub(crate) fn span_before(&self) -> Option<Span> {
        self.previous
    }

    /// The instant the spans are counted from.
    pub(crate) fn clock(&self) -> DateTime<Utc> {
        self.now
    }

    /// The instants it starts and ends at.
    pub(crate) fn bounds(&self) -> (DateTime<Utc>, DateTime<Utc>) {
        let ago = |s: i64| self.now - chrono::Duration::seconds(s);
        (ago(self.current.start), ago(self.current.end))
    }

    /// What the period chip of the filter bar shows.
    #[must_use]
    pub fn window(&self) -> BoardWindow {
        BoardWindow {
            release: self.release.clone(),
            since: self.since.clone(),
            until: self.until.clone(),
            days: self.days,
            label: self.label.clone(),
            ..BoardWindow::default()
        }
    }
}

/// The first and the last day of `zone` that `s` reads at `now`.
pub(crate) fn days_of(s: Span, zone: chrono_tz::Tz, now: DateTime<Utc>) -> (NaiveDate, NaiveDate) {
    let day = |t: DateTime<Utc>| t.with_timezone(&zone).date_naive();
    let end = now - chrono::Duration::seconds(s.end);
    let last = if s.end > 0 {
        end - chrono::Duration::seconds(1)
    } else {
        end
    };
    (day(now - chrono::Duration::seconds(s.start)), day(last))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn whole(days: u16, first: &str, tz: &str, now: DateTime<Utc>) -> PagePeriod {
        let first = Some(first.parse().unwrap());
        let r = crate::period::whole(tz, days, first, now).unwrap();
        PagePeriod::new(r, zone(tz).unwrap(), now)
    }

    #[test]
    fn a_longer_period_is_cut_to_its_last_days() {
        for (tz, now) in [
            ("UTC", "2026-12-30T10:00:00Z"),
            // A clock changes in the days read.
            ("Europe/Paris", "2026-10-30T10:00:00Z"),
            ("America/Los_Angeles", "2026-03-12T03:00:00Z"),
        ] {
            let now = at(now);
            let asked = whole(28, "2020-01-01", tz, now);
            let cut = asked.clone().at_most(14);
            assert_eq!((cut.days, cut.at_most), (14, Some(14)), "{tz}");
            assert_eq!((&cut.to, &cut.until), (&asked.to, &asked.until), "{tz}");
            // The cut and the days before it are the period asked for.
            let before = cut.previous.unwrap();
            assert_eq!(before.end, cut.current.start, "{tz}");
            assert_eq!(before.start, asked.current.start, "{tz}");
            assert!(cut.from > asked.from, "{tz}");
        }
    }

    #[test]
    fn a_period_that_fits_is_left_as_it_is() {
        let now = at("2026-12-30T10:00:00Z");
        let asked = whole(28, "2020-01-01", "UTC", now);
        let same = asked.clone().at_most(28);
        assert_eq!((same.at_most, &same.label), (None, &asked.label));
        assert_eq!(same.current, asked.current);
        assert_eq!(
            (asked.from.as_str(), asked.to.as_str()),
            ("2026-12-02", "2026-12-29")
        );
        assert_eq!(asked.today(), Some(now.date_naive()));
        let first_day = whole(28, "2026-12-30", "UTC", now);
        assert_eq!(
            (first_day.to.as_str(), first_day.today()),
            ("2026-12-30", None)
        );
    }

    #[test]
    fn a_cut_compares_only_with_days_that_have_data() {
        let now = at("2026-12-30T10:00:00Z");
        // Twenty days of data: the 14 before the last 14 are not all there.
        let young = whole(28, "2026-12-10", "UTC", now).at_most(14);
        assert!(young.at_most.is_some() && !young.compared());
        let enough = whole(28, "2026-12-02", "UTC", now).at_most(14);
        assert!(enough.compared());
    }

    #[test]
    fn a_cut_that_reaches_today_compares_the_same_length() {
        let now = at("2026-12-30T10:00:00Z");
        let day = |s: &str| s.parse::<NaiveDate>().unwrap();
        let r = crate::board_range::range("UTC", day("2026-12-01"), day("2026-12-30"), now);
        let cut = PagePeriod::new(r.unwrap(), chrono_tz::UTC, now).at_most(7);
        assert_eq!(
            (cut.from.as_str(), cut.to.as_str()),
            ("2026-12-24", "2026-12-30")
        );
        let (s, before) = (cut.current, cut.previous.unwrap());
        assert_eq!(s.end, 0);
        assert_eq!(before.start - before.end, s.start - s.end);
    }
}
