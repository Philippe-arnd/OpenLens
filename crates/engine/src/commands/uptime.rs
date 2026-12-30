//! Uptime history as commands (#559, D-075): the days of a range, one row
//! per UTC day (`uptime.days`), and every incident, page by page
//! (`uptime.incidents`). The functions the server's minute job calls are
//! here too: recording a monitored environment's probe, and writing the
//! days as they close ([`close_days`]) and after a start ([`rebuild_recent`]).
//!
//! An SLO or SLA (#560) reads [`days`]: per day, the seconds up and
//! measured, the checks and failed checks, and p50/p95/max response time.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use openlens_meta::uptime_history::{PRODUCTION, RAW_DAYS};
use openlens_meta::{Meta, Probe, UptimeDay};
use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};

/// The longest range `uptime.days` answers, in days.
pub const MAX_DAYS: i64 = 400;
/// The range when none is given: the Uptime page's 90 days.
pub const DEFAULT_DAYS: i64 = 90;
/// A day with at least this many seconds down is red; less is partial.
pub const DOWN_DAY_SECS: i64 = 3600;
/// Incidents per page when the caller gives no limit.
pub const PAGE: u32 = 50;
const DAY: i64 = 86_400;

/// One day of the range.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Day {
    /// The UTC day, `YYYY-MM-DD`.
    pub day: String,
    /// `up` (no down time), `partial` (down less than an hour), `down`
    /// (an hour or more) or `none` (no check that day: not measured).
    pub state: &'static str,
    /// Time up over time measured (D-145), `None` until half the day
    /// (so far, for today) is measured.
    pub availability: Option<f64>,
    /// Seconds measured and not down.
    pub up_seconds: i64,
    /// The day's numbers, when it had a check.
    pub stats: Option<UptimeDay>,
}

/// The days of a range, oldest first, every day listed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Days {
    /// Environment.
    pub environment: String,
    /// First day (UTC, `YYYY-MM-DD`).
    pub from: String,
    /// Last day.
    pub to: String,
    /// Time up over time measured over the days checked (D-145), `None`
    /// until half of those days (so far) is measured.
    pub availability: Option<f64>,
    /// Seconds measured and not down over the range.
    pub up_seconds: i64,
    /// Seconds measured over the range.
    pub measured_seconds: i64,
    /// Every day of the range.
    pub days: Vec<Day>,
}

/// The colour of a day.
#[must_use]
pub fn state(d: Option<&UptimeDay>) -> &'static str {
    match d {
        None => "none",
        Some(d) if d.checks == 0 => "none",
        Some(d) if d.down_seconds >= DOWN_DAY_SECS => "down",
        Some(d) if d.down_seconds > 0 => "partial",
        Some(_) => "up",
    }
}

fn parse_day(s: &str, what: &str) -> Result<NaiveDate, Error> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .map_err(|_| Error::Invalid(format!("{what}: a day as YYYY-MM-DD")))
}

/// The range asked for: `to` defaults to `today`, `from` to the
/// [`DEFAULT_DAYS`] ending on `to`; at most [`MAX_DAYS`].
///
/// # Errors
/// A day that does not parse, `from` after `to`, or too long a range.
pub fn range(
    from: Option<&str>,
    to: Option<&str>,
    today: NaiveDate,
) -> Result<(NaiveDate, NaiveDate), Error> {
    let to = to.map_or(Ok(today), |t| parse_day(t, "to"))?;
    let from = match from {
        Some(f) => parse_day(f, "from")?,
        None => to
            .checked_sub_days(chrono::Days::new(
                u64::try_from(DEFAULT_DAYS - 1).unwrap_or(0),
            ))
            .ok_or_else(|| Error::Invalid("to: a day as YYYY-MM-DD".into()))?,
    };
    if from > to {
        return Err(Error::Invalid("from is after to".into()));
    }
    if (to - from).num_days() + 1 > MAX_DAYS {
        return Err(Error::Invalid(format!("at most {MAX_DAYS} days")));
    }
    Ok((from, to))
}

