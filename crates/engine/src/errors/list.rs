//! The errors of a period as lists (`errors.list`): the groups, the share of
//! the sessions with an error day by day against the period before, and the
//! newest release, so that a reader can tell the errors seen since it from
//! those that were not.
//!
//! The sessions come from `session_day` for the days that are over (D-041),
//! whatever the feature map each was rolled up with: an error is one with
//! any map. The groups come from the `$error` events, the only place with a
//! message.
//!
//! The sessions of a period are those of its whole days, the last one being
//! yesterday, and today is apart. The groups also hold those of today: an
//! error of this morning is one to see.

use std::collections::HashMap;

use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;
use serde_json::{Map, Value};

use super::context::{AboutError, Browser, Groups, Watch, only};
use super::{ErrorGroup, FailedRequests, Origin, Sort, events_sql, failed_in, groups_in, having};
use crate::board_detail::role_of;
use crate::board_range::{start_of, zone};
use crate::board_sessions::{SessionRows, task_of};
use crate::ranges::Range;
use crate::{EngineError, Filters, Result, Span, UnreadReason, board_curves, float, int, text};

/// The periods that can be read, in days.
pub const PERIODS: [i64; 3] = [7, 28, 90];
/// The period read when none is asked for.
pub const DEFAULT_DAYS: i64 = 28;
/// How far back the first time of a group is looked for, in days.
pub const FIRST_SEEN_DAYS: i64 = 90;
/// Seconds in a day.
const DAY: i64 = 86_400;

/// What to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ask {
    /// The groups raised in the browser, on a server, or all.
    pub origin: Origin,
    /// One of [`PERIODS`].
    pub days: i64,
    /// The order of the groups.
    pub sort: Sort,
}

impl Default for Ask {
    fn default() -> Self {
        Self {
            origin: Origin::All,
            days: DEFAULT_DAYS,
            sort: Sort::Users,
        }
    }
}

/// The sessions of some days, and those with an error.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Share {
    /// First day, `YYYY-MM-DD` in the reader's zone.
    pub from: String,
    /// Last day, included.
    pub to: String,
    /// Sessions that started on these days.
    pub sessions: i64,
    /// Of those, the ones with at least one error.
    pub errored: i64,
    /// `errored` ÷ `sessions`; none without a session.
    pub error_rate: Option<f64>,
    /// The 95% range of `error_rate`.
    pub error_range: Option<Range>,
}

/// The sessions with an error over the period.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Sessions {
    /// The whole period.
    pub period: Share,
    /// As many days before it.
    pub previous: Share,
    /// Today so far, in neither.
    pub today: Share,
    /// The period in points, the oldest first: a point is a day, or a week
    /// over 90 days (the first one is then what is left of the period).
    pub series: Vec<Share>,
    /// The period before in as many points.
    pub previous_series: Vec<Share>,
}

/// The newest release of the environment.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NewestRelease {
    /// Its name.
    pub release: String,
    /// Its first event (UTC).
    pub first_seen: String,
    /// The sessions it had since.
    pub sessions: i64,
}

/// One error group of the list.
#[derive(Debug, Clone, Serialize)]
pub struct ListedError {
    /// The group. Its `first_seen` looks back [`FIRST_SEEN_DAYS`] days, over
    /// every role and release of the environment.
    #[serde(flatten)]
    pub group: ErrorGroup,
    /// The group was already there on the first day that was read: it is
    /// older than `first_seen` says, or as old.
    pub first_seen_before: bool,
    /// Whether it was seen since the first event of the newest release; none
    /// without a release.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seen_since_release: Option<bool>,
    /// Where its latest stack comes from in the source, when the maps of its
    /// release are stored.
    pub original: Option<openlens_errors::Original>,
    /// The browsers of its sessions, the most sessions first. A server error
    /// has those of the sessions it was sent with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browsers: Option<Vec<Browser>>,
    /// Its latest recorded sessions, [`super::context::WATCH_MAX`] at most.
    pub watch: Vec<Watch>,
    /// The open next action about it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<AboutError>,
    /// What to give a coding agent to have it repaired
    /// ([`super::context::agent_text`]).
    pub agent_text: String,
}

