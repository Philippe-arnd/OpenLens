//! The board's window (D-161, D-373): the board pages read their period
//! blocks (sessions, tasks, errors, the daily active series, features and
//! roles) over the last 28 whole days ([`crate::Window::Whole`]), and compare
//! them with the 28 before. The **last 7 × 24 hours**, the default before
//! that, are still there when asked for ([`window`]).
//!
//! Releases are markers on that axis, not its unit: a project that deploys
//! on every merge has releases of a few minutes, and a window "since the
//! current release" (D-055, which this replaces) was near empty after each
//! deploy. The releases of the environment first seen in the window, once
//! they went out ([`marker_state`]), are listed with it
//! ([`BoardWindow::releases_in_window`]) and drawn on the daily chart.
//!
//! Alerts, goals, the digest and Ask keep the fixed windows
//! ([`Window::Fixed`]). A board page or the API may also ask for a date
//! range or one release instead (#513, D-060, [`crate::board_range`]).
//! Drift (D-070) still reads the current release ([`current_release`]).

use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};

use super::*;
use crate::releases::{Release, State, Traffic};

/// The rolling window, in days of 24 hours (D-161, as D-149).
pub const DAYS: i64 = 7;
/// The longest window since one release, in days (D-060).
pub const MAX_DAYS: i64 = 90;

pub(crate) const DAY: i64 = 86_400;

/// The numbers compared between the window and the period before it.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Period {
    /// Distinct users with an event in the period (identified ones, as
    /// the user KPIs count them).
    pub users: i64,
    /// Session numbers of the period.
    pub sessions: Sessions,
}

/// A release first seen in the board's window: a marker on its daily
/// chart (D-161).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ReleaseMarker {
    /// The release.
    pub release: String,
    /// Its first event in the environment, in the reader's zone
    /// (`YYYY-MM-DD HH:MM`, as `releases.list` writes it).
    pub first_seen: String,
}

/// The board's window and its comparison (D-161, D-060).
#[derive(Debug, Clone, Default, Serialize)]
pub struct BoardWindow {
    /// The release a window asked with `since` reads (D-060); none for
    /// any other window.
    pub release: Option<String>,
    /// When the window starts (UTC, `YYYY-MM-DD HH:MM`).
    pub since: String,
    /// When it ends (UTC, `YYYY-MM-DD HH:MM`); none: now (D-060).
    pub until: Option<String>,
    /// Its length in days, rounded up.
    pub days: i64,
    /// The release is at least as old as the longest window (90 days),
    /// which the window was cut to.
    pub capped: bool,
    /// As shown: "Last 28 days", "Since v1.2 (5 days)" or a date range.
    pub label: String,
    /// The window's numbers.
    pub current: Period,
    /// The same length just before the window; none when the data do not go
    /// back that far (D-373).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous: Option<Period>,
    /// Without a comparison because the data are too young: the first day
    /// (`YYYY-MM-DD`) that has one (#1316).
    #[serde(skip)]
    pub compares_from: Option<String>,
    /// The relative change of the users between the two, with anonymous users
    /// only: both numbers are then averages rounded to whole people, and it is
    /// made before that (D-322).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub users_change: Option<f64>,
    /// The environment's releases a window can be asked since, newest
    /// first (`releases.list`): the board page's picker (D-060).
    pub releases: Vec<String>,
    /// The environment's releases first seen in the window that went out
    /// (live, superseded or rolled back; not a canary still rolling out),
    /// oldest first: the markers on the daily chart (D-161). From the
    /// release states the window already reads, no query of their own.
    pub releases_in_window: Vec<ReleaseMarker>,
    /// What a date range or a past release read (D-061): days from the
    /// rollups and from the events, bytes and a rough time; none for the
    /// default window.
    pub estimate: Option<crate::Estimate>,
}

/// A window with the spans its queries read.
#[derive(Debug, Clone)]
pub(crate) struct Resolved {
    /// What the board returns (the periods are filled by the board).
    pub window: BoardWindow,
    /// From the window's start to its end (now, but for a past range or
    /// release).
    pub current: Span,
    /// The same length before it; empty when there is nothing to compare
    /// with ([`Resolved::compared`]).
    pub previous: Span,
    /// The environment's [`NEWEST`] newest releases, newest first.
    pub newest: Vec<ReleaseMarker>,
}

impl Resolved {
    /// Whether the data go back as far as the period before the window.
    pub(crate) fn compared(&self) -> bool {
        self.previous.start > self.previous.end
    }
}

/// How many of the newest releases a board names.
pub(crate) const NEWEST: usize = 5;

/// The window of the period blocks `f` asks for at `now`; none: the
/// fixed windows. The rolling window and a past release's need no
/// release filter: a board filtered on one release already reads that
/// release, and keeps the fixed windows (D-055). Whole days and a date range
/// apply with any filter (D-060, D-373).
///
/// # Errors
/// A failed query, an invalid time zone, a range that is not allowed or
/// a release the environment does not show.
pub(crate) async fn resolve(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    now: DateTime<Utc>,
) -> Result<Option<Resolved>> {
    let states = crate::releases::traffic(q, project, &f.tz, Some(&f.environment));
    resolve_with((q, project), states, f, now).await
}