/// An environment name as stored with checks.
///
/// # Errors
/// An empty, long or odd name.
pub fn valid_env(env: &str) -> Result<(), Error> {
    if env.is_empty()
        || env.len() > 64
        || !env
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        return Err(Error::Invalid(
            "environment: 1 to 64 letters, digits, '-', '_' or '.'".into(),
        ));
    }
    Ok(())
}

fn storage(e: openlens_meta::MetaError) -> Error {
    Error::Storage(e.to_string())
}

/// The days of `env` from `from` to `to`, as of `now`: the stored rows,
/// with today and yesterday computed from the raw checks (not closed, or
/// closed less than an hour ago). A day with no check is `none`.
///
/// # Errors
/// The store.
pub fn days(
    meta: &Meta,
    project: &str,
    env: &str,
    from: NaiveDate,
    to: NaiveDate,
    now: DateTime<Utc>,
) -> Result<Days, Error> {
    let mut rows: HashMap<String, UptimeDay> = meta
        .uptime_days(project, env, from, to)
        .map_err(storage)?
        .into_iter()
        .map(|d| (d.day.clone(), d))
        .collect();
    let today = now.date_naive();
    for d in [today.pred_opt(), Some(today)].into_iter().flatten() {
        if d >= from
            && d <= to
            && let Some(live) = meta
                .uptime_day_live(project, env, d, now.timestamp())
                .map_err(storage)?
        {
            rows.insert(live.day.clone(), live);
        }
    }
    let n = usize::try_from((to - from).num_days() + 1).unwrap_or(0);
    // The seconds of a day that could be measured: all of it, or for
    // today what has passed.
    let span = |d: NaiveDate| {
        let start = d.and_time(chrono::NaiveTime::MIN).and_utc().timestamp();
        (now.timestamp().min(start + DAY) - start).clamp(0, DAY)
    };
    let mut spans = 0i64;
    let days: Vec<Day> = from
        .iter_days()
        .take(n)
        .map(|d| {
            let key = d.format("%Y-%m-%d").to_string();
            let stats = rows.remove(&key);
            let availability = stats.as_ref().and_then(|s| {
                spans += span(d);
                crate::slo::availability(s.measured_seconds, s.down_seconds, span(d))
            });
            Day {
                state: state(stats.as_ref()),
                availability,
                up_seconds: stats.as_ref().map_or(0, UptimeDay::up_seconds),
                day: key,
                stats,
            }
        })
        .collect();
    let (mut measured, mut down) = (0i64, 0i64);
    for s in days.iter().filter_map(|d| d.stats.as_ref()) {
        measured += s.measured_seconds;
        down += s.down_seconds.clamp(0, s.measured_seconds);
    }
    Ok(Days {
        environment: env.to_owned(),
        from: from.format("%Y-%m-%d").to_string(),
        to: to.format("%Y-%m-%d").to_string(),
        availability: crate::slo::availability(measured, down, spans),
        up_seconds: days.iter().map(|d| d.up_seconds).sum(),
        measured_seconds: measured,
        days,
    })
}

/// Write the last `back` days and today of every environment with a
/// recent check, from their raw checks. Running it again replaces the
/// rows: nothing is lost or counted twice.
fn rebuild(meta: &Meta, project: &str, back: u64, now: DateTime<Utc>) {
    let today = now.date_naive();
    let Some(first) = today.checked_sub_days(chrono::Days::new(back)) else {
        return;
    };
    let since = first.and_time(chrono::NaiveTime::MIN).and_utc().timestamp();
    let envs = meta.uptime_environments(project, since).unwrap_or_default();
    for env in envs {
        for d in first.iter_days().take_while(|d| *d <= today) {
            let _ = meta.rebuild_uptime_day(project, &env, d, now.timestamp());
        }
    }
}

/// After a start: write the days whose raw checks are all still there
/// (today and the [`RAW_DAYS`] − 1 before), so a restart loses no day.
pub fn rebuild_recent(meta: &Meta, project: &str, now: DateTime<Utc>) {
    rebuild(meta, project, u64::try_from(RAW_DAYS - 1).unwrap_or(0), now);
}

