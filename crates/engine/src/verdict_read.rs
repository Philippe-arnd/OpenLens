//! What the release verdict reads (#522, D-067): the numbers of every
//! release of one environment over the last 90 days, in four grouped
//! queries, then each release compared with the one before it
//! ([`crate::verdict::compare`]).
//!
//! - **Sessions** (users, bounces, errors, tasks): `session_day` for the
//!   closed days rolled with the map in force, the events for the others
//!   (D-047), as the board's releases table reads them.
//! - **Features with a success event**: `session_feature_day` the same
//!   way (D-054).
//! - **New error groups**: a scan of the `$error` events only, grouped by
//!   the Errors page's fingerprint; a group is new in the release of its
//!   first occurrence in the 90 days.
//! - **Web Vitals**: a scan of the `$vital` events only, p75 per release.
//! - **Server routes** (#594): the `$request_stats` of each release,
//!   summed per route ([`crate::routes`]).
//! - **Runtime** (#610): the `$runtime_stats` of each release
//!   ([`crate::runtime`]).
//! - **Outgoing dependencies** (#608): the `$client_stats` of each
//!   release, summed per host ([`crate::dependencies`]), shown only.
//!
//! The team's own users are left out, as on the board, and a release's
//! users are the people identified in it (#950, D-150).

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;

use crate::board_people;
use crate::board_sessions::SessionRows;
use crate::errors::{FINGERPRINT, SERVER_ERROR};
use crate::goals::Goal;
use crate::releases::Release;
use crate::verdict::{self, FeatureUse, NewError, Report, Side, VitalP75};
use crate::{Filters, OCCURRENCES, Result, Span, float, int, lit, lookups, source, text};

/// Days read (the releases' window).
const DAYS: i64 = crate::releases::WINDOW_DAYS;
/// Rows read at most per query.
const MAX_ROWS: usize = 5_000;