/// [`resolve`] with the releases that `states` reads, asked for only by a
/// window that needs them: a board gives those it keeps (D-266).
pub(crate) async fn resolve_with(
    (q, project): (&QueryEngine, &str),
    states: impl Future<Output = Result<Traffic>>,
    f: &Filters,
    now: DateTime<Utc>,
) -> Result<Option<Resolved>> {
    // A range is checked before any query runs.
    let range = match &f.window {
        Window::Fixed => return Ok(None),
        Window::Rolling | Window::Since { .. } if f.release.is_some() => return Ok(None),
        Window::Range { from, to } => Some(crate::board_range::range(&f.tz, *from, *to, now)?),
        Window::Whole { days } => {
            let first = crate::period::first_day(q, project, &f.tz, now).await?;
            Some(crate::period::whole(&f.tz, *days, first, now)?)
        }
        Window::Rolling | Window::Since { .. } => None,
    };
    // The release states (D-049): the picker, a past release's bounds and
    // the markers, all from this one read.
    let rs = states.await?.releases(&[], &[]);
    let mut r = match (range, &f.window) {
        (Some(r), _) => r,
        (None, Window::Since { release }) => {
            crate::board_range::since(&rs.releases, &f.environment, &f.tz, release, now)?
        }
        (None, _) => window(now),
    };
    // `releases` lists them newest first.
    let ours = || {
        rs.releases
            .iter()
            .filter(|x| x.environment == f.environment)
    };
    r.window.releases = ours().map(|x| x.release.clone()).collect();
    r.newest = ours().take(NEWEST).map(marker).collect();
    r.window.releases_in_window = markers(&rs.releases, &f.environment, &f.tz, r.current, now);
    Ok(Some(r))
}

fn marker(r: &Release) -> ReleaseMarker {
    ReleaseMarker {
        release: r.release.clone(),
        first_seen: r.first_seen.clone(),
    }
}

/// Whether a release in `state` counts as one that went out, for a
/// marker: it reached the environment's users (live, or replaced since,
/// or rolled back), unlike a canary still rolling out or a deploy with no
/// traffic.
pub(crate) fn marker_state(state: State) -> bool {
    matches!(state, State::Live | State::Superseded | State::RolledBack)
}

/// The releases of `environment` in `releases` (times in `tz`) first seen
/// in the span `s` at `now` and that went out, oldest first (D-161).
pub(crate) fn markers(
    releases: &[Release],
    environment: &str,
    tz: &str,
    s: Span,
    now: DateTime<Utc>,
) -> Vec<ReleaseMarker> {
    let (from, to) = (
        now - Duration::seconds(s.start),
        now - Duration::seconds(s.end),
    );
    let mut out: Vec<(DateTime<Utc>, ReleaseMarker)> = releases
        .iter()
        .filter(|r| r.environment == environment && marker_state(r.state))
        .filter_map(|r| Some((parse_local(&r.first_seen, tz)?, r)))
        .filter(|(t, _)| *t >= from && *t <= to)
        .map(|(t, r)| (t, marker(r)))
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.release.cmp(&b.1.release)));
    out.into_iter().map(|(_, m)| m).collect()
}

/// The current release of `environment` and its first event: the newest
/// live release, or the newest rolling out when none is live. `tz` is the
/// zone `releases` wrote its times in. Drift reads it (D-070).
pub(crate) fn current_release(
    releases: &[Release],
    environment: &str,
    tz: &str,
) -> Option<(String, DateTime<Utc>)> {
    let newest = |state: State| {
        releases
            .iter()
            .filter(|r| r.environment == environment && r.state == state)
            .filter_map(|r| Some((r.release.clone(), parse_local(&r.first_seen, tz)?)))
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)))
    };
    newest(State::Live).or_else(|| newest(State::RollingOut))
}

/// A `YYYY-MM-DD HH:MM` wall-clock time of the zone `tz` (UTC when it is
/// not a zone), as UTC; the earlier one when the clock was set back.
pub(crate) fn parse_local(s: &str, tz: &str) -> Option<DateTime<Utc>> {
    let naive = NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").ok()?;
    let zone = tz.parse::<chrono_tz::Tz>().unwrap_or(chrono_tz::UTC);
    zone.from_local_datetime(&naive)
        .earliest()
        .map(|t| t.with_timezone(&Utc))
}

/// `d` in whole seconds, rounded up: a span of that many seconds before
/// `now` starts at or before the instant `d` before it (#568).
pub(crate) fn whole_seconds_up(d: Duration) -> i64 {
    let whole = d.num_seconds();
    whole + i64::from(d > Duration::seconds(whole))
}

