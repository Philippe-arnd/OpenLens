//! Release lifecycle (#500, part of #237, D-049): where each release of a
//! project stands in each environment, from its share of the environment's
//! daily visitors, and how long it spent in staging before production.
//!
//! - **Share**: a release's distinct visitors on a day (the project's day)
//!   over the sum of every release's distinct visitors that day in the
//!   same environment. A visitor is anyone, logged in or not, since
//!   everyone runs the release (#1169, D-194). The team is left out,
//!   unless nobody else came to the environment. Events with no release
//!   and bots are left out.
//! - **Majority**: more than half of a day's share.
//! - **Older / newer**: by first event in the environment.
//!
//! The state of a release, read on the environment's latest day with data:
//! after the last day it held the majority (or since it appeared, if it
//! never did), the last release to hold the majority decides:
//! - an older one: **rolled back** (it had the majority, an older one took
//!   it back);
//! - a newer one: **superseded**;
//! - none: **live** when its share on the latest day is at least 95 %, or
//!   when it reached 95 % before and still holds the majority (a canary of
//!   the next release does not demote it); otherwise **rolling out**.
//!
//! Deploys reported by the deploy hook (#504, D-053) add each release's
//! deploy time and last deploy status; a deploy tied to no release with
//! traffic is listed on its own: **failed**, **rolled back**, or
//! **deploying** (started or succeeded, no traffic yet).

mod rollbacks;

pub use rollbacks::{Rollback, rollbacks};

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Utc};
use openlens_meta::deploys::Deploy;
use openlens_meta::releases::ReleaseBuild;
use openlens_query::QueryEngine;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::deploys::{self, DeployRow, Seen, Status};
use crate::whole::{ASK, ROWS, whole};
use crate::{EngineError, Filters, Result, USER, float, int, text};

/// Days read.
pub const WINDOW_DAYS: i64 = 90;
/// Share of the latest day's visitors from which a release is live.
pub const LIVE_SHARE: f64 = 0.95;
/// The environment whose builds count as time in staging.
pub const STAGING: &str = "staging";
/// The environment releases are promoted to.
pub const PRODUCTION: &str = openlens_event::DEFAULT_ENVIRONMENT;
/// Releases returned at most. Anyone can send a release name with the
/// public key, so half of the places go to the releases most people came
/// with, and the other half to the latest of the others (D-315).
const MAX_RELEASES: usize = 500;
/// Releases kept per day when the days of all of them are more rows than one
/// query returns: half of the places go to those with the most people, and
/// each environment in turn gives its next one for the others (D-315, D-343).
const MAX_PER_DAY: usize = 100;

/// Where a release stands in an environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Below 95 % and not overtaken: still gaining (or a canary).
    RollingOut,
    /// At least 95 % of the latest day's visitors; or, with deploy records,
    /// the release of the latest succeeded deploy (#986).
    Live,
    /// A newer release took the majority; or, with deploy records, a newer
    /// release was deployed (#986).
    Superseded,
    /// It had the majority, then an older release took it back; or, with
    /// no traffic, the deploy hook said it was rolled back.
    RolledBack,
    /// No traffic, and its last deploy failed (deploy hook).
    Failed,
    /// No traffic yet, deploying or deployed and not replaced since
    /// (deploy hook).
    Deploying,
}

impl State {
    /// As shown.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::RollingOut => "rolling out",
            Self::Live => "live",
            Self::Superseded => "superseded",
            Self::RolledBack => "rolled back",
            Self::Failed => "failed",
            Self::Deploying => "deploying",
        }
    }
}