/// A part of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// [`ErrorList::sessions`].
    Sessions,
    /// [`ErrorList::newest_release`].
    NewestRelease,
    /// The first time of a group before the period.
    FirstSeen,
    /// [`ErrorList::groups_total`].
    GroupsTotal,
    /// [`ErrorList::failed_requests`].
    FailedRequests,
    /// [`ListedError::browsers`].
    Browsers,
    /// [`ListedError::watch`].
    Watch,
    /// [`ListedError::action`].
    Action,
}

/// A part that could not be read: it is not in the answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Unread {
    /// Which one.
    pub part: Part,
    /// Why.
    pub reason: UnreadReason,
}

/// What `errors.list` returns.
#[derive(Debug, Clone, Serialize)]
pub struct ErrorList {
    /// Days of the period.
    pub days: i64,
    /// The groups listed: raised in the browser, on a server, or all.
    pub origin: Origin,
    /// Their order.
    pub sort: Sort,
    /// The groups, 20 at most.
    pub groups: Vec<ListedError>,
    /// How many groups there are, listed or not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub groups_total: Option<i64>,
    /// The sessions with an error, whatever its origin.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sessions: Option<Sessions>,
    /// The newest release; none when the app sends none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub newest_release: Option<NewestRelease>,
    /// The browser's failed requests, the interrupted ones apart (#971).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed_requests: Option<FailedRequests>,
    /// What could not be read (D-269).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<Unread>,
}

/// The days of a period and of the one before it.
struct Days {
    zone: chrono_tz::Tz,
    /// The first day of the period before.
    before: NaiveDate,
    /// The first day of the period.
    first: NaiveDate,
    /// Its last day: yesterday.
    last: NaiveDate,
    today: NaiveDate,
}

impl Days {
    fn at(tz: &str, days: i64, now: DateTime<Utc>) -> Result<Self> {
        let zone = zone(tz)?;
        let today = now.with_timezone(&zone).date_naive();
        let ago = |n: i64| {
            today
                .checked_sub_signed(Duration::days(n))
                .ok_or(EngineError::InvalidFilter("days"))
        };
        Ok(Self {
            zone,
            before: ago(2 * days)?,
            first: ago(days)?,
            last: ago(1)?,
            today,
        })
    }

    /// The span from the start of the day `d` to now.
    fn since(&self, d: NaiveDate, now: DateTime<Utc>) -> Span {
        until_now(start_of(self.zone, d), now)
    }
}

/// The span from `start` to now.
fn until_now(start: DateTime<Utc>, now: DateTime<Utc>) -> Span {
    Span {
        start: (now - start).num_seconds().max(0),
        end: 0,
    }
}

/// The midnight, UTC, that the day of `t` starts with.
fn midnight(t: DateTime<Utc>) -> DateTime<Utc> {
    t.date_naive().and_time(NaiveTime::MIN).and_utc()
}

