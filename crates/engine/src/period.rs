//! The default period of a page, and today beside it (D-373).
//!
//! The default is the last [`DAYS`] whole days of the reader's zone. They
//! end yesterday: a day that is not over is never compared with whole ones.
//! Today is counted apart ([`Today`]).
//!
//! What watches or repeats keeps the window it was given
//! ([`Window::Fixed`]): alerts, goals, the digest, Ask.

use chrono::{DateTime, NaiveDate, SubsecRound, Utc};
use openlens_query::QueryEngine;
use serde::{Deserialize, Serialize};

use crate::board_people::People;
use crate::board_range::{start_of, zone};
use crate::board_window::{BoardWindow, Resolved, whole_seconds_up};
use crate::{Filters, Result, Span, USER, float, int};

/// The default period, in whole days: four weeks, so that it holds each
/// day of the week as often as the period before it (D-373).
pub const DAYS: u16 = 28;

/// The time window of a page's period blocks (D-373, D-161, D-060).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Window {
    /// Each block keeps its fixed window (7, 14 or 30 days): what alerts,
    /// goals, the digest and Ask read.
    #[default]
    Fixed,
    /// The last `days` whole days of the reader's zone, yesterday the last,
    /// against as many before them (D-373): the pages, with 28.
    Whole {
        /// How many days.
        days: u16,
    },
    /// The last 7 × 24 hours against the 7 × 24 hours before, whatever
    /// the releases (D-161, as the portfolio's D-149), when asked for.
    /// It was "since the current release" (D-055), named `release`, which
    /// still reads as this one.
    #[serde(alias = "release")]
    Rolling,
    /// From the first day to the last, both included, in the reader's
    /// days (D-137), against the same length before (D-060). At most 400
    /// days, none in the future, within the 400 days kept (D-015).
    Range {
        /// First day.
        from: NaiveDate,
        /// Last day (today at the latest).
        to: NaiveDate,
    },
    /// While `release` was the environment's newest: from its first event
    /// to the first event of the next release, or now (D-060).
    Since {
        /// The release, one `releases.list` shows for the environment.
        release: String,
    },
}

/// People seen since midnight in the reader's zone: beside a period of
/// whole days, never in it (D-373).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Today {
    /// The day, `YYYY-MM-DD`.
    pub day: String,
    /// The users seen so far.
    pub users: i64,
}

/// The time a page is read at, in whole seconds: a span counts seconds
/// before it, so one that starts or ends at midnight does so exactly.
pub(crate) fn clock() -> DateTime<Utc> {
    Utc::now().trunc_subsecs(0)
}

impl Window {
    /// The window of a page nobody chose a period for.
    pub const DEFAULT_PAGE: Self = Self::Whole { days: DAYS };

    /// The window that the query of a page or of the API asks for, else the
    /// default one: the dates, the release, then `window`, which is `28d` or
    /// `7d` (whole days), `rolling` (the last 7 × 24 hours) or `fixed` (each
    /// number keeps its own window).
    ///
    /// # Errors
    /// Those of [`Window::asked`].
    pub fn of_query(
        window: Option<&str>,
        (since, from, to): (Option<&str>, Option<&str>, Option<&str>),
        tz: &str,
        now: DateTime<Utc>,
    ) -> Result<Self> {
        if let Some(asked) = Self::asked(since, from, to, tz, now)? {
            return Ok(asked);
        }
        Ok(match window.map(str::trim) {
            Some("fixed") => Self::Fixed,
            Some("rolling" | "release") => Self::Rolling,
            Some("7d") => Self::Whole { days: 7 },
            _ => Self::DEFAULT_PAGE,
        })
    }

    /// The value of `window` in a link that keeps this one, for the windows
    /// [`Window::of_query`] reads from it; none for the default one, and for
    /// a page whose numbers have no period to choose.
    #[must_use]
    pub fn in_query(&self) -> Option<&'static str> {
        match self {
            Self::Rolling => Some("rolling"),
            Self::Whole { days: 7 } => Some("7d"),
            _ => None,
        }
    }
}