/// The rolling window at `now`: the last [`DAYS`] × 24 hours against the
/// [`DAYS`] × 24 hours before, whatever the releases (D-161). The same
/// span as the fixed 7-day sessions block, so the portfolio's week
/// (D-149) needs no read of its own.
pub(crate) fn window(now: DateTime<Utc>) -> Resolved {
    let len = DAYS * DAY;
    Resolved {
        window: BoardWindow {
            since: (now - Duration::seconds(len))
                .format("%Y-%m-%d %H:%M")
                .to_string(),
            days: DAYS,
            label: format!("Last {DAYS} days"),
            ..BoardWindow::default()
        },
        current: Span::days(DAYS),
        previous: Span {
            start: 2 * len,
            end: len,
        },
        newest: Vec::new(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A fixed clock (#693): a second before midnight UTC on the day Paris
    /// leaves summer time, never the system's.
    fn clock() -> DateTime<Utc> {
        at("2026-10-25T23:59:59.400Z")
    }

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s)
            .map(|t| t.with_timezone(&Utc))
            .unwrap_or_default()
    }

    pub(crate) fn rel(name: &str, env: &str, state: State, first_seen: &str) -> Release {
        Release {
            release: name.into(),
            environment: env.into(),
            state,
            share: 0.0,
            first_seen: first_seen.into(),
            last_seen: String::new(),
            users: 1,
            users_change: None,
            all_visitors: 1,
            events: 1,
            staging_secs: None,
            staged_as: None,
            deployed_at: None,
            deploy: None,
            finding: None,
            runtime: None,
            changes: None,
        }
    }

    #[test]
    fn the_newest_live_release_of_the_environment_starts_the_window() {
        let rs = [
            rel("v1", "production", State::Superseded, "2026-01-01 10:00"),
            rel("v2", "production", State::Live, "2026-01-05 10:00"),
            rel("v3", "production", State::RollingOut, "2026-01-08 10:00"),
            rel("v9", "staging", State::Live, "2026-01-09 10:00"),
        ];
        let (name, start) = current_release(&rs, "production", "UTC").unwrap_or_default();
        assert_eq!(name, "v2", "live wins over a newer canary");
        assert_eq!(
            start.format("%Y-%m-%d %H:%M").to_string(),
            "2026-01-05 10:00"
        );
        // Nothing live: the newest rolling out.
        let rs = [
            rel("v1", "production", State::RolledBack, "2026-01-01 10:00"),
            rel("v2", "production", State::RollingOut, "2026-01-03 10:00"),
            rel("v3", "production", State::RollingOut, "2026-01-06 10:00"),
        ];
        assert_eq!(
            current_release(&rs, "production", "UTC").map(|x| x.0),
            Some("v3".into())
        );
        assert!(current_release(&rs, "staging", "UTC").is_none());
        // Times written in the reader's zone are read back as UTC.
        let rs = [rel("v1", "production", State::Live, "2026-01-05 10:00")];
        let paris = current_release(&rs, "production", "Europe/Paris").unwrap_or_default();
        assert!(
            paris.1
                < current_release(&rs, "production", "UTC")
                    .unwrap_or_default()
                    .1
        );
    }

    #[test]
    fn the_window_is_the_last_7_days_against_the_7_before() {
        let now = clock();
        let w = window(now);
        assert_eq!(w.current, Span::days(DAYS));
        assert_eq!(w.previous.end, w.current.start);
        assert_eq!(
            w.previous.start - w.previous.end,
            w.current.start - w.current.end
        );
        assert!(w.window.release.is_none());
        assert_eq!(w.window.label, "Last 7 days");
    }

    #[test]
    fn markers_are_the_releases_that_went_out_in_the_window() {
        let now = at("2026-01-20T12:00:00Z");
        let rs = [
            rel("v1", "production", State::Superseded, "2026-01-01 10:00"),
            rel("v3", "production", State::Live, "2026-01-18 10:00"),
            rel("v2", "production", State::Superseded, "2026-01-15 09:00"),
            rel("v4", "production", State::RollingOut, "2026-01-20 11:00"),
            rel("v2b", "production", State::RolledBack, "2026-01-16 09:00"),
            rel("v9", "staging", State::Live, "2026-01-19 10:00"),
        ];
        let m = markers(&rs, "production", "UTC", Span::days(DAYS), now);
        let names: Vec<&str> = m.iter().map(|m| m.release.as_str()).collect();
        // Oldest first; not v1 (before the window), not the canary v4,
        // not another environment's.
        assert_eq!(names, ["v2", "v2b", "v3"]);
        // A past span holds only its own.
        let past = Span {
            start: 5 * DAY,
            end: 3 * DAY,
        };
        let m = markers(&rs, "production", "UTC", past, now);
        assert_eq!(
            m.iter().map(|m| m.release.as_str()).collect::<Vec<_>>(),
            ["v2b"]
        );
    }
}