/// The errors of `project` that `f` and `ask` keep, from the events: what is
/// on the disk beside them comes with the command, which keeps of
/// [`ListedError::watch`] the sessions that were recorded.
///
/// # Errors
/// A filter is refused, or the groups cannot be read. Any other part that
/// fails is named in [`ErrorList::unread`].
pub async fn read(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    ask: Ask,
) -> Result<ErrorList> {
    if !PERIODS.contains(&ask.days) {
        return Err(EngineError::InvalidFilter("days"));
    }
    // Whole seconds, so that a span starts on a midnight.
    let now = Utc::now();
    let now = DateTime::from_timestamp(now.timestamp(), 0).unwrap_or(now);
    let days = Days::at(&f.tz, ask.days, now)?;
    let src = crate::source(map);
    let span = days.since(days.first, now);
    let w = f.clause_span(span, now)?;
    let own = q.with_params(&f.params()?);
    let total_sql = format!(
        "{} SELECT count(*) AS n FROM (SELECT fp FROM g GROUP BY fp{}) AS t",
        events_sql(&src, &w),
        having(ask.origin)
    );
    let beside = beside(q, project, map, &src, f, &days, now);
    let (groups, total, failed, (sessions, newest)) = futures::join!(
        groups_in(&own, project, &src, &w, ask.origin, ask.sort),
        own.sql(project, &total_sql),
        failed_in(&own, project, &src, &w, span),
        beside,
    );
    let groups = groups?;
    let mut params = f.params()?;
    let about = only(&mut params, groups.iter().map(|(g, _)| g));
    // A page view can lack the role or the release of the error.
    let views = Filters {
        role: None,
        release: None,
        ..f.clone()
    };
    let views = views.clause_span(span, now)?;
    let context = async {
        let about = Groups {
            src: &src,
            w: &w,
            params,
            only: about?,
        };
        Ok::<_, EngineError>(futures::join!(
            about.browsers(q, project, &views),
            about.latest(q, project)
        ))
    };
    let (first, context) =
        futures::join!(first_seen(q, project, &src, f, &groups, span, now), context);
    let (browsers, latest) = match context {
        Ok(both) => both,
        Err(e) => {
            let why = e.to_string();
            (Err(e), Err(EngineError::Unread(why)))
        }
    };

    let mut unread = Vec::new();
    let total = total.map_err(EngineError::from);
    let total = kept(total, Part::GroupsTotal, &mut unread);
    let failed_requests = kept(failed, Part::FailedRequests, &mut unread);
    let sessions = kept(sessions, Part::Sessions, &mut unread);
    let newest = kept(newest, Part::NewestRelease, &mut unread).flatten();
    let first = kept(first, Part::FirstSeen, &mut unread).unwrap_or_default();
    let mut browsers = kept(browsers, Part::Browsers, &mut unread);
    let mut latest = kept(latest, Part::Watch, &mut unread).unwrap_or_default();
    let groups = groups
        .into_iter()
        .map(|(mut group, last_at)| {
            let seen = first.get(&group.fingerprint);
            if let Some(seen) = seen {
                group.first_seen.clone_from(&seen.at);
            }
            ListedError {
                first_seen_before: seen.is_some_and(|s| s.before),
                seen_since_release: newest.as_ref().map(|(_, at)| last_at >= *at),
                browsers: browsers
                    .as_mut()
                    .map(|b| b.remove(&group.fingerprint).unwrap_or_default()),
                watch: latest.remove(&group.fingerprint).unwrap_or_default(),
                group,
                original: None,
                action: None,
                agent_text: String::new(),
            }
        })
        .collect();
    Ok(ErrorList {
        days: ask.days,
        origin: ask.origin,
        sort: ask.sort,
        groups,
        groups_total: total.map(|t| t.rows.first().map_or(0, |r| int(r, "n"))),
        sessions,
        newest_release: newest.map(|(release, _)| release),
        failed_requests,
        unread,
    })
}

/// `r`, or none and its `part` in `unread`.
fn kept<T>(r: Result<T>, part: Part, unread: &mut Vec<Unread>) -> Option<T> {
    match r {
        Ok(v) => Some(v),
        Err(e) => {
            unread.push(Unread {
                part,
                reason: UnreadReason::of(&e),
            });
            None
        }
    }
}

/// The newest release with its first event, in seconds since 1970.
type Newest = Option<(NewestRelease, f64)>;

/// The sessions of the period and the newest release.
async fn beside(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    src: &str,
    f: &Filters,
    days: &Days,
    now: DateTime<Utc>,
) -> (Result<Sessions>, Result<Newest>) {
    // Days of UTC, whole: a session of another day of the reader's zone is
    // in none of the points.
    let span = until_now(midnight(start_of(days.zone, days.before)), now);
    let back = (span.start / DAY).max(crate::releases::WINDOW_DAYS) + 1;
    let rolled = match rolled_days(q, project, now, back).await {
        Ok(rolled) => rolled,
        // Every day can still be read from its events, but that is what
        // makes a large app slow: neither is given.
        Err(e) => {
            let reason = e.to_string();
            return (Err(e), Err(EngineError::Unread(reason)));
        }
    };
    let rows = SessionRows {
        src,
        role: role_of(map),
        task: task_of(None),
        rolled,
        now,
        completion: None,
    };
    futures::join!(
        sessions(q, project, f, &rows, days, span),
        newest(q, project, f, &rows)
    )
}