/// The last `days` whole days in the zone `tz` at `now`, against as many
/// before them. `first` is the first day the project has data of.
///
/// - No whole day yet: today so far.
/// - Data younger than the period: since its first day.
/// - Data younger than both periods: nothing to compare with, and the
///   period before is empty. One that is only partly there would read as a
///   rise.
///
/// # Errors
/// An invalid time zone.
pub(crate) fn whole(
    tz: &str,
    days: u16,
    first: Option<NaiveDate>,
    now: DateTime<Utc>,
) -> Result<Resolved> {
    let zone = zone(tz)?;
    let today = now.with_timezone(&zone).date_naive();
    let asked = i64::from(days.max(1));
    let back = |n: i64| today - chrono::Duration::days(n);
    let ago = |d: NaiveDate| whole_seconds_up(now - start_of(zone, d)).max(0);
    let minute = |d: NaiveDate| start_of(zone, d).format("%Y-%m-%d %H:%M").to_string();
    // The day the period starts, how it is called, and whether it ends with
    // yesterday.
    let (from, label, over) = match first {
        Some(d) if d >= today => (today, "Today so far".to_owned(), false),
        Some(d) if d > back(asked) => (d, format!("Since {d}"), true),
        _ => (back(asked), format!("Last {asked} days"), true),
    };
    let start = ago(from).max(1);
    let compared = first.is_some_and(|d| d <= back(2 * asked));
    Ok(Resolved {
        window: BoardWindow {
            since: minute(from),
            until: over.then(|| minute(today)),
            days: (today - from).num_days().max(1),
            label,
            compares_from: first
                .filter(|_| !compared)
                .map(|d| (d + chrono::Duration::days(2 * asked)).to_string()),
            ..BoardWindow::default()
        },
        current: Span {
            start,
            end: if over { ago(today) } else { 0 },
        },
        previous: Span {
            start: if compared {
                ago(back(2 * asked))
            } else {
                start
            },
            end: start,
        },
        newest: Vec::new(),
    })
}

/// The first day of the zone `tz` that `project` has data of at `now`; none
/// without any. The daily tables know when their days began.
///
/// # Errors
/// The days of the project cannot be listed or read, or an invalid zone.
pub(crate) async fn first_day(
    q: &QueryEngine,
    project: &str,
    tz: &str,
    now: DateTime<Utc>,
) -> Result<Option<NaiveDate>> {
    let first = q.first_day(project).await?;
    let Some(day) = first.filter(|_| tz != "UTC") else {
        return Ok(first);
    };
    // A UTC day holds the end of one day of the zone and the start of the
    // next: the first moment says which.
    let sql = if day > openlens_query::last_closed(now) {
        format!(
            "SELECT date_part('epoch', min(timestamp)) AS secs FROM events WHERE date = '{day}'"
        )
    } else {
        format!(
            "SELECT date_part('epoch', min(first_ts)) AS secs FROM person_day WHERE date = '{day}'"
        )
    };
    let rows = q.sql(project, &sql).await?.rows;
    let secs = rows.first().map_or(0.0, |r| float(r, "secs")) as i64;
    let zone = zone(tz)?;
    // Not rolled up yet: its UTC day.
    Ok(DateTime::from_timestamp(secs, 0)
        .filter(|_| secs > 0)
        .map_or(first, |t| Some(t.with_timezone(&zone).date_naive())))
}

