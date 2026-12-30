//! What a release's comparison reads (#522, #1145, D-210): the numbers of
//! the releases of one environment, in a few grouped queries, and those
//! of what the release is compared with ([`Against`]): the days before its
//! first event (`verdict_read/period.rs`: one query per family), or
//! another release. The caller chooses; nothing here widens a period or
//! joins releases because they are small.
//!
//! - **Sessions** (users, bounces, errors, tasks): `session_day` for the
//!   closed days rolled with the map in force, the events for the others
//!   (D-047), as the board's releases table reads them.
//! - **Features of the map**: `session_feature_day` the same way (D-054):
//!   who used each, and who reached its success event; the `$error` events
//!   for the errors on it (`verdict_read/used.rs`).
//! - **Performance**: `session_day` the same way (D-374,
//!   `verdict_read/visits.rs`).
//! - **New error groups**: a scan of the `$error` events only, grouped by
//!   the Errors page's fingerprint; a group is new in the release of its
//!   first occurrence in the 90 days.
//! - **Web Vitals**: a scan of the `$vital` events only, p75 per release.
//! - **Server routes** (#594): the `$request_stats` of each release,
//!   summed per route ([`crate::routes`]).
//! - **Runtime** (#610): the `$runtime_stats` of each release
//!   ([`crate::runtime`]).
//! - **Outgoing dependencies** (#608): the `$client_stats` of each
//!   release, summed per host ([`crate::dependencies`]).
//! - **How people feel** (#1119, D-179): the `$mood` answers of each
//!   release, counted per level.
//!
//! The team's own users are left out, as on the board, and a release's
//! users are the people identified in it (#950, D-150).

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Duration, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;

use crate::board_people;
use crate::board_sessions::SessionRows;
use crate::errors::{FINGERPRINT, SERVER_ERROR};
use crate::goals::Goal;
use crate::keylist;
use crate::population::per_day_between;
use crate::releases::Release;
use crate::session_over::still;
use crate::verdict::{self, BASELINE_DAYS, Baseline, NewError, Report, Side, VitalP75};
use crate::whole::among;
use crate::{Filters, OCCURRENCES, Result, Span, float, int, lookups, source, text};

mod pairs;
mod period;
mod used;
mod visits;

pub(crate) use pairs::counts_of_pairs;

/// Days read (the releases' window).
const DAYS: i64 = crate::releases::WINDOW_DAYS;
/// Days before a release a caller may ask for at most: a bound on the
/// read, not on what is worth comparing.
pub const MAX_BASELINE_DAYS: i64 = 28;
/// Rows read at most per query.
const MAX_ROWS: usize = 5_000;

/// The features with a success event (key, event) and what counts as a
/// completed task, as the board counts them: the map's success events, or
/// any feature use without them.
fn tasks(map: Option<(&FeatureMap, i64)>) -> Result<(Vec<(String, String)>, String)> {
    let successes: Vec<(String, String)> = map
        .map(|(m, _)| {
            m.features
                .iter()
                .filter_map(|x| Some((x.key.clone(), x.success.clone()?)))
                .collect()
        })
        .unwrap_or_default();
    let task = if successes.is_empty() {
        "feature IS NOT NULL".to_owned()
    } else {
        keylist::among("event", successes.iter().map(|(_, e)| e.as_str()))?
    };
    Ok((successes, task))
}

/// The user of a session, null when it has none (#950, D-150, D-191):
/// [`crate::USER`] over the rows of one session, so a session that starts
/// logged out, or that also holds server events, still counts its user.
/// `count(DISTINCT s.uid)` is then the users of the sessions `s`; over
/// several days, put it through `on_day` first (D-322).
pub(crate) const SESSION_USER: &str = "min(CASE WHEN is_user(distinct_id) THEN distinct_id END)";

