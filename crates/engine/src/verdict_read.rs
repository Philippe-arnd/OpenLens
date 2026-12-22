//! What the release verdict reads (#522, D-067): the numbers of every
//! release of one environment over the last 90 days, in four grouped
//! queries; the releases cut into batches (#1031, D-162: a release too
//! short to judge alone is joined with the next ones,
//! [`crate::verdict::cut`]), and each batch compared
//! ([`crate::verdict::compare`]) with the 7 days before its first event,
//! 28 when those are short (`verdict_read/grouped.rs`: two or three more grouped
//! queries for every batch at once).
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
//! - **How people feel** (#1119, D-179): the `$mood` answers of each
//!   release, counted per level.
//!
//! The team's own users are left out, as on the board, and a release's
//! users are the people identified in it (#950, D-150).

use std::collections::HashMap;
use std::ops::Range;

use chrono::{DateTime, Datelike, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;

use crate::board_people;
use crate::board_sessions::SessionRows;
use crate::errors::{FINGERPRINT, SERVER_ERROR};
use crate::goals::Goal;
use crate::releases::Release;
use crate::verdict::{self, FeatureUse, NewError, Report, Side, VitalP75};
use crate::{Filters, OCCURRENCES, Result, Span, float, int, lit, lookups, source, text};

mod grouped;
mod sample;

/// Days read (the releases' window).
const DAYS: i64 = crate::releases::WINDOW_DAYS;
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
        let list = successes
            .iter()
            .map(|(_, e)| lit(e))
            .collect::<Result<Vec<_>>>()?
            .join(", ");
        format!("event IN ({list})")
    };
    Ok((successes, task))
}

/// How users are counted over sessions `s` (with their first id `uid`):
/// people (#950, D-150), the identified ones as on the board, unless the
/// project never identified anyone; the join that needs; and a session's
/// person (null when it counts as nobody). The sessions are grouped
/// first, so the join is one lookup per session, not per event.
async fn users(
    q: &QueryEngine,
    project: &str,
) -> Result<(&'static str, &'static str, &'static str)> {
    Ok(if crate::any_person(q, project).await? {
        (
            "count(DISTINCT p.person)",
            " LEFT JOIN persons p ON p.person = s.uid",
            "p.person",
        )
    } else {
        (
            "count(DISTINCT CASE WHEN s.uid <> '$server' THEN s.uid END)",
            "",
            "CASE WHEN s.uid <> '$server' THEN s.uid END",
        )
    })
}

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
    let (users, people, _) = users(q, project).await?;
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
        crate::routes::by_release(q, project, environment, &since, map.map(|(m, _)| m)),
        crate::runtime::by_release(q, project, environment, &since),
        crate::dependencies::by_release(q, project, environment, &since),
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
                release: String::new(),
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

