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
//! The period is the one of the board for the same filters (D-373): the last
//! 28 whole days unless another is asked for. The sessions are those of its
//! days, against as many days before, and today is apart when the period ends
//! just before it.

use std::collections::HashMap;

use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;
use serde_json::{Map, Value};

use super::context::{AboutError, Browser, Groups, Watch, only};
use super::{
    ErrorGroup, FIXED_DAYS, FailedRequests, Origin, Sort, events_sql, failed_in, groups_in, having,
};
use crate::board_detail::role_of;
use crate::board_sessions::{SessionRows, task_of};
use crate::ranges::Range;
use crate::{
    EngineError, Filters, PagePeriod, Result, Span, UnreadReason, board_curves, float, int, text,
};

/// How far back the first time of a group is looked for, in days.
pub const FIRST_SEEN_DAYS: i64 = 90;
/// Seconds in a day.
const DAY: i64 = 86_400;

/// What to read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Ask {
    /// The groups raised in the browser, on a server, or all.
    pub origin: Origin,
    /// The order of the groups.
    pub sort: Sort,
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
    /// As many days before it; none when the data do not go back that far.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous: Option<Share>,
    /// Today so far, in neither: when the period ends just before it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub today: Option<Share>,
    /// The period in points, the oldest first: a point is a day, or a week
    /// for a long period (the first one is then what is left of it).
    pub series: Vec<Share>,
    /// The period before in as many points; empty without one.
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
    /// Whether it was seen since the first event of the newest release, today
    /// included, by any role in any release; none without a release, or when
    /// that could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seen_since_release: Option<bool>,
    /// Where its latest stack comes from in the source, when the maps of its
    /// release are stored.
    pub original: Option<openlens_errors::Original>,
    /// Its sessions at each point of [`Sessions::series`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub days: Option<Vec<i64>>,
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
    /// [`ErrorList::groups`].
    Groups,
    /// [`ErrorList::sessions`].
    Sessions,
    /// [`ErrorList::newest_release`].
    NewestRelease,
    /// The first time of a group before the period, and whether it was seen
    /// since the newest release.
    FirstSeen,
    /// [`ErrorList::groups_total`].
    GroupsTotal,
    /// [`ErrorList::failed_requests`].
    FailedRequests,
    /// [`ListedError::days`].
    Days,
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
    /// The period, as the board's for the same filters.
    pub period: PagePeriod,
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
    /// The first day of the period before, when there is one.
    before: Option<NaiveDate>,
    /// The first day of the period.
    first: NaiveDate,
    /// Its last day.
    last: NaiveDate,
    today: NaiveDate,
    /// From when the sessions are read: whole days of UTC, so a session of
    /// another day of the reader's zone can be there, and is in no point.
    start: DateTime<Utc>,
}

impl Days {
    fn of(period: &PagePeriod) -> Self {
        let (first, last, today) = period.dates();
        let n = (last - first).num_days() + 1;
        let before = first.checked_sub_signed(Duration::days(n));
        let before = before.filter(|_| period.compared());
        Self {
            start: midnight(period.start_of(before.unwrap_or(first))),
            before,
            first,
            last,
            today,
        }
    }
}