/// The numbers of release `this` and of `others` in `environment` over the
/// last `days` days (at most 90), by release name. What grows with the
/// number of releases (error groups, features, routes, hosts) is read for
/// those only: over every release of the period, a new one is the first a
/// cut read leaves out.
async fn sides(
    q: &QueryEngine,
    project: &str,
    environment: &str,
    map: Option<(&FeatureMap, i64)>,
    (now, days): (DateTime<Utc>, i64),
    (this, others): (&str, &[&str]),
) -> Result<HashMap<String, Side>> {
    let days = days.clamp(1, DAYS);
    let f = Filters {
        environment: environment.to_owned(),
        ..Filters::default()
    };
    let mut params = f.params()?;
    let compared = [&[this][..], others].concat();
    let first_in = among(&mut params, "g.release", &compared);
    let used_in = among(&mut params, "release", &compared);
    let q = &q.with_params(&params);
    let src = source(map.map(|(m, _)| m));
    let role = map.map_or_else(|| "role".to_owned(), |(m, _)| lookups(m).0);
    let (successes, task) = tasks(map)?;
    let version = map.map(|(_, v)| v);
    let (rolled_sessions, rolled_features) = futures::try_join!(
        board_people::rolled_days(q, project, "session_day", version, now),
        board_people::rolled_days(q, project, "session_feature_day", version, now),
    )?;
    let sessions = SessionRows {
        src: &src,
        role: role.clone(),
        task: &task,
        rolled: rolled_sessions,
        now,
        // Task completion comes from the features query below.
        completion: None,
    };
    let kpis_sql = format!(
        "SELECT s.release AS release, count(DISTINCT s.uid) AS user_days, {users} AS users, \
         count(*) AS sessions, \
         sum(CASE WHEN n <= 1 THEN 1 ELSE 0 END) AS bounced, \
         sum(CASE WHEN errors > 0 THEN 1 ELSE 0 END) AS bad, \
         sum(CASE WHEN still = 0 THEN 1 ELSE 0 END) AS ended, \
         sum(CASE WHEN tasks > 0 AND still = 0 THEN 1 ELSE 0 END) AS with_task, sum(tasks) AS tasks, \
         avg(CASE WHEN n > 1 THEN secs END) AS avg_secs \
         FROM (SELECT release, session_id, on_day({SESSION_USER}, min(first_ts)) AS uid, \
               min(first_ts) AS t0, sum(n) AS n, \
               date_part('epoch', max(last_ts)) - date_part('epoch', min(first_ts)) AS secs, \
               sum(errors) AS errors, sum(tasks) AS tasks, {still} AS still \
               FROM {rows} WHERE release IS NOT NULL GROUP BY release, session_id) s \
         GROUP BY s.release ORDER BY sessions DESC LIMIT {MAX_ROWS}",
        users = per_day_between("count(DISTINCT s.uid)", "min(s.t0)", "max(s.t0)"),
        still = still("last_ts", now),
        rows = sessions.rows(&f, Span::days(days))?
    );
    let w = f.clause_at(days, now)?;
    let errors_sql = format!(
        "WITH e AS (SELECT distinct_id, release, timestamp, error_message AS msg, error_source AS source, \
           {SERVER_ERROR} AS srv, {OCCURRENCES} AS occ \
           FROM {src} WHERE {w} AND event = '$error'), \
         g AS (SELECT distinct_id, release, timestamp, msg, srv, occ, {FINGERPRINT} AS fp FROM e), \
         fr AS (SELECT fp, first_value(release ORDER BY timestamp) AS rel FROM g GROUP BY fp) \
         SELECT g.release AS release, g.fp AS fp, min(g.msg) AS sample, \
         {hit} AS users, sum(g.occ) AS n, max(g.srv) AS server \
         FROM g JOIN fr ON g.fp = fr.fp AND g.release = fr.rel WHERE {first_in} \
         GROUP BY g.release, g.fp ORDER BY users DESC, n DESC LIMIT {MAX_ROWS}",
        hit = per_day_between(
            "count(DISTINCT CASE WHEN is_user(g.distinct_id) THEN on_day(g.distinct_id, g.timestamp) END)",
            "min(g.timestamp)",
            "max(g.timestamp)"
        ),
    );
    let vitals_sql = format!(
        "SELECT release, vital_name AS name, approx_percentile_cont(vital_value, 0.75) AS p75, \
         count(*) AS samples FROM {src} WHERE {w} AND event = '$vital' AND release IS NOT NULL \
         AND vital_name IN ('LCP', 'INP', 'CLS') AND vital_value IS NOT NULL AND {waited} \
         GROUP BY release, vital_name LIMIT {MAX_ROWS}",
        waited = crate::vitals::waited()
    );
    // Per release and feature of the map: who used it, the sessions with an
    // error on it, and those over that reached its success event.
    let features_sql = map
        .map(|_| {
            let rows = used::Rows {
                src: &src,
                role: &role,
                task: &task,
                rolled: &rolled_features,
            };
            Ok::<_, crate::EngineError>(format!(
                "SELECT release, feature, count(DISTINCT x.uid) AS users, {counts} \
                 FROM (SELECT release, session_id, feature, on_day({SESSION_USER}, min(t0)) AS uid, \
                       sum(ok) AS ok, sum(bad) AS bad, max(still) AS still FROM ({rows}) r \
                       WHERE {used_in} GROUP BY release, session_id, feature) x \
                 GROUP BY release, feature ORDER BY sessions DESC, used DESC, feature \
                 LIMIT {MAX_ROWS}",
                counts = used::COUNTS,
                rows = rows.sql(&f, days, now)?,
            ))
        })
        .transpose()?;
    let features_fut = async {
        match &features_sql {
            Some(s) => Some(q.sql(project, s).await),
            None => None,
        }
    };
    // The answers to the mood check per level (#1119, D-179).
    let mood_sql = format!(
        "SELECT release, {} FROM (SELECT release, {} AS level FROM {src} \
         WHERE {w} AND event = '{}' AND release IS NOT NULL) a GROUP BY release LIMIT {MAX_ROWS}",
        crate::mood_score::per_level(),
        crate::mood_score::level(),
        openlens_event::names::MOOD
    );
    let since = (now - chrono::Duration::days(days + 1))
        .format("%Y-%m-%d")
        .to_string();
    let (kpis, errors, vitals, features, routes, runtime, dependencies, mood) = futures::join!(
        q.sql(project, &kpis_sql),
        q.sql(project, &errors_sql),
        q.sql(project, &vitals_sql),
        features_fut,
        crate::routes::by_release(
            q,
            project,
            environment,
            &since,
            map.map(|(m, _)| m),
            (this, others)
        ),
        crate::runtime::by_release(q, project, environment, &since),
        crate::dependencies::by_release(q, project, environment, &since, &compared),
        q.sql(project, &mood_sql),
    );
    let mut out: HashMap<String, Side> = HashMap::new();
    for r in &kpis?.rows {
        let mut side = kpis_side(r);
        side.completion = !successes.is_empty();
        out.insert(side.release.clone(), side);
    }
    for r in &errors?.rows {
        if let Some(s) = text(r, "release").and_then(|x| out.get_mut(&x)) {
            s.new_errors.push(NewError {
                fingerprint: text(r, "fp").unwrap_or_default(),
                sample: text(r, "sample").unwrap_or_else(|| "(no message)".into()),
                users: int(r, "users"),
                count: int(r, "n"),
                server: int(r, "server") > 0,
            });
        }
    }
    for r in &vitals?.rows {
        if let Some(s) = text(r, "release").and_then(|x| out.get_mut(&x)) {
            s.vitals.push(VitalP75 {
                name: text(r, "name").unwrap_or_default(),
                p75: float(r, "p75"),
                samples: int(r, "samples"),
            });
        }
    }
    for r in &mood?.rows {
        if let Some(s) = text(r, "release").and_then(|x| out.get_mut(&x)) {
            s.mood = crate::mood_score::answers_of(r).levels;
        }
    }
    if let (Some(features), Some((m, _))) = (features, map) {
        let ours = used::Features::of(m, &successes);
        for r in &features?.rows {
            if let Some(s) = text(r, "release").and_then(|x| out.get_mut(&x)) {
                used::put(s, r, &ours);
            }
        }
    }
    // Server routes (#594): a release with no stats has none.
    for (release, list) in routes? {
        out.entry(release.clone())
            .or_insert_with(|| Side {
                release,
                ..Side::default()
            })
            .routes = list;
    }
    // Runtime (#610): the same, a release without stats has no runtime.
    for r in runtime? {
        out.entry(r.release.clone())
            .or_insert_with(|| Side {
                release: r.release,
                ..Side::default()
            })
            .runtime = Some(r.stat);
    }
    // Outgoing dependencies (#608): a release without client stats has
    // none.
    for (release, list) in dependencies? {
        out.entry(release.clone())
            .or_insert_with(|| Side {
                release,
                ..Side::default()
            })
            .dependencies = list;
    }
    Ok(out)
}