/// One release in one environment.
#[derive(Debug, Clone, Serialize)]
pub struct Release {
    /// Release name.
    pub release: String,
    /// Environment.
    pub environment: String,
    /// Where it stands.
    pub state: State,
    /// Its share of the environment's visitors on the latest day with data
    /// (0 to 1).
    pub share: f64,
    /// First event in the window (`YYYY-MM-DD HH:MM`, in `timezone`).
    pub first_seen: String,
    /// Last event in the window.
    pub last_seen: String,
    /// Distinct users in the window (identified people, else every
    /// visitor, D-191).
    pub users: i64,
    /// The change of `users` against the release before it in the same
    /// environment (0.1 is 10% more), when they are averages of days: made
    /// before `users` is rounded (D-322). None without anonymous users, where
    /// `users` counts each person once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub users_change: Option<f64>,
    /// Everyone in the window, users and anonymous visitors, the team left
    /// out (#1169, D-194).
    pub all_visitors: i64,
    /// Events in the window.
    pub events: i64,
    /// Production only: seconds between its first event in staging (same
    /// name, or the same build fingerprint) and its first in production.
    pub staging_secs: Option<i64>,
    /// The name it had in staging, when it was staged.
    pub staged_as: Option<String>,
    /// Its latest succeeded deploy in the environment (deploy hook).
    pub deployed_at: Option<String>,
    /// The status of its latest deploy in the environment (deploy hook).
    pub deploy: Option<Status>,
    /// What the owner or their agent concluded on it (#1144).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finding: Option<crate::findings::Finding>,
    /// Runtime health next to the days before (#610, #631), on the newest
    /// release with traffic: none when it sent no runtime stats.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<crate::runtime::RuntimeShown>,
    /// What is clearly better and clearly worse than on the release before
    /// it (#1367), on the newest releases of the environment compared. Set by
    /// `releases.list`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<crate::release_changes::ReleaseChanges>,
}

/// The releases of a project.
#[derive(Debug, Clone, Serialize)]
pub struct Releases {
    /// Solo or normal (#1002, D-160): who makes the numbers. None when no
    /// release was compared.
    pub audience: Option<crate::audience::Audience>,
    /// Days read.
    pub days: i64,
    /// Time zone of the days and times.
    pub timezone: String,
    /// What a share counts.
    pub measure: &'static str,
    /// Production first, then staging, then the others by name; newest
    /// first within one.
    pub releases: Vec<Release>,
    /// Deploys reported by the deploy hook in the window, newest first.
    pub deploys: Vec<DeployRow>,
    /// When the project's deploy hook URL was made, if it has one.
    pub deploy_hook: Option<String>,
    /// Release notes from the git host (#574, D-093) of the newest
    /// releases recorded with a commit range, or why there are none.
    /// Filled by `releases.list`.
    pub notes: crate::release_git::ListedNotes,
    /// The guardrails recorded for a release's commit before it shipped
    /// (#1089, D-247), for the releases of the environment compared, newest
    /// first. Set by `releases.list`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub armed: Vec<crate::impact::ArmedRelease>,
    /// How many older releases of the environment compared have no `changes`:
    /// only the newest [`crate::release_changes::MOST`] do. The others are
    /// compared by `releases.report`.
    pub changes_left_out: usize,
    /// The newest release compared with the days before it, by layer, with
    /// its routes (#623): set by `releases.list`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest: Option<crate::verdict_backend::LatestCompared>,
    /// The first day whose visitors were read, when the oldest days are
    /// missing: more releases and days than one read returns (#1184). The
    /// states and shares rest on the days from it on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_from: Option<String>,
    /// How many releases a day rests on at most, over all the environments,
    /// when there are more releases and days than one read returns (D-343).
    /// The states and shares rest on these alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kept_per_day: Option<usize>,
    /// Per environment, the days the states rest on, the latest first. The
    /// delivery metrics count from them too ([`crate::delivery`]).
    #[serde(skip)]
    pub daily: HashMap<String, Vec<Daily>>,
}

/// Visitors of one release on one day of one environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Daily {
    /// Day (`YYYY-MM-DD`).
    pub day: String,
    /// Release.
    pub release: String,
    /// Distinct visitors, logged in or not, the team left out unless it was
    /// alone in the environment (#1169, D-194).
    pub visitors: i64,
    /// First event known that day (Unix seconds). It is the day's first one
    /// in UTC. In another zone, it can be a later one of that day for a
    /// release already in use the day before (D-267).
    pub first: i64,
}

