//! The three errors that hit the most sessions of the board's period
//! (#1313), each with one fact: the release it is new in, the one it is
//! there since, or the last day it was seen.
//!
//! They come from the stored `$error` events and are kept with the long
//! numbers of the board ([`Long`]): the text of an error is in no daily
//! table (D-026).

use std::cmp::Reverse;

use chrono::{DateTime, NaiveDate};

use super::*;
use crate::board_window::{ReleaseMarker, Resolved, parse_local};
use crate::errors::FINGERPRINT;
use crate::releases::WINDOW_DAYS;

/// How many errors the board names.
const TOP: usize = 3;

/// The most frequent errors of the period, and all the sessions with one.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct TopErrors {
    /// The sessions with at least one error, of any group.
    pub sessions: i64,
    /// The groups with the most sessions, three at most.
    pub groups: Vec<TopError>,
}

/// One of the most frequent errors.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TopError {
    /// Its group, as [`ErrorGroup::fingerprint`].
    pub fingerprint: String,
    /// One real message of the period.
    pub message: String,
    /// The feature or page where the most sessions had it.
    pub place: String,
    /// The sessions of the period that had it.
    pub sessions: i64,
    /// What to know of it; none when no release says it.
    pub fact: Option<ErrorFact>,
}

/// When an error came or was last seen, among the events still stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum ErrorFact {
    /// The latest release has traffic, and not this error.
    LastSeen {
        /// The last day it was seen, for the reader (`YYYY-MM-DD`).
        day: String,
        /// The latest release.
        not_in: String,
    },
    /// The first release with it came out in the period.
    NewIn {
        /// That release.
        release: String,
    },
    /// The first release with it came out before the period.
    Since {
        /// That release.
        release: String,
    },
    /// It was there in the oldest release read, and events before are not
    /// read.
    SinceBefore {
        /// The first day read, for the reader (`YYYY-MM-DD`).
        day: String,
    },
}

impl ErrorFact {
    /// It in words.
    #[must_use]
    pub fn words(&self) -> String {
        match self {
            Self::LastSeen { day, .. } => format!("Last seen on {day}"),
            Self::NewIn { release } => format!("New in {release}"),
            Self::Since { release } => format!("Since {release}"),
            Self::SinceBefore { day } => format!("Since before {day}"),
        }
    }
}

/// An error in one release, or without any, in seconds since 1970.
#[derive(Debug, Clone)]
struct Seen {
    release: Option<String>,
    first: i64,
    last: i64,
}

/// What the releases of the environment say of an error.
struct Known<'a> {
    /// Those with traffic, the newest first.
    releases: &'a [String],
    /// When some of them came out: all those of the period among them.
    came: Vec<(&'a str, DateTime<Utc>)>,
    /// The period.
    period: (DateTime<Utc>, DateTime<Utc>),
    /// The first day read, when the data go further back.
    cut: Option<NaiveDate>,
    zone: chrono_tz::Tz,
}

impl Known<'_> {
    fn fact(&self, seen: &[Seen]) -> Option<ErrorFact> {
        let nth = |s: &Seen| {
            let r = s.release.as_ref()?;
            self.releases.iter().position(|x| x == r)
        };
        if let Some(latest) = self.releases.first()
            // An error of a server can name releases that no visitor had.
            && seen.iter().any(|s| nth(s).is_some())
            && seen.iter().all(|s| nth(s) != Some(0))
        {
            let last = seen.iter().map(|s| s.last).max()?;
            let day = DateTime::from_timestamp(last, 0)?.with_timezone(&self.zone);
            return Some(ErrorFact::LastSeen {
                day: day.date_naive().to_string(),
                not_in: latest.clone(),
            });
        }
        // The oldest release it was seen in: an old tab can send it after a
        // newer one did.
        let first = seen
            .iter()
            .filter(|s| s.release.is_some())
            .max_by_key(|s| (nth(s).unwrap_or(usize::MAX), Reverse(s.first)))?;
        // It was there before the app named its releases.
        if seen
            .iter()
            .any(|s| s.release.is_none() && s.first < first.first)
        {
            return None;
        }
        let release = first.release.clone()?;
        if let Some(day) = self.cut {
            match nth(first) {
                Some(n) if n + 1 < self.releases.len() => {}
                Some(_) => {
                    return Some(ErrorFact::SinceBefore {
                        day: day.to_string(),
                    });
                }
                // Not one of the releases read: nothing says when it came.
                None => return None,
            }
        }
        let new = self
            .came
            .iter()
            .any(|(r, at)| *r == release.as_str() && *at >= self.period.0 && *at <= self.period.1);
        Some(if new {
            ErrorFact::NewIn { release }
        } else {
            ErrorFact::Since { release }
        })
    }
}