/// One release's sessions, users, bounces, errors and tasks from a row of
/// the sessions query.
fn kpis_side(r: &serde_json::Map<String, serde_json::Value>) -> Side {
    Side {
        release: text(r, "release").unwrap_or_default(),
        users: int(r, "users"),
        user_days: int(r, "user_days"),
        sessions: int(r, "sessions"),
        bounced: int(r, "bounced"),
        error_sessions: int(r, "bad"),
        ended_sessions: int(r, "ended"),
        task_sessions: int(r, "with_task"),
        tasks: int(r, "tasks"),
        avg_secs: float(r, "avg_secs"),
        ..Side::default()
    }
}

/// Which environment is read, and with what.
#[derive(Clone, Copy)]
pub struct Scope<'a> {
    /// The environment read.
    pub environment: &'a str,
    /// The zone `releases.list` wrote its times in.
    pub tz: &'a str,
    /// The project's feature map and its version.
    pub map: Option<(&'a FeatureMap, i64)>,
    /// The project's goals (they count in production only).
    pub goals: &'a [Goal],
    /// The features each release touched, by release (#576): compared
    /// first.
    pub touched: &'a HashMap<String, Vec<String>>,
}

/// What a release is compared with: the caller chooses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Against {
    /// The days before its first event, 1 to [`MAX_BASELINE_DAYS`].
    Days(i64),
    /// Another release of the environment.
    Release(String),
}