/// The state and latest-day share of each release of one environment.
/// `order` lists its releases oldest first; one missing from it counts as
/// the newest.
#[must_use]
pub fn states(daily: &[Daily], order: &[String]) -> HashMap<String, (State, f64)> {
    let rank = |r: &str| order.iter().position(|o| o == r).unwrap_or(order.len());
    // Per day: visitors per release, and the day's total.
    let mut days: BTreeMap<&str, Vec<(&str, i64)>> = BTreeMap::new();
    for d in daily.iter().filter(|d| d.visitors > 0) {
        days.entry(d.day.as_str())
            .or_default()
            .push((d.release.as_str(), d.visitors));
    }
    let shares: Vec<(&str, Vec<(&str, f64)>)> = days
        .into_iter()
        .map(|(day, rs)| {
            let total: i64 = rs.iter().map(|r| r.1).sum();
            let s = rs
                .into_iter()
                .map(|(r, n)| (r, n as f64 / total.max(1) as f64))
                .collect();
            (day, s)
        })
        .collect();
    let holder = |i: usize| -> Option<&str> {
        shares
            .get(i)
            .and_then(|(_, s)| s.iter().find(|(_, x)| *x > 0.5).map(|(r, _)| *r))
    };
    let share_on = |i: usize, r: &str| -> f64 {
        shares
            .get(i)
            .and_then(|(_, s)| s.iter().find(|(x, _)| *x == r).map(|(_, v)| *v))
            .unwrap_or(0.0)
    };
    let last = shares.len().saturating_sub(1);
    let mut out = HashMap::new();
    for d in daily {
        let r = d.release.as_str();
        if out.contains_key(r) {
            continue;
        }
        let seen: Vec<usize> = (0..shares.len())
            .filter(|&i| share_on(i, r) > 0.0)
            .collect();
        let Some(&first) = seen.first() else {
            continue;
        };
        let last_major = (0..shares.len()).rev().find(|&i| holder(i) == Some(r));
        let from = last_major.map_or(first, |i| i + 1);
        let taker = (from..shares.len())
            .rev()
            .find_map(|i| holder(i).filter(|h| *h != r));
        let now = share_on(last, r);
        let state = match taker {
            Some(h) if rank(h) > rank(r) => State::Superseded,
            Some(_) if last_major.is_some() => State::RolledBack,
            _ if now >= LIVE_SHARE => State::Live,
            _ if holder(last) == Some(r) && seen.iter().any(|&i| share_on(i, r) >= LIVE_SHARE) => {
                State::Live
            }
            _ => State::RollingOut,
        };
        out.insert(r.to_owned(), (state, now));
    }
    out
}

/// The production releases' time in staging: per production release, the
/// earliest staging first event of the same name or of a name its build
/// fingerprints had in staging, when before its first production event.
fn staging(
    prod: &[(String, i64)],
    staged: &HashMap<String, i64>,
    builds: &[ReleaseBuild],
) -> HashMap<String, (i64, String)> {
    let mut out = HashMap::new();
    for (name, at) in prod {
        let mut names = vec![name.clone()];
        for b in builds
            .iter()
            .filter(|b| b.environment == PRODUCTION && &b.name == name)
        {
            names.extend(
                builds
                    .iter()
                    .filter(|s| s.environment == STAGING && s.build == b.build)
                    .map(|s| s.name.clone()),
            );
        }
        let best = names
            .into_iter()
            .filter_map(|n| staged.get(&n).map(|t| (*t, n)))
            .min();
        if let Some((t, n)) = best.filter(|(t, _)| t < at) {
            out.insert(name.clone(), (at - t, n));
        }
    }
    out
}