/// One release's sessions, users, bounces, errors and tasks from a row of
/// the sessions query.
fn kpis_side(r: &serde_json::Map<String, serde_json::Value>) -> Side {
    Side {
        release: text(r, "release").unwrap_or_default(),
        users: int(r, "users"),
        sessions: int(r, "sessions"),
        bounced: int(r, "bounced"),
        error_sessions: int(r, "bad"),
        task_sessions: int(r, "with_task"),
        tasks: int(r, "tasks"),
        avg_secs: float(r, "avg_secs"),
        ..Side::default()
    }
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
/// `releases` (as `releases.list` returns them), at `now`: each with the
/// verdict of its batch against the days before it (#1031, D-162), oldest
/// first.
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

/// The verdict of the newest release with traffic only, its batch's
/// (#748, #1031): what the board shows. The batches are cut on the
/// sessions of the 90 days, then it reads the days since the newest
/// batch's baseline starts, not the 90 days every release needs: a new
/// error group is then one not seen since then.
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
    use std::hash::{Hash, Hasher};
    let ours = ordered(releases, scope.environment, scope.tz);
    let newest = ours.last()?.1;
    // The newest batch depends on the releases before it (#1031): every
    // release, its first event and the features it touched.
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for (_, r) in &ours {
        (&r.release, &r.first_seen, scope.touched.get(&r.release)).hash(&mut h);
    }
    Some(format!(
        "{}\u{0}{project}\u{0}{}\u{0}{:?}\u{0}{}\u{0}{:?}\u{0}{:x}\u{0}{:?}",
        q.root().display(),
        scope.environment,
        scope.map.map(|(_, v)| v),
        openlens_query::last_closed(now),
        (&newest.release, &newest.first_seen),
        h.finish(),
        scope.goals,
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
    let audience = crate::audience::read(q, project, now).await?;
    let starts: Vec<DateTime<Utc>> = ours.iter().map(|(t, _)| *t).collect();
    let solo = audience.is_solo();
    let (days, per_release, cuts, befores) = if latest_only {
        // The board (#748): a batch never spans two weeks, so the newest
        // is cut from the newest release's week alone; then only it is
        // read, from the start of its baseline.
        let week = starts.last().map(Datelike::iso_week);
        let from = starts
            .iter()
            .position(|t| Some(t.iso_week()) == week)
            .unwrap_or_default();
        let tail = ours.get(from..).unwrap_or_default();
        let counted = sample::samples(q, project, environment, map, now, tail, solo).await?;
        let cuts: Vec<Range<usize>> =
            verdict::cut(starts.get(from..).unwrap_or_default(), &counted, solo, now)
                .pop()
                .map(|c| c.start + from..c.end + from)
                .into_iter()
                .collect();
        let befores = grouped::baselines(q, project, environment, map, now, &starts, &cuts).await?;
        let since = befores.iter().map(|b| b.from).min().unwrap_or(now);
        let days = ((now - since).num_days() + 2).clamp(1, DAYS);
        let per_release = sides(q, project, environment, map, now, days).await?;
        (days, per_release, cuts, befores)
    } else {
        let (per_release, counted) = futures::try_join!(
            sides(q, project, environment, map, now, DAYS),
            sample::samples(q, project, environment, map, now, &ours, solo),
        )?;
        let cuts = verdict::cut(&starts, &counted, solo, now);
        let befores = grouped::baselines(q, project, environment, map, now, &starts, &cuts).await?;
        (DAYS, per_release, cuts, befores)
    };
    // A batch of several releases: its users and Web Vitals read together.
    let mut members: Vec<(String, usize)> = Vec::new();
    for (i, c) in cuts.iter().enumerate().filter(|(_, c)| c.len() > 1) {
        for (_, r) in ours.get(c.clone()).unwrap_or_default() {
            members.push((r.release.clone(), i));
        }
    }
    let together = grouped::grouped(
        q,
        project,
        environment,
        map,
        now,
        days,
        grouped::Groups::Releases(&members),
    )
    .await?;
    let goals = if environment == crate::releases::PRODUCTION {
        goals
    } else {
        &[]
    };
    let side_of = |name: &str| {
        let mut s = per_release.get(name).cloned().unwrap_or_else(|| Side {
            release: name.to_owned(),
            ..Side::default()
        });
        s.touched = touched.get(name).cloned().unwrap_or_default();
        s
    };
    let mut out = Vec::with_capacity(ours.len());
    for (i, (c, before)) in cuts.iter().zip(&befores).enumerate() {
        let names: Vec<String> = ours
            .get(c.clone())
            .unwrap_or_default()
            .iter()
            .map(|(_, r)| r.release.clone())
            .collect();
        let (Some(first), Some(last)) = (names.first().cloned(), names.last().cloned()) else {
            continue;
        };
        let mut current = verdict::merge(names.iter().map(|n| side_of(n)).collect());
        // The map's stages now (#1080, D-172).
        if let Some((m, _)) = map {
            verdict::set_stages(&mut current, m);
        }
        if let Some(e) = together.get(&i) {
            grouped::exact(&mut current, e);
        }
        // The days before the batch; its server routes, runtime and
        // outgoing dependencies, measured per release, from the releases
        // that ran in those days.
        let mut previous = before.side.clone();
        previous.release = format!("the {} days before", before.days);
        let ran: Vec<Side> = ours
            .iter()
            .enumerate()
            .take(c.start)
            .filter(|(k, _)| starts.get(k + 1).copied().unwrap_or(now) > before.from)
            .map(|(_, (_, r))| side_of(&r.release))
            .collect();
        verdict::server_side(&mut previous, &ran);
        let compared =
            previous.sessions > 0 || !previous.routes.is_empty() || previous.runtime.is_some();
        let age = (now - before.to).num_hours().max(0);
        let mut report = verdict::compare_for(
            audience,
            environment,
            &current,
            compared.then_some(&previous),
            age,
            goals,
        );
        let baseline = verdict::Baseline {
            from: crate::releases::local(before.from.timestamp() as f64, tz),
            to: crate::releases::local(before.to.timestamp() as f64, tz),
            days: before.days,
            sessions: before.side.sessions,
        };
        verdict::short_baseline(&mut report, &baseline);
        report.batch = Some(verdict::Batch {
            candidates: verdict::candidates(&report, &names),
            first: first.clone(),
            last: last.clone(),
            releases: names.clone(),
        });
        report.baseline = Some(baseline);
        for name in &names {
            let mut r = report.clone();
            r.release.clone_from(name);
            if names.len() > 1 {
                r.reasons.push(format!(
                    "Judged with {} releases, {first} to {last}: too little traffic or time to \
                     judge each alone.",
                    names.len()
                ));
            }
            out.push(r);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