/// Write yesterday (closed) and today (so far): the server's job runs it
/// every hour, so a day is written within the hour after it ends.
pub fn close_days(meta: &Meta, project: &str, now: DateTime<Utc>) {
    rebuild(meta, project, 1, now);
}

/// Record a probe of a monitored non-production environment (#410), so
/// its days survive a restart.
pub fn record_env_probe(meta: &Meta, project: &str, env: &str, probe: &Probe<'_>) {
    if env == PRODUCTION || valid_env(env).is_err() {
        return;
    }
    let now = Utc::now().timestamp();
    let _ = meta.record_check_in(project, env, now, probe);
}

/// The input of `uptime.days`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaysInput {
    /// Project id.
    pub project: String,
    /// First day (`YYYY-MM-DD`, UTC); default: 89 days before `to`.
    #[serde(default)]
    pub from: Option<String>,
    /// Last day (`YYYY-MM-DD`, UTC); default: today.
    #[serde(default)]
    pub to: Option<String>,
    /// Environment; default `production`.
    #[serde(default)]
    pub environment: Option<String>,
}

/// `uptime.days`: one row per UTC day of a range (at most 400 days):
/// state, availability, seconds up and measured, checks, failed checks,
/// down incidents and response times.
pub struct GetDays;

impl Command for GetDays {
    const NAME: &'static str = "uptime.days";
    const ACCESS: Access = Access::Read;
    type Input = DaysInput;
    type Output = Days;

    async fn run<H: Host>(host: &H, _: &Caller, input: DaysInput) -> Result<Days, Error> {
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let env = input.environment.as_deref().unwrap_or(PRODUCTION);
        valid_env(env)?;
        let now = Utc::now();
        let (from, to) = range(input.from.as_deref(), input.to.as_deref(), now.date_naive())?;
        days(host.meta(), &p.id, env, from, to, now)
    }
}

/// The input of `uptime.report`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportInput {
    /// Project id.
    pub project: String,
    /// Environment; default `production`.
    #[serde(default)]
    pub environment: Option<String>,
}

/// `uptime.report` (#560, D-078): availability over 24 hours, 7, 30, 90
/// and 365 days, this calendar month and the last (in the project's
/// zone), with the time not measured, the planned maintenance left out,
/// incidents and p95; and the SLO (target, error budget spent and left,
/// burn rates) when the environment has a target.
pub struct GetReport;

impl Command for GetReport {
    const NAME: &'static str = "uptime.report";
    const ACCESS: Access = Access::Read;
    type Input = ReportInput;
    type Output = crate::slo::Report;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: ReportInput,
    ) -> Result<crate::slo::Report, Error> {
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let env = input.environment.as_deref().unwrap_or(PRODUCTION);
        crate::slo::report(host.meta(), &p.id, env, "UTC", Utc::now())
    }
}

/// The input of `uptime.set_target`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetInput {
    /// Project id.
    pub project: String,
    /// Environment; default `production`.
    #[serde(default)]
    pub environment: Option<String>,
    /// The availability target over a rolling 30 days, a share from 0.5
    /// to 0.99999 (0.999 for 99.9 %); `None` removes it.
    #[serde(default)]
    pub target: Option<f64>,
}

/// What `uptime.set_target` stored.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Target {
    /// Environment.
    pub environment: String,
    /// The target now, `None` when removed.
    pub target: Option<f64>,
}

/// `uptime.set_target` (#560, D-078): set or remove an environment's
/// availability target. The adapters write the audit entry.
pub struct SetTarget;

impl Command for SetTarget {
    const NAME: &'static str = "uptime.set_target";
    const ACCESS: Access = Access::Write;
    type Input = TargetInput;
    type Output = Target;

    async fn run<H: Host>(host: &H, _: &Caller, input: TargetInput) -> Result<Target, Error> {
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let env = input.environment.as_deref().unwrap_or(PRODUCTION);
        valid_env(env)?;
        crate::slo::set_target(host.meta(), &p.id, env, input.target)?;
        Ok(Target {
            environment: env.to_owned(),
            target: input.target,
        })
    }
}

/// When the users were told about an incident.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Told {
    /// The first announcement published that follows it.
    pub announcement: i64,
    /// Whole minutes from the incident's start to its publication: 0 when
    /// it was published before the start.
    pub minutes: i64,
}