/// The groups with the most sessions in the window `w`, under the filters
/// `f`. What each says of the releases is read over the whole environment and
/// up to now, whatever the role and the release asked for.
///
/// # Errors
/// A failed query, or an invalid filter.
pub(crate) async fn read(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    src: &str,
    w: &Resolved,
    now: DateTime<Utc>,
) -> Result<Vec<TopError>> {
    let ago = |secs: i64| now - Duration::seconds(secs);
    // As far back as the releases are read.
    let start = Span::days(WINDOW_DAYS).start.max(w.current.start);
    let everyone = Filters {
        role: None,
        release: None,
        ..f.clone()
    };
    let read = everyone.clause_span(Span { start, end: 0 }, now)?;
    // The period on its own (`h`): its days are read for the sessions and the
    // places, and all of them for the releases alone.
    let here = f.clause_span(w.current, now)?;
    let sql = format!(
        "WITH e AS (SELECT timestamp, nullif(release, '') AS release, \
           error_message AS msg, error_source AS source \
           FROM {src} WHERE {read} AND event = '$error'), \
         g AS (SELECT timestamp, release, {FINGERPRINT} AS fp \
           FROM (SELECT timestamp, release, coalesce(msg, '(no message)') AS msg, source FROM e) AS x), \
         h AS (SELECT session_id, place, msg, {FINGERPRINT} AS fp \
           FROM (SELECT session_id, coalesce(feature, path, '?') AS place, \
             coalesce(error_message, '(no message)') AS msg, error_source AS source \
             FROM {src} WHERE {here} AND event = '$error' AND session_id IS NOT NULL) AS y), \
         t AS (SELECT fp, min(msg) AS sample, count(DISTINCT session_id) AS sessions \
           FROM h GROUP BY fp ORDER BY sessions DESC, fp LIMIT {TOP}), \
         p AS (SELECT fp, place, count(DISTINCT session_id) AS n FROM h GROUP BY fp, place), \
         b AS (SELECT fp, place, row_number() OVER (PARTITION BY fp ORDER BY n DESC, place) AS rk FROM p), \
         r AS (SELECT fp, release, CAST(date_part('epoch', min(timestamp)) AS BIGINT) AS first, \
           CAST(date_part('epoch', max(timestamp)) AS BIGINT) AS last FROM g GROUP BY fp, release) \
         SELECT t.fp AS fp, t.sample AS sample, t.sessions AS sessions, b.place AS place, \
           r.release AS release, r.first AS first, r.last AS last \
         FROM t JOIN b ON b.fp = t.fp JOIN r ON r.fp = t.fp WHERE b.rk = 1 \
         ORDER BY sessions DESC, fp, last DESC"
    );
    let (rows, oldest) = futures::join!(q.sql(project, &sql), q.first_day(project));
    let zone = board_range::zone(&f.tz)?;
    let came = |m: &ReleaseMarker| parse_local(&m.first_seen, &f.tz);
    let known = Known {
        releases: &w.window.releases,
        came: w
            .newest
            .iter()
            .chain(&w.window.releases_in_window)
            .filter_map(|m| Some((m.release.as_str(), came(m)?)))
            .collect(),
        period: (ago(w.current.start), ago(w.current.end)),
        cut: oldest?
            .filter(|day| *day < ago(start).date_naive())
            .map(|_| ago(start).with_timezone(&zone).date_naive()),
        zone,
    };
    let mut groups: Vec<(TopError, Vec<Seen>)> = Vec::new();
    for r in &rows?.rows {
        let fingerprint = text(r, "fp").unwrap_or_default();
        let seen = Seen {
            release: text(r, "release"),
            first: int(r, "first"),
            last: int(r, "last"),
        };
        match groups.last_mut().filter(|g| g.0.fingerprint == fingerprint) {
            Some((_, all)) => all.push(seen),
            None => groups.push((
                TopError {
                    fingerprint,
                    message: text(r, "sample").unwrap_or_default(),
                    place: text(r, "place").unwrap_or_default(),
                    sessions: int(r, "sessions"),
                    fact: None,
                },
                vec![seen],
            )),
        }
    }
    Ok(groups
        .into_iter()
        .map(|(group, seen)| TopError {
            fact: known.fact(&seen),
            ..group
        })
        .collect())
}