impl Default for Against {
    fn default() -> Self {
        Self::Days(BASELINE_DAYS)
    }
}

/// `release` compared with `against`, at `now`. `releases` are the scope's
/// environment's, as `releases.list` returns them. None when the release,
/// or the one it is compared with, has no traffic there.
///
/// # Errors
/// A failed query.
pub async fn compare_release(
    q: &QueryEngine,
    project: &str,
    scope: Scope<'_>,
    releases: &[Release],
    release: &str,
    against: &Against,
    now: DateTime<Utc>,
) -> Result<Option<Report>> {
    let ours = ordered(releases, scope.environment, scope.tz);
    let Some(at) = ours.iter().position(|(_, r)| r.release == release) else {
        return Ok(None);
    };
    compare_at(q, project, scope, &ours, at, against, (now, DAYS)).await
}

/// [`compare_release`] for a page (#1368): the answer is kept as
/// [`compare_latest`] keeps its own, so that a page opened again does not
/// read both releases again.
///
/// # Errors
/// A failed query.
pub async fn compare_release_kept(
    q: &QueryEngine,
    project: &str,
    scope: Scope<'_>,
    releases: &[Release],
    release: &str,
    against: &Against,
    now: DateTime<Utc>,
) -> Result<Option<Report>> {
    let Some(key) = latest_key(&scope, releases, now) else {
        return Ok(None);
    };
    let key = format!("{key} {release:?} {against:?}");
    let read = compare_release(q, project, scope, releases, release, against, now);
    let kept = q.kept();
    let r = kept.get(project, "release pair", key, |_| LATEST_FOR, Box::pin(read));
    Ok(r.await?.value)
}