/// The users seen since the reader's midnight, for a board that reads whole
/// days; none for another window. It reads the open day only.
///
/// # Errors
/// A failed query, or an invalid zone.
pub(crate) async fn today(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    people: &People<'_>,
) -> Result<Option<Today>> {
    if !matches!(f.window, Window::Whole { .. }) {
        return Ok(None);
    }
    let zone = zone(&f.tz)?;
    let day = people.now.with_timezone(&zone).date_naive();
    let start = whole_seconds_up(people.now - start_of(zone, day)).max(1);
    let sql = format!(
        "SELECT count(DISTINCT distinct_id) AS n FROM {} WHERE {USER}",
        people.rows_in(f, Span { start, end: 0 })?
    );
    let rows = q.sql(project, &sql).await?.rows;
    Ok(Some(Today {
        day: day.to_string(),
        users: rows.first().map_or(0, |r| int(r, "n")),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn day(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    /// Both periods have the same number of whole days and touch, also when
    /// a clock changes in one of them, and the last one ends as today starts.
    #[test]
    fn both_periods_are_whole_days_that_touch() {
        for (tz, now) in [
            ("UTC", "2026-12-30T10:00:00Z"),
            ("Europe/Paris", "2026-11-10T09:00:00Z"),
            ("Europe/Paris", "2026-12-01T23:30:00Z"),
            ("America/Los_Angeles", "2026-03-20T03:00:00Z"),
            ("Pacific/Auckland", "2026-10-15T12:00:00Z"),
        ] {
            let now = at(now);
            let z = zone(tz).unwrap();
            let today = now.with_timezone(&z).date_naive();
            for days in [DAYS, 7] {
                let r = whole(tz, days, Some(day("2020-01-01")), now).unwrap();
                let local = |secs: i64| (now - chrono::Duration::seconds(secs)).with_timezone(&z);
                let (start, middle, end) = (
                    local(r.previous.start),
                    local(r.current.start),
                    local(r.current.end),
                );
                assert_eq!(r.previous.end, r.current.start, "{tz}");
                for t in [start, middle, end] {
                    assert_eq!(t.time(), chrono::NaiveTime::MIN, "{tz}");
                }
                assert_eq!(end.date_naive(), today, "{tz}");
                let n = i64::from(days);
                assert_eq!((today - middle.date_naive()).num_days(), n);
                assert_eq!((middle.date_naive() - start.date_naive()).num_days(), n);
                assert_eq!(r.window.days, n);
                assert_eq!(r.window.label, format!("Last {n} days"));
                assert!(r.window.until.is_some() && r.compared());
            }
        }
    }

    #[test]
    fn young_data_starts_the_period_and_is_not_compared() {
        let now = at("2026-12-30T10:00:00Z");
        let of = |first: &str| whole("UTC", DAYS, Some(day(first)), now).unwrap();
        let first_day = of("2026-12-30");
        assert_eq!(first_day.window.label, "Today so far");
        assert_eq!((first_day.window.days, first_day.current.end), (1, 0));
        assert!(first_day.window.until.is_none() && !first_day.compared());

        let young = of("2026-12-20");
        assert_eq!(young.window.label, "Since 2026-12-20");
        assert_eq!(young.window.days, 10);
        assert!(young.window.until.is_some() && !young.compared());

        // Four weeks, but not the four before them.
        let month = of("2026-11-20");
        assert_eq!(month.window.label, "Last 28 days");
        assert!(!month.compared());
        assert!(!of("2026-11-05").compared(), "one day short");
        assert!(of("2026-11-04").compared());
        // The day it says for the comparison is the first with one.
        for first in ["2026-12-30", "2026-12-20", "2026-11-05"] {
            let from = of(first).window.compares_from.unwrap();
            let on = |d: NaiveDate| {
                let now = d.and_time(chrono::NaiveTime::MIN).and_utc();
                whole("UTC", DAYS, Some(day(first)), now).unwrap()
            };
            assert!(on(day(&from)).compared(), "{first}: {from}");
            assert!(on(day(&from)).window.compares_from.is_none());
            assert!(!on(day(&from) - chrono::Duration::days(1)).compared());
        }
        // No data at all.
        let none = whole("UTC", DAYS, None, now).unwrap();
        assert_eq!(none.window.label, "Last 28 days");
        assert!(!none.compared() && none.window.compares_from.is_none());
    }

    #[test]
    fn a_query_names_its_window_and_a_link_keeps_it() {
        let now = at("2026-12-30T10:00:00Z");
        let of = |w: Option<&str>| Window::of_query(w, (None, None, None), "UTC", now).unwrap();
        assert_eq!(of(None), Window::DEFAULT_PAGE);
        assert_eq!(of(Some("28d")), Window::DEFAULT_PAGE);
        assert_eq!(of(Some("fixed")), Window::Fixed);
        assert_eq!(of(Some("release")), Window::Rolling);
        for w in [
            Window::Rolling,
            Window::Whole { days: 7 },
            Window::DEFAULT_PAGE,
        ] {
            assert_eq!(of(w.in_query()), w);
        }
        // A release or dates win over it.
        let since = Window::of_query(Some("7d"), (Some("v1"), None, None), "UTC", now);
        assert!(matches!(since, Ok(Window::Since { release }) if release == "v1"));
    }
}