impl TopErrors {
    /// `groups`, out of the sessions with an error among `sessions`.
    pub(crate) fn of(mut groups: Vec<TopError>, sessions: &Sessions) -> Self {
        let all = (sessions.error_rate * sessions.count as f64).round() as i64;
        // The groups can have been read up to an hour before or after.
        for g in &mut groups {
            g.sessions = g.sessions.min(all);
        }
        Self {
            sessions: all,
            groups,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(n: i64) -> DateTime<Utc> {
        DateTime::<Utc>::UNIX_EPOCH + Duration::days(20_000 + n)
    }

    fn seen(release: &str, first: i64, last: i64) -> Seen {
        Seen {
            release: (!release.is_empty()).then(|| release.to_owned()),
            first: day(first).timestamp(),
            last: day(last).timestamp(),
        }
    }

    /// v1, v2 and v3 came out on the days 0, 20 and 50; the period is the
    /// days 40 to 68.
    fn fact(all: &[Seen], cut: Option<i64>) -> Option<String> {
        let releases = ["v3", "v2", "v1"].map(str::to_owned);
        let known = Known {
            releases: &releases,
            came: vec![("v3", day(50)), ("v2", day(20)), ("v1", day(0))],
            period: (day(40), day(68)),
            cut: cut.map(|n| day(n).date_naive()),
            zone: chrono_tz::UTC,
        };
        known.fact(all).map(|f| f.words())
    }

    #[test]
    fn the_fact_is_the_oldest_release_or_the_last_day() {
        let said = |all: &[Seen]| fact(all, None).unwrap();
        let everywhere = [seen("v3", 50, 60), seen("v2", 20, 49), seen("v1", 5, 19)];
        assert_eq!(said(&everywhere), "Since v1");
        assert_eq!(said(&everywhere[..2]), "Since v2");
        assert_eq!(said(&everywhere[..1]), "New in v3");
        let day = day(49).date_naive();
        assert_eq!(said(&everywhere[1..]), format!("Last seen on {day}"));
        // An old tab sends it after the newer release did.
        let tab = [seen("v2", 30, 60), seen("v3", 51, 60), seen("v1", 55, 55)];
        assert_eq!(said(&tab), "Since v1");
    }

    #[test]
    fn nothing_is_said_that_the_events_do_not_tell() {
        let cut = day(-10).date_naive();
        let old = [seen("v1", -9, 60), seen("v3", 51, 60)];
        assert_eq!(
            fact(&old, Some(-10)).unwrap(),
            format!("Since before {cut}")
        );
        // It came with a release that the events hold from its first day.
        assert_eq!(
            fact(&[seen("v2", 21, 60), seen("v3", 51, 60)], Some(-10)).unwrap(),
            "Since v2"
        );
        // Before the app named its releases, or in a release of a server.
        assert!(fact(&[seen("", 1, 30), seen("v3", 51, 60)], None).is_none());
        assert!(fact(&[seen("", 1, 60)], None).is_none());
        assert_eq!(fact(&[seen("api-7", 1, 60)], None).unwrap(), "Since api-7");
        assert!(fact(&[seen("api-7", 1, 60)], Some(-10)).is_none());
    }
}