/// The newest release with traffic compared with the [`BASELINE_DAYS`]
/// before it (#748): what the board shows. It reads the days since that
/// period starts, not the 90 days: a new error group is then one not seen
/// since then.
///
/// The answer is kept for [`LATEST_FOR`] per project, environment, map
/// version, last closed day, releases, goals and the features each release
/// touched (#748), or until an erasure (D-266): the grouped queries over the
/// release's days were paid again on every recompute of every board. A new
/// release, a new day or a new map is another key.
///
/// # Errors
/// A failed query.
pub async fn compare_latest(
    q: &QueryEngine,
    project: &str,
    scope: Scope<'_>,
    releases: &[Release],
    now: DateTime<Utc>,
) -> Result<Option<Report>> {
    let Some(key) = latest_key(&scope, releases, now) else {
        return Ok(None);
    };
    let read = Box::pin(compare_latest_now(q, project, scope, releases, now));
    let kept = q.kept();
    let r = kept.get(project, "latest release", key, |_| LATEST_FOR, read);
    Ok(r.await?.value)
}

/// [`compare_latest`], computed: never the kept answer.
async fn compare_latest_now(
    q: &QueryEngine,
    project: &str,
    scope: Scope<'_>,
    releases: &[Release],
    now: DateTime<Utc>,
) -> Result<Option<Report>> {
    let ours = ordered(releases, scope.environment, scope.tz);
    let Some((start, _)) = ours.last() else {
        return Ok(None);
    };
    let from = *start - Duration::days(BASELINE_DAYS);
    let days = ((now - from).num_days() + 2).clamp(1, DAYS);
    let against = Against::default();
    compare_at(
        q,
        project,
        scope,
        &ours,
        ours.len() - 1,
        &against,
        (now, days),
    )
    .await
}

/// How long the board's comparison is reused: a release going bad still
/// shows within minutes (`releases.report` always reads now).
pub(crate) const LATEST_FOR: std::time::Duration = std::time::Duration::from_secs(600);

/// What [`compare_latest`]'s answer depends on besides the data of the day:
/// none when the environment has no release with traffic (nothing is read
/// then).
fn latest_key(scope: &Scope<'_>, releases: &[Release], now: DateTime<Utc>) -> Option<String> {
    use std::hash::{Hash, Hasher};
    let ours = ordered(releases, scope.environment, scope.tz);
    let newest = ours.last()?.1;
    // The days before the newest hold the releases that ran in them: every
    // release and the features it touched. Not its first event: that of the
    // oldest is the first one within the 90 days read, so it moves with them,
    // every minute.
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for (_, r) in &ours {
        (&r.release, scope.touched.get(&r.release)).hash(&mut h);
    }
    Some(format!(
        "{:?} {:?} {} {:?} {:x} {:?}",
        scope.environment,
        scope.map.map(|(_, v)| v),
        openlens_query::last_closed(now),
        (&newest.release, &newest.first_seen),
        h.finish(),
        scope.goals,
    ))
}

/// The releases of `environment` with traffic in `releases`, oldest first
/// (by first seen, read in `tz`, then by name).
pub(crate) fn ordered<'a>(
    releases: &'a [Release],
    environment: &str,
    tz: &str,
) -> Vec<(DateTime<Utc>, &'a Release)> {
    let mut ours: Vec<(DateTime<Utc>, &Release)> = releases
        .iter()
        .filter(|r| r.environment == environment && r.events > 0)
        .filter_map(|r| Some((crate::board_window::parse_local(&r.first_seen, tz)?, r)))
        .collect();
    ours.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.release.cmp(&b.1.release)));
    ours
}

/// Whether `side` has anything to compare a release with.
fn measured(side: &Side) -> bool {
    side.sessions > 0 || !side.routes.is_empty() || side.runtime.is_some()
}