/// The numbers of each release of `environment` over the last `days` days
/// (at most 90), by release name.
async fn sides(
    q: &QueryEngine,
    project: &str,
    environment: &str,
    map: Option<(&FeatureMap, i64)>,
    now: DateTime<Utc>,
    days: i64,
) -> Result<HashMap<String, Side>> {
    let days = days.clamp(1, DAYS);
    let f = Filters {
        environment: environment.to_owned(),
        ..Filters::default()
    };
    let q = &q.with_params(&f.params()?);
    let src = source(map.map(|(m, _)| m));
    let role = map.map_or_else(|| "role".to_owned(), |(m, _)| lookups(m).0);
    // Completed tasks as the board counts them: the map's success events,
    // or any feature use without them.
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
        let list = successes
            .iter()
            .map(|(_, e)| lit(e))
            .collect::<Result<Vec<_>>>()?
            .join(", ");
        format!("event IN ({list})")
    };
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
    // Users are people (#950, D-150): the identified ones, as on the
    // board, unless the project never identified anyone. The sessions are
    // grouped first, so the join is one lookup per session, not per event.
    let (users, people) = if crate::any_person(q, project).await? {
        (
            "count(DISTINCT p.person)",
            " LEFT JOIN persons p ON p.person = s.uid",
        )
    } else {
        (
            "count(DISTINCT CASE WHEN s.uid <> '$server' THEN s.uid END)",
            "",
        )
    };
    let kpis_sql = format!(
        "SELECT s.release AS release, {users} AS users, count(*) AS sessions, \
         sum(CASE WHEN n <= 1 THEN 1 ELSE 0 END) AS bounced, \
         sum(CASE WHEN errors > 0 THEN 1 ELSE 0 END) AS bad, \
         sum(CASE WHEN tasks > 0 THEN 1 ELSE 0 END) AS with_task, sum(tasks) AS tasks, \
         avg(CASE WHEN n > 1 THEN secs END) AS avg_secs \
         FROM (SELECT release, session_id, min(distinct_id) AS uid, sum(n) AS n, \
               date_part('epoch', max(last_ts)) - date_part('epoch', min(first_ts)) AS secs, \
               sum(errors) AS errors, sum(tasks) AS tasks \
               FROM {rows} WHERE release IS NOT NULL GROUP BY release, session_id) s{people} \
         GROUP BY s.release ORDER BY sessions DESC LIMIT {MAX_ROWS}",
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
         count(DISTINCT g.distinct_id) AS users, sum(g.occ) AS n, max(g.srv) AS server \
         FROM g JOIN fr ON g.fp = fr.fp AND g.release = fr.rel \
         GROUP BY g.release, g.fp ORDER BY users DESC, n DESC LIMIT {MAX_ROWS}"
    );
    let vitals_sql = format!(
        "SELECT release, vital_name AS name, approx_percentile_cont(vital_value, 0.75) AS p75, \
         count(*) AS samples FROM {src} WHERE {w} AND event = '$vital' AND release IS NOT NULL \
         AND vital_name IN ('LCP', 'INP', 'CLS') AND vital_value IS NOT NULL AND {waited} \
         GROUP BY release, vital_name LIMIT {MAX_ROWS}",
        waited = crate::vitals::waited()
    );
    // Features with a success event: sessions that used each, and those
    // that reached it, per release.
    let features_sql = if successes.is_empty() {
        None
    } else {
        let (skip, rolled) = board_people::split(&rolled_features, now, days, &f, &role);
        let mut rows = format!(
            "SELECT session_id, release, feature, sum(CASE WHEN {task} THEN 1 ELSE 0 END) AS ok \
             FROM {src} WHERE {w}{skip} AND session_id IS NOT NULL AND feature IS NOT NULL \
             GROUP BY session_id, release, feature, date"
        );
        if let Some(rw) = rolled {
            rows.push_str(&format!(
                " UNION ALL SELECT session_id, release, feature, successes AS ok \
                 FROM session_feature_day WHERE {rw}"
            ));
        }
        Some(format!(
            "SELECT release, feature, count(*) AS sessions, \
             sum(CASE WHEN ok > 0 THEN 1 ELSE 0 END) AS succeeded \
             FROM (SELECT release, session_id, feature, sum(ok) AS ok FROM ({rows}) r \
                   WHERE release IS NOT NULL GROUP BY release, session_id, feature) s \
             GROUP BY release, feature ORDER BY sessions DESC LIMIT {MAX_ROWS}"
        ))
    };
    let features_fut = async {
        match &features_sql {
            Some(s) => Some(q.sql(project, s).await),
            None => None,
        }
    };
    let since = (now - chrono::Duration::days(days + 1))
        .format("%Y-%m-%d")
        .to_string();
    let (kpis, errors, vitals, features, routes, runtime, dependencies) = futures::join!(
        q.sql(project, &kpis_sql),
        q.sql(project, &errors_sql),
        q.sql(project, &vitals_sql),
        features_fut,
        crate::routes::by_release(q, project, environment, &since, map.map(|(m, _)| m)),
        crate::runtime::by_release(q, project, environment, &since),
        crate::dependencies::by_release(q, project, environment, &since),
    );
    let mut out: HashMap<String, Side> = HashMap::new();
    for r in &kpis?.rows {
        let release = text(r, "release").unwrap_or_default();
        out.insert(
            release.clone(),
            Side {
                release,
                users: int(r, "users"),
                sessions: int(r, "sessions"),
                bounced: int(r, "bounced"),
                error_sessions: int(r, "bad"),
                task_sessions: int(r, "with_task"),
                tasks: int(r, "tasks"),
                completion: !successes.is_empty(),
                avg_secs: float(r, "avg_secs"),
                ..Side::default()
            },
        );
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
    if let Some(features) = features {
        for r in &features?.rows {
            let feature = text(r, "feature").unwrap_or_default();
            if !successes.iter().any(|(k, _)| *k == feature) {
                continue;
            }
            if let Some(s) = text(r, "release").and_then(|x| out.get_mut(&x)) {
                s.features.push(FeatureUse {
                    feature,
                    sessions: int(r, "sessions"),
                    succeeded: int(r, "succeeded"),
                });
            }
        }
    }
    // Server routes (#594): a release with no stats keeps the verdict the
    // rest gives it.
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
    // Outgoing dependencies (#608): shown only, a release without client
    // stats has none.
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

/// Which releases to judge and with what.
#[derive(Clone, Copy)]
pub struct Scope<'a> {
    /// The environment judged.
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

/// Judge every release of the scope's environment with traffic in
/// `releases` (as `releases.list` returns them) against the one before
/// it, at `now`.
///
/// # Errors
/// A failed query.
pub async fn judge(
    q: &QueryEngine,
    project: &str,
    scope: Scope<'_>,
    releases: &[Release],
    now: DateTime<Utc>,
) -> Result<Vec<Report>> {
    judge_from(q, project, scope, releases, now, false).await
}

/// The verdict of the newest release with traffic only, against the one
/// before it (#748): what the board shows. It reads the days since the
/// release before it started (at most 90), not the 90 days every release
/// needs: a new error group is then one not seen since the previous
/// release started.
///
/// The answer is kept for [`LATEST_FOR`] per data root, project,
/// environment, map version, last closed day, the newest release and the
/// one before it, the goals and the features the newest touched (#748):
/// seven grouped queries over the release's days were paid again on every
/// recompute of every board (after each flush), for a verdict that moves
/// over hours. A new release, a new day or a new map is another key.
///
/// # Errors
/// A failed query.
pub async fn judge_latest(
    q: &QueryEngine,
    project: &str,
    scope: Scope<'_>,
    releases: &[Release],
    now: DateTime<Utc>,
) -> Result<Option<Report>> {
    let key = latest_key(q, project, &scope, releases, now);
    if let Some(kept) = key.as_deref().and_then(kept_latest) {
        return Ok(kept);
    }
    let out = judge_latest_now(q, project, scope, releases, now).await?;
    if let Some(key) = key {
        keep_latest(key, &out);
    }
    Ok(out)
}

/// [`judge_latest`], computed: never the kept answer.
async fn judge_latest_now(
    q: &QueryEngine,
    project: &str,
    scope: Scope<'_>,
    releases: &[Release],
    now: DateTime<Utc>,
) -> Result<Option<Report>> {
    Ok(judge_from(q, project, scope, releases, now, true)
        .await?
        .pop())
}

/// How long the board's verdict is reused: a fraction of the hours a
/// verdict moves over, so a release going bad still shows within minutes
/// (the Releases page always judges now).
const LATEST_FOR: std::time::Duration = std::time::Duration::from_secs(600);
/// Verdicts kept at most (one per project and environment in practice;
/// the oldest goes first).
const LATEST_KEPT: usize = 256;

type LatestCache = std::sync::Mutex<HashMap<String, (std::time::Instant, Option<Report>)>>;

fn latest_cache() -> &'static LatestCache {
    static CACHE: std::sync::OnceLock<LatestCache> = std::sync::OnceLock::new();
    CACHE.get_or_init(LatestCache::default)
}