/// The first and the last day of each point of the days `from` to `to`, the
/// oldest first: a point a day up to the longest daily curve, else a week.
fn points(from: NaiveDate, to: NaiveDate) -> Vec<(NaiveDate, NaiveDate)> {
    let all: Vec<NaiveDate> = from.iter_days().take_while(|d| *d <= to).collect();
    let long = all.len() as i64 > board_curves::MAX_DAYS;
    let mut out: Vec<(NaiveDate, NaiveDate)> = all
        .rchunks(if long { 7 } else { 1 })
        .filter_map(|days| Some((*days.first()?, *days.last()?)))
        .collect();
    out.reverse();
    out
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
/// A filter is refused, or the period cannot be read. A part that fails is
/// named in [`ErrorList::unread`]: without the groups, the list is empty.
pub async fn read(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    ask: Ask,
) -> Result<ErrorList> {
    let period = f.period(q, project, FIXED_DAYS).await?;
    // The days of the sessions are those of the period, in UTC too when the
    // app has anonymous users.
    let f = &f.on_days_of(q.daily(project).await?);
    // Whole seconds, so that a span starts on a midnight.
    let now = crate::period::clock();
    let days = Days::of(&period);
    let src = crate::source(map);
    let w = period.clause(f)?;
    let own = q.with_params(&f.params()?);
    let total_sql = format!(
        "{} SELECT count(*) AS n FROM (SELECT fp FROM g GROUP BY fp{}) AS t",
        events_sql(&src, &w),
        having(ask.origin)
    );
    let beside = beside(q, project, map, &src, f, &days, now);
    let (groups, total, failed, (sessions, newest)) = futures::join!(
        groups_in(q, project, &src, f, &period, (ask.origin, ask.sort)),
        own.sql(project, &total_sql),
        failed_in(q, project, &src, f, &period),
        beside,
    );
    let mut unread = Vec::new();
    let groups = match groups {
        Err(e @ EngineError::InvalidFilter(_)) => return Err(e),
        groups => kept(groups, Part::Groups, &mut unread).unwrap_or_default(),
    };
    let mut params = f.params()?;
    let about = only(&mut params, &groups);
    // A page view can lack the role or the release of the error.
    let views = Filters {
        role: None,
        release: None,
        ..f.clone()
    };
    let views = period.clause(&views)?;
    let context = async {
        let about = Groups {
            src: &src,
            w: &w,
            params,
            only: about?,
        };
        Ok::<_, EngineError>(futures::join!(
            about.browsers(q, project, &views),
            about.latest(q, project),
            about.days(q, project, f)
        ))
    };
    let first = first_seen(q, project, &src, f, &groups, period.span(), now);
    let (first, context) = futures::join!(first, context);
    let (browsers, latest, by_day) = match context {
        Ok(all) => all,
        Err(e) => {
            let why = || EngineError::Unread(e.to_string());
            (Err(why()), Err(why()), Err(why()))
        }
    };

    let total = total.map_err(EngineError::from);
    let total = kept(total, Part::GroupsTotal, &mut unread);
    let failed_requests = kept(failed, Part::FailedRequests, &mut unread);
    let sessions = kept(sessions, Part::Sessions, &mut unread);
    let newest = kept(newest, Part::NewestRelease, &mut unread).flatten();
    let first = kept(first, Part::FirstSeen, &mut unread).unwrap_or_default();
    let mut browsers = kept(browsers, Part::Browsers, &mut unread);
    let mut latest = kept(latest, Part::Watch, &mut unread).unwrap_or_default();
    let by_day = kept(by_day, Part::Days, &mut unread);
    let points = points(days.first, days.last);
    let groups = groups
        .into_iter()
        .map(|mut group| {
            let seen = first.get(&group.fingerprint);
            if let Some(seen) = seen {
                group.first_seen.clone_from(&seen.at);
            }
            ListedError {
                first_seen_before: seen.is_some_and(|s| s.before),
                seen_since_release: (newest.as_ref().zip(seen))
                    .map(|((_, at), seen)| seen.last_at >= *at),
                days: by_day.as_ref().map(|all| {
                    let its = all.get(&group.fingerprint);
                    let on = |d: NaiveDate| {
                        let day = its.and_then(|days| days.get(&d.to_string()));
                        day.copied().unwrap_or_default()
                    };
                    let days = |(from, to): &(NaiveDate, NaiveDate)| {
                        from.iter_days()
                            .take_while(|d| d <= to)
                            .map(on)
                            .sum::<i64>()
                    };
                    points.iter().map(days).collect()
                }),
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
        period,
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

/// The sessions of the period and of the one before, and the newest release.
async fn beside(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    src: &str,
    f: &Filters,
    days: &Days,
    now: DateTime<Utc>,
) -> (Result<Sessions>, Result<Newest>) {
    let span = until_now(days.start, now);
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
            let of = |(from, to): (NaiveDate, NaiveDate)| share(from, to);
            points(from, to).into_iter().map(of).collect()
        };
        let before = days.before.zip(days.first.pred_opt());
        let next = days.last.succ_opt();
        Self {
            period: share(days.first, days.last),
            previous: before.map(|(from, to)| share(from, to)),
            today: (next == Some(days.today)).then(|| share(days.today, days.today)),
            series: points(days.first, days.last),
            previous_series: before.map_or_else(Vec::new, |(from, to)| points(from, to)),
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
    /// The last time, in seconds since 1970.
    last_at: f64,
}

/// The first and the last time each of `groups` was seen in the last [`FIRST_SEEN_DAYS`]
/// days, or since the start of the period `span` when it is longer.
async fn first_seen(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    groups: &[ErrorGroup],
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
    let only = only(&mut params, groups)?;
    let start = span.start.max(FIRST_SEEN_DAYS * DAY);
    let w = all.clause_span(Span { start, end: 0 }, now)?;
    let sql = format!(
        "{} SELECT fp, CAST(min(timestamp) AS VARCHAR) AS first_seen, \
         date_part('epoch', min(timestamp)) AS first_at, \
         date_part('epoch', max(timestamp)) AS last_at FROM g WHERE {only} GROUP BY fp",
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
                last_at: float(r, "last_at"),
            };
            Some((text(r, "fp")?, seen))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The `n` days that end yesterday, and as many before.
    fn days(n: i64) -> Days {
        let today = NaiveDate::from_ymd_opt(2026, 12, 30).unwrap();
        let ago = |n: i64| today - Duration::days(n);
        Days {
            before: Some(ago(2 * n)),
            first: ago(n),
            last: ago(1),
            today,
            start: DateTime::UNIX_EPOCH,
        }
    }

    /// The points hold every session of the period once, by the day or by
    /// the week, and today is in none.
    #[test]
    fn the_points_add_up_to_the_period() {
        for n in [7, 28, 90] {
            let days = days(n);
            let first = days.before.unwrap();
            let rows: Vec<Map<String, Value>> = first
                .iter_days()
                .take_while(|d| *d <= days.today)
                .map(|d| json!({"date": d.to_string(), "sessions": 10, "errored": 2}))
                .filter_map(|v| v.as_object().cloned())
                .collect();
            let s = Sessions::of(&rows, &days);
            let (previous, today) = (s.previous.as_ref().unwrap(), s.today.as_ref().unwrap());
            for (all, points) in [(&s.period, &s.series), (previous, &s.previous_series)] {
                let sum: i64 = points.iter().map(|p| p.sessions).sum();
                assert_eq!((all.sessions, sum), (10 * n, 10 * n), "{n}");
                let ends = (points.first(), points.last());
                assert_eq!(ends.0.map(|p| &p.from), Some(&all.from));
                assert_eq!(ends.1.map(|p| &p.to), Some(&all.to));
                assert!(points.len() as i64 <= board_curves::MAX_DAYS);
            }
            assert_eq!(s.series.len(), s.previous_series.len());
            assert!(previous.to < s.period.from && s.period.to < today.from);
        }
    }

    #[test]
    fn a_day_without_a_session_has_no_rate() {
        let s = Sessions::of(&[], &days(7));
        assert_eq!(s.series.len(), 7);
        assert!(s.series.iter().all(|p| p.error_rate.is_none()));
        assert!(s.period.error_range.is_none());
    }

    /// A period that holds today has no today beside it, and one without the
    /// data before it is compared with nothing.
    #[test]
    fn a_young_app_is_compared_with_nothing() {
        let today = days(1).today;
        let s = Sessions::of(
            &[],
            &Days {
                before: None,
                first: today,
                last: today,
                today,
                start: DateTime::UNIX_EPOCH,
            },
        );
        assert!(s.previous.is_none() && s.previous_series.is_empty());
        assert!(s.today.is_none() && s.series.len() == 1);
    }
}