/// The release at `at` in `ours` (oldest first) compared with `against`,
/// its numbers read over the last `days` days.
async fn compare_at(
    q: &QueryEngine,
    project: &str,
    scope: Scope<'_>,
    ours: &[(DateTime<Utc>, &Release)],
    at: usize,
    against: &Against,
    (now, days): (DateTime<Utc>, i64),
) -> Result<Option<Report>> {
    let Scope {
        environment,
        tz,
        map,
        goals,
        touched,
    } = scope;
    let Some((start, this)) = ours.get(at).copied() else {
        return Ok(None);
    };
    let audience = crate::audience::read(q, project, now).await?;
    // The releases it is compared with: the one named, or those that ran in
    // the days before.
    let before = |d: i64| start - Duration::days(d.clamp(1, MAX_BASELINE_DAYS));
    let others: Vec<&str> = match against {
        Against::Release(name) => vec![name.as_str()],
        Against::Days(d) => ours
            .iter()
            .enumerate()
            .take(at)
            .filter(|(k, _)| ours.get(k + 1).is_none_or(|(next, _)| *next > before(*d)))
            .map(|(_, (_, r))| r.release.as_str())
            .collect(),
    };
    let compared = (this.release.as_str(), others.as_slice());
    let per_release = sides(q, project, environment, map, (now, days), compared).await?;
    let side_of = |name: &str| {
        per_release.get(name).cloned().unwrap_or_else(|| Side {
            release: name.to_owned(),
            ..Side::default()
        })
    };
    let (mut previous, baseline, from) = match against {
        Against::Release(name) => {
            let Some((t, r)) = ours.iter().copied().find(|(_, r)| r.release == *name) else {
                return Ok(None);
            };
            let side = side_of(name);
            let end = crate::board_window::parse_local(&r.last_seen, tz).unwrap_or(t);
            let baseline = Baseline {
                from: r.first_seen.clone(),
                to: r.last_seen.clone(),
                days: (end - t).num_days().max(1),
                sessions: side.sessions,
                release: Some(name.clone()),
            };
            (side, baseline, t)
        }
        Against::Days(d) => {
            let d = (*d).clamp(1, MAX_BASELINE_DAYS);
            let from = before(d);
            let mut side = period::read(q, project, environment, map, now, (from, start)).await?;
            side.release = format!("the {d} days before");
            // Server routes, runtime and outgoing dependencies are
            // measured per release: from the releases that ran then.
            let ran: Vec<Side> = others.iter().copied().map(&side_of).collect();
            verdict::server_side(&mut side, &ran);
            let local = |t: DateTime<Utc>| crate::releases::local(t.timestamp() as f64, tz);
            let baseline = Baseline {
                from: local(from),
                to: local(start),
                days: d,
                sessions: side.sessions,
                release: None,
            };
            (side, baseline, from)
        }
    };
    let mut current = side_of(&this.release);
    // Performance of both, read apart: a visit is not a session.
    let until = |r: &Release| crate::board_window::parse_local(&r.last_seen, tz).unwrap_or(now);
    let (to, with) = match against {
        Against::Release(name) => {
            let r = ours.iter().find(|(_, r)| r.release == *name);
            (r.map_or(now, |(_, r)| until(r)), Some(name.as_str()))
        }
        Against::Days(_) => (start, None),
    };
    let parts = [
        visits::Part {
            release: Some(&this.release),
            from: start,
            to: until(this),
        },
        visits::Part {
            release: with,
            from,
            to,
        },
    ];
    let mut read = visits::read(q, project, environment, now, &parts)
        .await?
        .into_iter();
    current.performance = read.next().flatten();
    previous.performance = read.next().flatten();
    current.touched = touched.get(&this.release).cloned().unwrap_or_default();
    // The map's stages now (#1080, D-172).
    if let Some((m, _)) = map {
        verdict::set_stages(&mut current, m);
    }
    let compared = measured(&previous);
    let goals = if environment == crate::releases::PRODUCTION {
        goals
    } else {
        &[]
    };
    let mut report = verdict::compare(
        audience,
        environment,
        &current,
        compared.then_some(&previous),
        (now - start).num_hours().max(0),
        goals,
    );
    // Which releases changed what between the two: this one, and those
    // that came out since the period compared with starts.
    let mut touched_by: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (t, r) in ours {
        let between = *t >= from.min(start) && *t <= start.max(from);
        if !between || baseline.release.as_deref() == Some(r.release.as_str()) {
            continue;
        }
        for f in touched.get(&r.release).into_iter().flatten() {
            touched_by
                .entry(f.clone())
                .or_default()
                .push(r.release.clone());
        }
    }
    report.touched_by = touched_by;
    report.baseline = Some(baseline);
    Ok(Some(report))
}

#[cfg(test)]
mod tests;