/// What [`judge_latest`]'s answer depends on besides the data of the day:
/// none when the environment has no release with traffic (nothing is read
/// then).
fn latest_key(
    q: &QueryEngine,
    project: &str,
    scope: &Scope<'_>,
    releases: &[Release],
    now: DateTime<Utc>,
) -> Option<String> {
    let ours = ordered(releases, scope.environment, scope.tz);
    let newest = ours.last()?.1;
    let previous = ours
        .len()
        .checked_sub(2)
        .and_then(|i| ours.get(i))
        .map(|(_, r)| (&r.release, &r.first_seen));
    Some(format!(
        "{}\u{0}{project}\u{0}{}\u{0}{:?}\u{0}{}\u{0}{:?}\u{0}{previous:?}\u{0}{:?}\u{0}{:?}",
        q.root().display(),
        scope.environment,
        scope.map.map(|(_, v)| v),
        openlens_query::last_closed(now),
        (&newest.release, &newest.first_seen),
        scope.goals,
        scope.touched.get(&newest.release),
    ))
}

/// The verdict kept for `key`, when recent enough. A poisoned lock reads
/// as nothing kept: the verdict is judged again.
fn kept_latest(key: &str) -> Option<Option<Report>> {
    let cache = latest_cache().lock().ok()?;
    let (at, r) = cache.get(key)?;
    (at.elapsed() < LATEST_FOR).then(|| r.clone())
}