/// An incident of the paged list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PagedIncident {
    /// Id: pass the last one as `before` for the next page.
    pub id: i64,
    /// Its rule (`down`, `traffic`, `insight:…`, `env:<env>:down`…).
    pub rule: String,
    /// Start (Unix seconds).
    pub start: i64,
    /// End (Unix seconds), once closed.
    pub end: Option<i64>,
    /// How long it lasted, or has lasted so far, in minutes.
    pub minutes: i64,
    /// What happened.
    pub cause: String,
    /// It started during planned maintenance of its component (#563): it
    /// was not announced while the window ran.
    pub planned: bool,
    /// When the users were told; none when no announcement follows it, or
    /// when they cannot be read ([`IncidentPage::told_unread`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub told: Option<Told>,
}

/// One page of incidents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IncidentPage {
    /// Newest first.
    pub incidents: Vec<PagedIncident>,
    /// The `before` of the next page, when there may be one.
    pub next: Option<i64>,
    /// The announcements cannot be read: nobody knows whether the users
    /// were told.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub told_unread: bool,
}

/// The input of `uptime.incidents`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IncidentsInput {
    /// Project id.
    pub project: String,
    /// Only incidents with an id below it (the previous page's `next`).
    #[serde(default)]
    pub before: Option<i64>,
    /// Page size, 1 to 100 (default 50).
    #[serde(default)]
    pub limit: Option<u32>,
}

/// A page of a project's incidents, newest first.
///
/// # Errors
/// The store.
pub fn incidents(
    meta: &Meta,
    project: &str,
    before: Option<i64>,
    limit: u32,
    now: i64,
) -> Result<IncidentPage, Error> {
    let limit = limit.clamp(1, 100);
    let rows = meta
        .incidents_page(project, before, limit)
        .map_err(storage)?;
    let full = rows.len() == usize::try_from(limit).unwrap_or(usize::MAX);
    let next = rows.last().map(|r| r.id).filter(|_| full);
    // The windows that may cover these incidents' starts (#563).
    let windows = rows
        .iter()
        .map(|r| r.started_at)
        .min()
        .map_or_else(Vec::new, |first| {
            meta.maintenance_windows(project, first, now.max(first + 1))
                .unwrap_or_default()
        });
    // The announcements that follow them, in one read (#1372).
    let ids = rows.iter().map(|r| r.id);
    let told = match (ids.clone().min(), ids.max()) {
        (Some(first), Some(last)) => meta.first_announcements(project, first, last),
        _ => Ok(Vec::new()),
    };
    let told_unread = told.is_err();
    let told: HashMap<i64, (i64, i64)> = told
        .unwrap_or_default()
        .into_iter()
        .map(|(incident, id, at)| (incident, (id, at)))
        .collect();
    Ok(IncidentPage {
        incidents: rows
            .into_iter()
            .map(|r| PagedIncident {
                minutes: (r.ended_at.unwrap_or(now) - r.started_at).max(0) / 60,
                planned: crate::maintenance::held_component(&r.rule).is_some_and(|c| {
                    crate::maintenance::running_at(&windows, c, r.started_at).is_some()
                }),
                told: told.get(&r.id).map(|&(announcement, at)| Told {
                    announcement,
                    minutes: (at - r.started_at).max(0) / 60,
                }),
                id: r.id,
                rule: r.rule,
                start: r.started_at,
                end: r.ended_at,
                cause: r.cause,
            })
            .collect(),
        next,
        told_unread,
    })
}

/// `uptime.incidents`: every incident of a project, newest first, page by
/// page (incidents are kept as long as the project).
pub struct GetIncidents;

impl Command for GetIncidents {
    const NAME: &'static str = "uptime.incidents";
    const ACCESS: Access = Access::Read;
    type Input = IncidentsInput;
    type Output = IncidentPage;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: IncidentsInput,
    ) -> Result<IncidentPage, Error> {
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        incidents(
            host.meta(),
            &p.id,
            input.before,
            input.limit.unwrap_or(PAGE),
            Utc::now().timestamp(),
        )
    }
}