/// The closed days of the last `back` days that `session_day` gives,
/// whatever the map they were rolled up with: only the tasks depend on it.
async fn rolled_days(
    q: &QueryEngine,
    project: &str,
    now: DateTime<Utc>,
    back: i64,
) -> Result<Vec<NaiveDate>> {
    let last = openlens_query::last_closed(now);
    let since = (now - Duration::days(back)).date_naive();
    let sql = format!(
        "SELECT DISTINCT date FROM session_day WHERE date > '{since}' AND date <= '{last}'"
    );
    let mut days: Vec<NaiveDate> = q
        .sql(project, &sql)
        .await?
        .rows
        .iter()
        .filter_map(|r| NaiveDate::parse_from_str(&text(r, "date")?, "%Y-%m-%d").ok())
        .filter(|d| *d > since && *d <= last)
        .collect();
    days.sort_unstable();
    Ok(days)
}

async fn sessions(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    rows: &SessionRows<'_>,
    days: &Days,
    span: Span,
) -> Result<Sessions> {
    let q = q.with_params(&f.params()?);
    let daily = q.sql(project, &rows.daily_sql(f, span)?).await?;
    Ok(Sessions::of(&daily.rows, days))
}

impl Sessions {
    /// From rows of `date`, `sessions` and `errored`.
    fn of(rows: &[Map<String, Value>], days: &Days) -> Self {
        let counted: HashMap<String, (i64, i64)> = rows
            .iter()
            .filter_map(|r| Some((text(r, "date")?, (int(r, "sessions"), int(r, "errored")))))
            .collect();
        let share = |from: NaiveDate, to: NaiveDate| {
            let (mut sessions, mut errored) = (0, 0);
            for d in from.iter_days().take_while(|d| *d <= to) {
                let (n, bad) = counted.get(&d.to_string()).copied().unwrap_or_default();
                sessions += n;
                errored += bad;
            }
            Share {
                from: from.to_string(),
                to: to.to_string(),
                sessions,
                errored,
                error_rate: (sessions > 0).then_some(errored as f64 / sessions.max(1) as f64),
                error_range: Range::of(errored, sessions),
            }
        };
        let points = |from: NaiveDate, to: NaiveDate| -> Vec<Share> {
            let all: Vec<NaiveDate> = from.iter_days().take_while(|d| *d <= to).collect();
            // A point a day up to the longest daily curve, else a week.
            let long = all.len() as i64 > board_curves::MAX_DAYS;
            let mut out: Vec<Share> = all
                .rchunks(if long { 7 } else { 1 })
                .filter_map(|days| Some(share(*days.first()?, *days.last()?)))
                .collect();
            out.reverse();
            out
        };
        let end_before = days.first - Duration::days(1);
        Self {
            period: share(days.first, days.last),
            previous: share(days.before, end_before),
            today: share(days.today, days.today),
            series: points(days.first, days.last),
            previous_series: points(days.before, end_before),
        }
    }
}