fn keep_latest(key: String, r: &Option<Report>) {
    let Ok(mut cache) = latest_cache().lock() else {
        return;
    };
    cache.retain(|_, (at, _)| at.elapsed() < LATEST_FOR);
    if cache.len() >= LATEST_KEPT
        && let Some(oldest) = cache
            .iter()
            .min_by_key(|(_, (at, _))| *at)
            .map(|(k, _)| k.clone())
    {
        cache.remove(&oldest);
    }
    cache.insert(key, (std::time::Instant::now(), r.clone()));
}

/// The releases of `environment` with traffic in `releases`, oldest first
/// (by first seen, read in `tz`, then by name).
fn ordered<'a>(
    releases: &'a [Release],
    environment: &str,
    tz: &str,
) -> Vec<(DateTime<Utc>, &'a Release)> {
    let mut ours: Vec<(DateTime<Utc>, &Release)> = releases
        .iter()
        .filter(|r| r.environment == environment && r.users > 0)
        .filter_map(|r| Some((crate::board_window::parse_local(&r.first_seen, tz)?, r)))
        .collect();
    ours.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.release.cmp(&b.1.release)));
    ours
}

async fn judge_from(
    q: &QueryEngine,
    project: &str,
    scope: Scope<'_>,
    releases: &[Release],
    now: DateTime<Utc>,
    latest_only: bool,
) -> Result<Vec<Report>> {
    let Scope {
        environment,
        tz,
        map,
        goals,
        touched,
    } = scope;
    let ours = ordered(releases, environment, tz);
    if ours.is_empty() {
        return Ok(Vec::new());
    }
    // The newest and the one before it: the days since the older of the
    // two started, plus the day it started in.
    let (skip, days) = if latest_only {
        let skip = ours.len().saturating_sub(2);
        let since = ours.get(skip).map_or(now, |(t, _)| *t);
        (skip, (now - since).num_days() + 2)
    } else {
        (0, DAYS)
    };
    let (sides, audience) = futures::try_join!(
        sides(q, project, environment, map, now, days),
        crate::audience::read(q, project, now)
    )?;
    let goals = if environment == crate::releases::PRODUCTION {
        goals
    } else {
        &[]
    };
    let empty = |name: &str| Side {
        release: name.to_owned(),
        ..Side::default()
    };
    let mut out = Vec::with_capacity(ours.len());
    for (i, (first, r)) in ours.iter().enumerate() {
        if latest_only && i + 1 < ours.len() {
            continue;
        }
        let mut current = sides
            .get(&r.release)
            .cloned()
            .unwrap_or_else(|| empty(&r.release));
        current.touched = touched.get(&r.release).cloned().unwrap_or_default();
        let previous = i
            .checked_sub(1)
            .filter(|j| *j >= skip)
            .and_then(|j| ours.get(j))
            .map(|(_, p)| {
                sides
                    .get(&p.release)
                    .cloned()
                    .unwrap_or_else(|| empty(&p.release))
            });
        let age = (now - *first).num_hours().max(0);
        out.push(verdict::compare_for(
            audience,
            environment,
            &current,
            previous.as_ref(),
            age,
            goals,
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