pub(crate) fn local(secs: f64, tz: &str) -> String {
    let tz = tz.parse::<chrono_tz::Tz>().unwrap_or(chrono_tz::UTC);
    DateTime::<Utc>::from_timestamp(secs as i64, 0)
        .map(|t| t.with_timezone(&tz).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

fn env_rank(e: &str) -> (u8, &str) {
    match e {
        PRODUCTION => (0, e),
        STAGING => (1, e),
        _ => (2, e),
    }
}

/// Not a person of the team. No filter clause leaves the team out here:
/// its events still say when a release was first seen (#1169, D-194).
const OUTSIDE: &str = "NOT is_internal(distinct_id)";

/// The environments somebody outside the team came to, from daily rows
/// with `environment` and `visitors`.
fn visited(rows: &[Map<String, Value>]) -> HashSet<String> {
    rows.iter()
        .filter(|r| int(r, "visitors") > 0)
        .filter_map(|r| text(r, "environment"))
        .collect()
}

/// The visitors a daily row of environment `env` counts for the rollout
/// share: those outside the team, or the team itself (`everyone`) in an
/// environment nobody else came to, such as staging (#1169, D-194).
fn visitors_of(row: &Map<String, Value>, env: &str, visited: &HashSet<String>) -> i64 {
    int(
        row,
        if visited.contains(env) {
            "visitors"
        } else {
            "everyone"
        },
    )
}

/// The closed days inside the window that have `person_day` rows, oldest
/// first (#729). A day with no rollup, or the day the window starts in
/// (only part of it is inside), is read from its events.
pub(crate) async fn rolled_days(
    q: &QueryEngine,
    project: &str,
    now: DateTime<Utc>,
) -> Result<Vec<chrono::NaiveDate>> {
    let since = (now - chrono::Duration::days(WINDOW_DAYS)).date_naive();
    let last = openlens_query::last_closed(now);
    if last <= since {
        return Ok(Vec::new());
    }
    let sql =
        format!("SELECT DISTINCT date FROM person_day WHERE date > '{since}' AND date <= '{last}'");
    let mut days: Vec<chrono::NaiveDate> = q
        .sql(project, &sql)
        .await?
        .rows
        .iter()
        .filter_map(|r| chrono::NaiveDate::parse_from_str(&text(r, "date")?, "%Y-%m-%d").ok())
        .filter(|d| *d > since && *d <= last)
        .collect();
    days.sort_unstable();
    Ok(days)
}

/// The releases of `project` over the last [`WINDOW_DAYS`] days, days
/// counted in `tz`, in every environment or in `environment` only
/// (engine command `releases.list`). `builds` are the project's build
/// fingerprints ([`openlens_meta::Meta::release_builds`]); `deploys` the
/// deploys the hook recorded ([`openlens_meta::Meta::deploys`]), oldest
/// first.
///
/// # Errors
/// An invalid time zone or environment, or a failed query.
pub async fn releases(
    q: &QueryEngine,
    project: &str,
    tz: &str,
    environment: Option<&str>,
    builds: &[ReleaseBuild],
    deploys: &[Deploy],
) -> Result<Releases> {
    let traffic = traffic(q, project, tz, environment).await?;
    Ok(traffic.releases(builds, deploys))
}

/// One release of one environment over the window.
#[derive(Debug, Clone)]
struct Total {
    environment: String,
    release: String,
    users: i64,
    /// With anonymous users, `users` before it is rounded.
    average: Option<f64>,
    all_visitors: i64,
    events: i64,
    /// Its first and last events, in seconds since 1970.
    first: f64,
    last: f64,
}

/// What the stored events say of the releases: the part of [`releases`]
/// that takes time, in a row per release and one per release and day.
/// Builds and deploys are added to it by [`Traffic::releases`].
#[derive(Debug, Clone)]
pub struct Traffic {
    /// The zone of the days and times.
    tz: String,
    /// The environment read, or all of them.
    environment: Option<String>,
    totals: Vec<Total>,
    /// Per environment, the latest days first.
    daily: HashMap<String, Vec<Daily>>,
    /// [`Releases::read_from`].
    read_from: Option<String>,
    /// [`Releases::kept_per_day`].
    kept_per_day: Option<usize>,
    /// Whether some releases have no row in `daily` on a day they were seen:
    /// the read was cut, or kept the [`MAX_PER_DAY`] of each day.
    partial: bool,
}

/// Read the releases of `project`, as [`releases`] does.
///
/// Closed days with `person_day` rows come from the rollup (#729): a
/// release's users, events and first and last events per person and UTC day
/// are in it, whatever the feature map, so any rolled day counts, and in any
/// zone (D-262, D-267). Today, open days and days not rolled up read their
/// events.
///
/// # Errors
/// An invalid time zone or environment, or a failed query.
pub async fn traffic(
    q: &QueryEngine,
    project: &str,
    tz: &str,
    environment: Option<&str>,
) -> Result<Traffic> {
    let f = Filters {
        tz: tz.to_owned(),
        ..Filters::default()
    };
    let now = Utc::now();
    let since = (now - chrono::Duration::days(WINDOW_DAYS + 1)).date_naive();
    let mut params = openlens_sqlgen::Params::new();
    let mut env = String::new();
    if let Some(e) = environment {
        let p = params
            .set("env", e)
            .map_err(|_| EngineError::InvalidFilter("environment"))?;
        env = format!(" AND environment = {p}");
    }
    let q = q.with_params(&params);
    let list = rolled_days(&q, project, now)
        .await?
        .iter()
        .map(|d| format!("'{}'", d.format("%Y-%m-%d")))
        .collect::<Vec<_>>()
        .join(", ");
    // One row or more per environment, release, person and UTC day.
    let skip = if list.is_empty() {
        String::new()
    } else {
        format!(" AND date NOT IN ({list})")
    };
    let released = "release IS NOT NULL AND release <> '' AND environment NOT IN ('bot', 'agent')";
    let mut rows = format!(
        "SELECT environment, release, distinct_id, date AS day, count(*) AS events, \
         min(timestamp) AS first_ts, max(timestamp) AS last_ts FROM events \
         WHERE date >= '{since}' AND timestamp >= now() - INTERVAL '{WINDOW_DAYS} days' \
         AND {released} AND distinct_id <> '$server'{env}{skip} \
         GROUP BY environment, release, distinct_id, date"
    );
    if !list.is_empty() {
        rows.push_str(&format!(
            " UNION ALL SELECT environment, release, person AS distinct_id, date AS day, events, \
             first_ts, last_ts FROM person_day \
             WHERE date IN ({list}) AND {released} AND person <> '$server'{env}"
        ));
    }
    // With anonymous users, a person counts once a day, by the id they had
    // signed in when they had two that day (`cku_…` comes after `ck_…`), and
    // a release has the average of the days it was in use (D-322).
    let counted = q.daily(project).await?;
    let (who, id) = if counted.on() {
        ("on_day(distinct_id, day)", "max(distinct_id)")
    } else {
        ("distinct_id", "distinct_id")
    };
    // A person is first put on one row per release (and day), then counted.
    // Grouping goes to disk when memory runs short; the people that a
    // `count(DISTINCT …)` holds for one release have to fit in it (D-267).
    let totals = format!(
        "SELECT environment, release, count(*) AS everyone, \
         sum(CASE WHEN {USER} AND {OUTSIDE} THEN 1 ELSE 0 END) AS users, \
         sum(CASE WHEN {OUTSIDE} THEN 1 ELSE 0 END) AS visitors, sum(events) AS events, \
         date_part('epoch', min(first_ts)) AS first, date_part('epoch', max(last_ts)) AS last \
         FROM (SELECT environment, release, {id} AS distinct_id, sum(events) AS events, \
               min(first_ts) AS first_ts, max(last_ts) AS last_ts FROM ({rows}) AS r \
               GROUP BY environment, release, {who}) AS p \
         GROUP BY environment, release"
    );
    let totals = format!(
        "SELECT * FROM (SELECT *, row_number() OVER (ORDER BY everyone DESC, events DESC, \
         last DESC, environment, release) AS place FROM ({totals}) AS t) AS r \
         ORDER BY place > {}, last DESC LIMIT {MAX_RELEASES}",
        MAX_RELEASES / 2
    );
    // An id of one day changes at midnight UTC: the days are those of UTC then.
    let days = crate::board_people::on_local_days(
        &f.on_days_of(counted),
        (since, now.date_naive()),
        "environment, release, distinct_id",
        &rows,
    )?;
    let daily = format!(
        "SELECT environment, release, day, \
         sum(CASE WHEN {OUTSIDE} THEN 1 ELSE 0 END) AS visitors, count(*) AS everyone, \
         date_part('epoch', min(first_ts)) AS first \
         FROM (SELECT environment, release, day, {id} AS distinct_id, min(first_ts) AS first_ts \
               FROM {days} GROUP BY environment, release, day, {who}) AS p \
         GROUP BY environment, release, day"
    );
    let daily = format!(
        "SELECT * FROM (SELECT *, count(*) OVER () AS total, \
         row_number() OVER (PARTITION BY day ORDER BY everyone DESC, first DESC, \
         environment, release) AS place, \
         row_number() OVER (PARTITION BY day, environment ORDER BY everyone DESC, first DESC, \
         release) AS in_environment FROM ({daily}) AS d) AS r"
    );
    let daily = format!(
        "SELECT * FROM (SELECT *, row_number() OVER (PARTITION BY day ORDER BY place > {}, \
         in_environment, place) AS kept FROM ({daily}) AS d) AS r \
         WHERE total <= {ROWS} OR kept <= {MAX_PER_DAY} ORDER BY day DESC LIMIT {ASK}",
        MAX_PER_DAY / 2
    );
    let (totals, daily) = futures::try_join!(q.sql(project, &totals), q.sql(project, &daily))?;
    // The latest days first: a cut read lacks the oldest ones.
    let (rows, cut) = whole(daily, "day");
    let read_from = cut
        .then(|| rows.last().and_then(|r| text(r, "day")))
        .flatten();
    let many = rows.first().is_some_and(|r| int(r, "total") > ROWS as i64);
    let partial = cut || many;
    let visited = visited(&rows);
    let mut daily: HashMap<String, Vec<Daily>> = HashMap::new();
    for row in &rows {
        let env = text(row, "environment").unwrap_or_default();
        let visitors = visitors_of(row, &env, &visited);
        daily.entry(env).or_default().push(Daily {
            day: text(row, "day").unwrap_or_default(),
            release: text(row, "release").unwrap_or_default(),
            visitors,
            first: float(row, "first") as i64,
        });
    }
    let totals = totals
        .rows
        .iter()
        .map(|row| {
            let (first, last) = (float(row, "first"), float(row, "last"));
            let people = |daily: openlens_query::Daily, n: i64| {
                daily.mean_between(n, first as i64, last as i64)
            };
            let date = |t: f64| DateTime::from_timestamp(t as i64, 0).map(|t| t.date_naive());
            let days = date(first)
                .zip(date(last))
                .filter(|_| counted.on())
                .map(|(from, to)| counted.days_between(from, to));
            Total {
                environment: text(row, "environment").unwrap_or_default(),
                release: text(row, "release").unwrap_or_default(),
                users: people(counted, int(row, "users")),
                average: days.map(|n| int(row, "users") as f64 / n as f64),
                all_visitors: people(counted.of_all(), int(row, "visitors")),
                events: int(row, "events"),
                first,
                last,
            }
        })
        .collect();
    Ok(Traffic {
        tz: tz.to_owned(),
        environment: environment.map(str::to_owned),
        totals,
        daily,
        read_from,
        kept_per_day: many.then_some(MAX_PER_DAY),
        partial,
    })
}

impl Traffic {
    /// The releases, with the `builds` and the `deploys` recorded for the
    /// project (see [`releases`]).
    #[must_use]
    pub fn releases(&self, builds: &[ReleaseBuild], deploys: &[Deploy]) -> Releases {
        let (totals, tz) = (&self.totals, self.tz.as_str());
        // Oldest first, per environment.
        let mut order: HashMap<&str, Vec<(f64, String)>> = HashMap::new();
        for t in totals {
            order
                .entry(t.environment.as_str())
                .or_default()
                .push((t.first, t.release.clone()));
        }
        let mut state: HashMap<&str, HashMap<String, (State, f64)>> = HashMap::new();
        for (env, mut o) in order {
            o.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
            let o: Vec<String> = o.into_iter().map(|x| x.1).collect();
            let d = self.daily.get(env).map(Vec::as_slice).unwrap_or_default();
            let mut s = states(d, &o);
            if self.partial
                && let Some((_, older)) = o.split_last()
            {
                // Seen only on the missing days, or never among the
                // releases kept for a day, with newer releases since.
                for r in older {
                    s.entry(r.clone()).or_insert((State::Superseded, 0.0));
                }
            }
            state.insert(env, s);
        }
        let first_in = |environment: &str| {
            totals
                .iter()
                .filter(move |t| t.environment == environment)
                .map(|t| (t.release.clone(), t.first as i64))
                .collect::<Vec<_>>()
        };
        let staged = first_in(STAGING).into_iter().collect();
        let promoted = staging(&first_in(PRODUCTION), &staged, builds);

        let mut releases: Vec<Release> = totals
            .iter()
            .map(|t| {
                let (st, share) = state
                    .get(t.environment.as_str())
                    .and_then(|s| s.get(&t.release))
                    .copied()
                    .unwrap_or((State::RollingOut, 0.0));
                let promo = (t.environment == PRODUCTION)
                    .then(|| promoted.get(&t.release))
                    .flatten();
                Release {
                    release: t.release.clone(),
                    environment: t.environment.clone(),
                    state: st,
                    share,
                    first_seen: local(t.first, tz),
                    last_seen: local(t.last, tz),
                    users: t.users,
                    users_change: None,
                    all_visitors: t.all_visitors,
                    events: t.events,
                    staging_secs: promo.map(|p| p.0),
                    staged_as: promo.map(|p| p.1.clone()),
                    deployed_at: None,
                    deploy: None,
                    finding: None,
                    runtime: None,
                    changes: None,
                }
            })
            .collect();
        let seen: Vec<Seen> = totals
            .iter()
            .map(|t| Seen {
                environment: t.environment.clone(),
                release: t.release.clone(),
                first: t.first as i64,
            })
            .collect();
        let environment = self.environment.as_deref();
        let rows = with_deploys(&mut releases, deploys, &seen, environment, tz);
        releases.sort_by(|a, b| {
            env_rank(&a.environment)
                .cmp(&env_rank(&b.environment))
                .then_with(|| b.first_seen.cmp(&a.first_seen))
                .then_with(|| a.release.cmp(&b.release))
        });
        self.compare_users(&mut releases);
        Releases {
            audience: None,
            days: WINDOW_DAYS,
            timezone: self.tz.clone(),
            measure: "distinct visitors per day, logged in or not",
            releases,
            deploys: rows,
            deploy_hook: None,
            notes: crate::release_git::ListedNotes::default(),
            armed: Vec::new(),
            changes_left_out: 0,
            latest: None,
            read_from: self.read_from.clone(),
            kept_per_day: self.kept_per_day,
            daily: self.daily.clone(),
        }
    }

    /// Fill [`Release::users_change`] of `releases`, listed with the newest
    /// first within an environment.
    fn compare_users(&self, releases: &mut [Release]) {
        let averages: HashMap<(&str, &str), f64> = self
            .totals
            .iter()
            .filter_map(|t| Some(((t.environment.as_str(), t.release.as_str()), t.average?)))
            .collect();
        let average = |r: &Release| {
            let of = (r.environment.as_str(), r.release.as_str());
            averages.get(&of).copied()
        };
        let changes: Vec<Option<f64>> = releases
            .iter()
            .zip(releases.iter().skip(1))
            .map(|(r, older)| {
                let before = average(older).filter(|n| *n > 0.0)?;
                (r.environment == older.environment).then_some((average(r)? - before) / before)
            })
            .collect();
        for (r, change) in releases.iter_mut().zip(changes) {
            r.users_change = change;
        }
    }
}

/// Add the deploys to the releases: each release's deploy time and last
/// status, and a row for the deploys tied to no release with traffic
/// (each failed or rolled-back one; of those that name nothing, only the
/// environment's latest when it started or succeeded, so a start and its
/// end are one row). Returns the deploys as listed, newest first.
fn with_deploys(
    releases: &mut Vec<Release>,
    deploys: &[Deploy],
    seen: &[Seen],
    environment: Option<&str>,
    tz: &str,
) -> Vec<DeployRow> {
    let ds: Vec<Deploy> = deploys
        .iter()
        .filter(|d| environment.is_none_or(|e| d.environment == e))
        .filter(|d| Status::parse(&d.status).is_some())
        .cloned()
        .collect();
    let tied = deploys::link(&ds, seen);
    type Key = (String, String);
    let mut last: HashMap<Key, Status> = HashMap::new();
    let mut ok_at: HashMap<Key, i64> = HashMap::new();
    let mut alone: Vec<(Key, Status, i64, bool)> = Vec::new();
    let mut rows = Vec::with_capacity(ds.len());
    for (d, t) in ds.iter().zip(&tied) {
        let Some(st) = Status::parse(&d.status) else {
            continue;
        };
        let at = local(d.at as f64, tz);
        rows.push(DeployRow {
            environment: d.environment.clone(),
            release: t.clone(),
            reported_release: d.release.clone(),
            commit: d.commit.clone(),
            status: st,
            at: at.clone(),
            source: d.source.clone(),
        });
        match t {
            Some(r) => {
                let k = (d.environment.clone(), r.clone());
                if st == Status::Succeeded {
                    ok_at.insert(k.clone(), d.at);
                }
                last.insert(k, st);
            }
            None => {
                let named = d.release.is_some() || d.commit.is_some();
                let k = (d.environment.clone(), deploys::label(d, &at));
                if named {
                    alone.retain(|(x, ..)| *x != k);
                }
                alone.push((k, st, d.at, named));
            }
        }
    }
    for r in releases.iter_mut() {
        let k = (r.environment.clone(), r.release.clone());
        r.deploy = last.get(&k).copied();
        r.deployed_at = ok_at.get(&k).map(|t| local(*t as f64, tz));
    }
    // Of the unnamed deploys still deploying, the environment's latest only.
    let mut latest_unnamed: HashMap<String, i64> = HashMap::new();
    for ((env, _), _, at, named) in &alone {
        if !named {
            let e = latest_unnamed.entry(env.clone()).or_insert(*at);
            *e = (*e).max(*at);
        }
    }
    for ((env, label), st, at, named) in alone {
        let state = match st {
            Status::Failed => State::Failed,
            Status::RolledBack => State::RolledBack,
            Status::Started | Status::Succeeded => {
                if !named && latest_unnamed.get(&env) != Some(&at) {
                    continue;
                }
                State::Deploying
            }
        };
        let when = local(at as f64, tz);
        releases.push(Release {
            release: label,
            environment: env,
            state,
            share: 0.0,
            first_seen: when.clone(),
            last_seen: when.clone(),
            users: 0,
            users_change: None,
            all_visitors: 0,
            events: 0,
            staging_secs: None,
            staged_as: None,
            deployed_at: (st == Status::Succeeded).then_some(when),
            deploy: Some(st),
            finding: None,
            runtime: None,
            changes: None,
        });
    }
    by_deploys(releases, &ds, &tied, seen, tz);
    rows.reverse();
    rows
}

/// With deploy records, one release is live per environment (#986): the
/// one of the latest succeeded deploy that names a release or a commit.
/// Every release deployed or first seen before it, still shown live,
/// rolling out or deploying, is superseded, with traffic or none: open
/// tabs keep sending an old release's name until they reload, which is
/// its share, not its state. The traffic's states stay when the records
/// fall behind it (a release with no deploy first seen after the latest
/// one), or when a later deploy was rolled back.
fn by_deploys(
    releases: &mut [Release],
    ds: &[Deploy],
    tied: &[Option<String>],
    seen: &[Seen],
    tz: &str,
) {
    type Key = (String, String);
    // When each release came: its first event or its first deploy.
    let mut came: HashMap<Key, i64> = HashMap::new();
    for s in seen {
        came.insert((s.environment.clone(), s.release.clone()), s.first);
    }
    let mut live: HashMap<String, (i64, String)> = HashMap::new();
    for (d, t) in ds.iter().zip(tied) {
        let key = t
            .clone()
            .unwrap_or_else(|| deploys::label(d, &local(d.at as f64, tz)));
        let c = came
            .entry((d.environment.clone(), key.clone()))
            .or_insert(d.at);
        *c = (*c).min(d.at);
        let named = t.is_some() || d.release.is_some() || d.commit.is_some();
        if named && Status::parse(&d.status) == Some(Status::Succeeded) {
            let l = live
                .entry(d.environment.clone())
                .or_insert((d.at, key.clone()));
            if d.at >= l.0 {
                *l = (d.at, key);
            }
        }
    }
    for (env, (at, name)) in &live {
        let when = |r: &Release| came.get(&(env.clone(), r.release.clone())).copied();
        let behind = releases.iter().any(|r| {
            r.environment == *env
                && r.release != *name
                && r.deploy.is_none()
                && when(r).is_some_and(|t| t > *at)
        });
        let rolled_back = ds.iter().any(|d| {
            d.environment == *env
                && d.at > *at
                && Status::parse(&d.status) == Some(Status::RolledBack)
        });
        if behind || rolled_back {
            continue;
        }
        for r in releases.iter_mut().filter(|r| r.environment == *env) {
            if r.release == *name {
                r.state = State::Live;
            } else if matches!(r.state, State::Live | State::RollingOut | State::Deploying)
                && when(r).is_some_and(|t| t <= *at)
            {
                r.state = State::Superseded;
            }
        }
    }
}

#[cfg(test)]
mod tests;