/// The newest release of the environment, whatever the role and the release
/// asked for, with its sessions.
async fn newest(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    rows: &SessionRows<'_>,
) -> Result<Newest> {
    let all = Filters {
        role: None,
        release: None,
        ..f.clone()
    };
    let sql = rows.latest_sql(&all, Span::days(crate::releases::WINDOW_DAYS))?;
    let latest = q.with_params(&all.params()?).sql(project, &sql).await?;
    let Some((release, at)) = latest
        .rows
        .first()
        .and_then(|r| Some((text(r, "release")?, float(r, "first"))))
    else {
        return Ok(None);
    };
    let first = DateTime::from_timestamp(at as i64, 0).unwrap_or(rows.now);
    let its = Filters {
        release: Some(release.clone()),
        ..all
    };
    let sql = format!(
        "SELECT count(*) AS n FROM (SELECT session_id FROM {} GROUP BY session_id) AS s",
        rows.rows(&its, until_now(midnight(first), rows.now))?
    );
    let sessions = q.with_params(&its.params()?).sql(project, &sql).await?;
    Ok(Some((
        NewestRelease {
            release,
            first_seen: first.format("%Y-%m-%dT%H:%M:%S").to_string(),
            sessions: sessions.rows.first().map_or(0, |r| int(r, "n")),
        },
        at,
    )))
}

/// The first time a group was seen.
struct FirstSeen {
    at: String,
    /// It was there on the first day read.
    before: bool,
}

/// The first time each of `groups` was seen in the last [`FIRST_SEEN_DAYS`]
/// days, or since the start of the period `span` when it is longer.
async fn first_seen(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    groups: &[(ErrorGroup, f64)],
    span: Span,
    now: DateTime<Utc>,
) -> Result<HashMap<String, FirstSeen>> {
    if groups.is_empty() {
        return Ok(HashMap::new());
    }
    let all = Filters {
        role: None,
        release: None,
        ..f.clone()
    };
    let mut params = all.params()?;
    let only = only(&mut params, groups.iter().map(|(g, _)| g))?;
    let start = span.start.max(FIRST_SEEN_DAYS * DAY);
    let w = all.clause_span(Span { start, end: 0 }, now)?;
    let sql = format!(
        "{} SELECT fp, CAST(min(timestamp) AS VARCHAR) AS first_seen, \
         date_part('epoch', min(timestamp)) AS first_at FROM g WHERE {only} GROUP BY fp",
        events_sql(src, &w),
    );
    let rows = q.with_params(&params).sql(project, &sql).await?.rows;
    let second_day = (now.timestamp() - start + DAY) as f64;
    Ok(rows
        .iter()
        .filter_map(|r| {
            let seen = FirstSeen {
                at: text(r, "first_seen")?,
                before: float(r, "first_at") < second_day,
            };
            Some((text(r, "fp")?, seen))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn days(n: i64) -> Days {
        let now = DateTime::parse_from_rfc3339("2026-12-30T09:00:00Z").unwrap();
        Days::at("UTC", n, now.with_timezone(&Utc)).unwrap()
    }

    /// The points hold every session of the period once, by the day or by
    /// the week, and today is in none.
    #[test]
    fn the_points_add_up_to_the_period() {
        for n in PERIODS {
            let days = days(n);
            let rows: Vec<Map<String, Value>> = days
                .before
                .iter_days()
                .take_while(|d| *d <= days.today)
                .map(|d| json!({"date": d.to_string(), "sessions": 10, "errored": 2}))
                .filter_map(|v| v.as_object().cloned())
                .collect();
            let s = Sessions::of(&rows, &days);
            for (all, points) in [(&s.period, &s.series), (&s.previous, &s.previous_series)] {
                let sum: i64 = points.iter().map(|p| p.sessions).sum();
                assert_eq!((all.sessions, sum), (10 * n, 10 * n), "{n}");
                let ends = (points.first(), points.last());
                assert_eq!(ends.0.map(|p| &p.from), Some(&all.from));
                assert_eq!(ends.1.map(|p| &p.to), Some(&all.to));
                assert!(points.len() as i64 <= board_curves::MAX_DAYS);
            }
            assert_eq!(s.series.len(), s.previous_series.len());
            assert!(s.previous.to < s.period.from && s.period.to < s.today.from);
        }
    }

    #[test]
    fn a_day_without_a_session_has_no_rate() {
        let s = Sessions::of(&[], &days(7));
        assert_eq!(s.series.len(), 7);
        assert!(s.series.iter().all(|p| p.error_rate.is_none()));
        assert!(s.period.error_range.is_none());
    }
}
