//! The measures of a feature's health (#1062, D-169): its pages, who used
//! it, its tasks, the errors on its pages, its use per role and the speed
//! of its pages (main content shown with the cause of a slow one, and the
//! response to a click). Its people and its sessions come from the daily
//! tables for the closed days that have them ([`MapDays`]); everything
//! else runs over [`crate::source`], with the filters' parameters.

use std::collections::BTreeMap;

use chrono::Utc;
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde_json::{Map, Value};

use super::{
    Completion, DAYS, Errors, MAX_PAGES, MAX_ROLES, PageHealth, RoleUse, SlowCause, Use, rate,
    slow_cause,
};
use crate::mapdays::MapDays;
use crate::maphealth::ROUTE_SQL;
use crate::performance::{MEASURED, Visits, good_sql, visits_of};
use crate::population::user_days;
use crate::ttfb::{Sample, TtfbBreakdown};
use crate::vital_parts::PHASES;
use crate::{Filters, Result, Span, USER, float, int, text};

/// `pages` as a SQL list of literals; none when empty.
fn list(pages: &[String]) -> Result<Option<String>> {
    if pages.is_empty() {
        return Ok(None);
    }
    let v: Vec<String> = pages.iter().map(|p| crate::lit(p)).collect::<Result<_>>()?;
    Ok(Some(v.join(", ")))
}

/// The pages of feature `key`, most events first, at most [`MAX_PAGES`].
/// A page is a route, as the map writes them (`/orders/:id`): the addresses
/// that differ by an id are one page, or 8 orders would stand for them all.
/// With `every_env`, over every environment (`frictions.list` without
/// one counts them all), else over the filters' environment.
pub(crate) async fn pages(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    key: &str,
    every_env: bool,
) -> Result<Vec<(String, i64)>> {
    let (q, w) = if every_env {
        // The environment is the clause's only placeholder here.
        let base = Filters {
            role: None,
            release: None,
            ..f.clone()
        };
        let w = base.clause(DAYS)?.replace(" AND environment = $env", "");
        (q.with_params(&openlens_sqlgen::Params::new()), w)
    } else {
        (q.with_params(&f.params()?), f.clause(DAYS)?)
    };
    let k = crate::lit(key)?;
    let sql = format!(
        "SELECT page, sum(n) AS events FROM (SELECT {ROUTE_SQL} AS page, n FROM \
           (SELECT path, count(*) AS n FROM {src} WHERE {w} AND feature = {k} AND path IS NOT NULL \
            GROUP BY path) a) r GROUP BY page ORDER BY events DESC, page LIMIT {MAX_PAGES}"
    );
    Ok(q.sql(project, &sql)
        .await?
        .rows
        .iter()
        .filter_map(|r| Some((text(r, "page")?, int(r, "events"))))
        .collect())
}

/// The only row of `sql`; nothing in it when there is none.
async fn first(q: &QueryEngine, project: &str, sql: &str) -> Result<Map<String, Value>> {
    let rows = q.sql(project, sql).await?.rows;
    Ok(rows.into_iter().next().unwrap_or_default())
}

/// `n` out of `of`; none out of nobody.
fn part_of(n: i64, of: i64) -> Option<f64> {
    (of > 0).then_some(n as f64 / of as f64)
}

/// Its users and those of the app, and who reached `success`, now and
/// before ([`USER`], #1167); its uses, visitors' included. The people of a
/// closed day come from its daily table (`days`), like those of the map's
/// health.
pub(crate) async fn usage(
    q: &QueryEngine,
    project: &str,
    m: &FeatureMap,
    days: &MapDays,
    f: &Filters,
    key: &str,
    success: Option<&str>,
) -> Result<Use> {
    let q = q.with_params(&f.params()?);
    let k = crate::lit(key)?;
    // One group per person (or per person and day, D-322) and window, then
    // sums: the groups can go to disk, where the people of a count that is
    // distinct stay in memory.
    let used = format!(
        "SELECT sum(CASE WHEN cur THEN came ELSE 0 END) AS active, \
         sum(CASE WHEN cur THEN 0 ELSE came END) AS prev_active, \
         sum(CASE WHEN cur THEN used ELSE 0 END) AS users, \
         sum(CASE WHEN cur THEN 0 ELSE used END) AS prev_users, \
         sum(CASE WHEN cur THEN uses ELSE 0 END) AS uses FROM \
         (SELECT cur, max(CASE WHEN {USER} THEN 1 ELSE 0 END) AS came, \
          max(CASE WHEN {USER} AND feature = {k} THEN 1 ELSE 0 END) AS used, \
          sum(CASE WHEN feature = {k} THEN events ELSE 0 END) AS uses \
          FROM {people} GROUP BY who, cur) p",
        people = days.people(m, f)?,
    );
    // The files are sorted by event: the few of one name are quick to find.
    let reached = match success {
        Some(s) => {
            let cut = days.cut();
            Some(format!(
                "SELECT {now} AS success, {prev} AS prev_success FROM {src} \
                 WHERE {w} AND event = {ok}",
                now = user_days("timestamp", &format!("timestamp >= {cut}")),
                prev = user_days("timestamp", &format!("timestamp < {cut}")),
                src = crate::source(Some(m)),
                w = days.clause(f)?,
                ok = crate::lit(s)?,
            ))
        }
        None => None,
    };
    let reached = async {
        match &reached {
            Some(sql) => first(&q, project, sql).await,
            None => Ok(Map::new()),
        }
    };
    let (row, reached) = futures::try_join!(first(&q, project, &used), reached)?;
    // With anonymous users, the numbers shown are the average of the days,
    // and a share is made from the days themselves (D-322).
    let daily = q.daily(project).await?;
    let before = Span {
        start: 2 * DAYS * 86_400,
        end: DAYS * 86_400,
    };
    let now = |n: i64| Span::days(DAYS).mean(daily, n);
    let prev = |n: i64| before.mean(daily, n);
    let (users, active) = (int(&row, "users"), int(&row, "active"));
    let (prev_users, prev_active) = (int(&row, "prev_users"), int(&row, "prev_active"));
    Ok(Use {
        users: now(users),
        prev_users: prev(prev_users),
        active: now(active),
        prev_active: prev(prev_active),
        share: part_of(users, active),
        prev_share: part_of(prev_users, prev_active),
        uses: int(&row, "uses"),
        success: success.map(|_| {
            let (n, before) = (int(&reached, "success"), int(&reached, "prev_success"));
            (now(n), prev(before))
        }),
    })
}

/// Its tasks (#1078, D-165): the sessions that used it and those that
/// reached its success event `success` (a success event counts for the
/// feature it resolves to), now and before. A session crossing the cut
/// counts in both windows, as with the errors. One still open counts in
/// none: its task may be completed yet (D-252). The sessions of a closed
/// day come from its daily table (`days`). Its `successes` count the
/// success event of any feature, so this one is read from the events.
pub(crate) async fn completion(
    q: &QueryEngine,
    project: &str,
    m: &FeatureMap,
    days: &MapDays,
    f: &Filters,
    key: &str,
    success: &str,
) -> Result<Completion> {
    let q = q.with_params(&f.params()?);
    let sql = format!(
        "SELECT sum(cur) AS sessions, sum(cur_ok) AS completed, \
         sum(prev) AS prev_sessions, sum(prev_ok) AS prev_completed FROM \
         (SELECT max(cur) AS cur, max(prev) AS prev, max(cur_ok) AS cur_ok, max(prev_ok) AS prev_ok \
          FROM (SELECT session_id, last_ts, CASE WHEN cur THEN 1 ELSE 0 END AS cur, \
                 CASE WHEN cur THEN 0 ELSE 1 END AS prev, 0 AS cur_ok, 0 AS prev_ok FROM {sessions} \
                UNION ALL SELECT session_id, timestamp AS last_ts, 0 AS cur, 0 AS prev, \
                 CASE WHEN timestamp >= {cut} THEN 1 ELSE 0 END AS cur_ok, \
                 CASE WHEN timestamp < {cut} THEN 1 ELSE 0 END AS prev_ok \
                 FROM {src} WHERE {w} AND event = {ok} AND feature = {k} AND session_id IS NOT NULL) r \
          GROUP BY session_id HAVING {still} = 0) s",
        sessions = days.sessions_of(m, f, key)?,
        cut = days.cut(),
        src = crate::source(Some(m)),
        w = days.clause(f)?,
        ok = crate::lit(success)?,
        k = crate::lit(key)?,
        still = crate::session_over::still("last_ts", Utc::now())
    );
    let row = first(&q, project, &sql).await?;
    Ok(Completion {
        sessions: int(&row, "sessions"),
        completed: int(&row, "completed"),
        prev_sessions: int(&row, "prev_sessions"),
        prev_completed: int(&row, "prev_completed"),
    })
}

/// The sessions that used it, and those with an error on `pages`, its
/// routes (or an error naming it), now and before. An error elsewhere in
/// the session does not count: it is not the feature's. The sessions of a
/// closed day come from its daily table (`days`), the errors from the
/// events, which are sorted by name.
pub(crate) async fn errors(
    q: &QueryEngine,
    project: &str,
    m: &FeatureMap,
    days: &MapDays,
    f: &Filters,
    key: &str,
    pages: &[String],
) -> Result<Errors> {
    let q = q.with_params(&f.params()?);
    let (w, k, cut) = (days.clause(f)?, crate::lit(key)?, days.cut());
    let on = match list(pages)? {
        Some(l) => format!("(feature = {k} OR {ROUTE_SQL} IN ({l}))"),
        None => format!("feature = {k}"),
    };
    let sql = format!(
        "WITH used AS (SELECT session_id, max(CASE WHEN cur THEN 1 ELSE 0 END) AS cur, \
           max(CASE WHEN cur THEN 0 ELSE 1 END) AS prev FROM {sessions} GROUP BY session_id), \
         bad AS (SELECT session_id, max(CASE WHEN timestamp >= {cut} THEN 1 ELSE 0 END) AS cur, \
           max(CASE WHEN timestamp < {cut} THEN 1 ELSE 0 END) AS prev \
           FROM {src} WHERE {w} AND event = '$error' AND {on} \
           AND session_id IN (SELECT session_id FROM used) GROUP BY session_id) \
         SELECT u.s AS sessions, u.p AS prev_sessions, b.s AS errors, b.p AS prev_errors \
         FROM (SELECT sum(cur) AS s, sum(prev) AS p FROM used) u \
         CROSS JOIN (SELECT sum(cur) AS s, sum(prev) AS p FROM bad) b",
        sessions = days.sessions_of(m, f, key)?,
        src = crate::source(Some(m)),
    );
    let r = q.sql(project, &sql).await?;
    let row = r.rows.first().cloned().unwrap_or_default();
    Ok(Errors {
        sessions: int(&row, "sessions"),
        with_errors: int(&row, "errors"),
        prev_sessions: int(&row, "prev_sessions"),
        prev_with_errors: int(&row, "prev_errors"),
    })
}

/// Per role: its users and those of the app, most users first, from the
/// rows of [`usage`].
pub(crate) async fn roles(
    q: &QueryEngine,
    project: &str,
    m: &FeatureMap,
    days: &MapDays,
    f: &Filters,
    key: &str,
) -> Result<Vec<RoleUse>> {
    let q = q.with_params(&f.params()?);
    let sql = format!(
        "SELECT role, count(DISTINCT who) AS active, \
         count(DISTINCT CASE WHEN feature = {k} THEN who END) AS users \
         FROM {people} WHERE cur AND {USER} AND role IS NOT NULL GROUP BY role \
         ORDER BY users DESC, active DESC, role LIMIT {MAX_ROLES}",
        k = crate::lit(key)?,
        people = days.people(m, f)?,
    );
    let rows = q.sql(project, &sql).await?.rows;
    let daily = q.daily(project).await?;
    let shown = |n: i64| Span::days(DAYS).mean(daily, n);
    Ok(rows
        .iter()
        .filter_map(|r| {
            let (users, active) = (int(r, "users"), int(r, "active"));
            Some(RoleUse {
                role: text(r, "role")?,
                users: shown(users),
                active: shown(active),
                share: part_of(users, active),
            })
        })
        .filter(|r| r.users > 0)
        .collect())
}

/// One page's LCP: p75, measurements, the part that weighs most in its
/// slow measurements and their mean first byte.
struct Lcp {
    p75: f64,
    n: i64,
    /// The heaviest part and its share.
    phase: Option<(&'static str, f64)>,
    /// Slow measurements that carried the parts.
    timed: i64,
    first_byte: Option<f64>,
    /// Their mean load time.
    load: Option<f64>,
}

/// A finite, non-negative number of `r`.
fn part(r: &Map<String, Value>, k: &str) -> Option<f64> {
    r.get(k)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite() && *v >= 0.0)
}

/// The speed of each of `pages`, its routes (LCP p75, last [`DAYS`] days),
/// with the cause of a slow one and its INP p75 (#1078), and the LCP p75
/// over all of them with its measurements. Every address of a route counts.
pub(crate) async fn speed(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    pages: &[(String, i64)],
) -> Result<(Vec<PageHealth>, Option<(f64, i64)>)> {
    let paths: Vec<String> = pages.iter().map(|(p, _)| p.clone()).collect();
    let Some(l) = list(&paths)? else {
        return Ok((Vec::new(), None));
    };
    let q = q.with_params(&f.params()?);
    let w = f.clause(DAYS)?;
    let good = crate::vitals_guide("LCP").map_or(2500.0, |g| g.good);
    let parts: String = PHASES
        .iter()
        .filter(|p| p.vital == "LCP")
        .map(|p| format!(", vital_{k} AS {k}", k = p.key))
        .collect();
    let sums: String = PHASES
        .iter()
        .filter(|p| p.vital == "LCP")
        .map(|p| format!(", sum(CASE WHEN v > {good} THEN {k} END) AS {k}", k = p.key))
        .collect();
    let base = format!(
        "SELECT {ROUTE_SQL} AS page, vital_value AS v{parts} FROM {src} WHERE {w} AND event = '$vital' \
         AND vital_name = 'LCP' AND vital_value IS NOT NULL AND {} AND {ROUTE_SQL} IN ({l})",
        crate::vitals::waited()
    );
    let per_page = format!(
        "SELECT page, approx_percentile_cont(v, 0.75) AS p75, count(*) AS n, \
         count(CASE WHEN v > {good} AND ttfb IS NOT NULL THEN 1 END) AS timed{sums} \
         FROM ({base}) x GROUP BY page"
    );
    let all =
        format!("SELECT approx_percentile_cont(v, 0.75) AS p75, count(*) AS n FROM ({base}) x");
    let inp = format!(
        "SELECT page, approx_percentile_cont(v, 0.75) AS p75, count(*) AS n FROM \
         (SELECT {ROUTE_SQL} AS page, vital_value AS v FROM {src} WHERE {w} AND event = '$vital' \
         AND vital_name = 'INP' AND vital_value IS NOT NULL AND {ROUTE_SQL} IN ({l})) x GROUP BY page"
    );
    let (rows, total, inp) = futures::join!(
        q.sql(project, &per_page),
        q.sql(project, &all),
        q.sql(project, &inp)
    );
    let rows = rows?.rows;
    // The response to a click per page, for its targets and their drafts.
    let inp: BTreeMap<String, (f64, i64)> = inp?
        .rows
        .iter()
        .filter_map(|r| Some((text(r, "page")?, (part(r, "p75")?, int(r, "n")))))
        .collect();
    let total = total?
        .rows
        .first()
        .and_then(|r| Some((part(r, "p75")?, int(r, "n"))))
        .filter(|(_, n)| *n > 0);

    // The part of LCP that weighs most in each page's slow measurements.
    let mut measured: BTreeMap<String, Lcp> = BTreeMap::new();
    for r in &rows {
        let (Some(path), Some(p75)) = (text(r, "page"), part(r, "p75")) else {
            continue;
        };
        let timed = int(r, "timed");
        let sums: Vec<(&'static str, f64)> = PHASES
            .iter()
            .filter(|p| p.vital == "LCP")
            .map(|p| (p.key, float(r, p.key).max(0.0)))
            .collect();
        let all: f64 = sums.iter().map(|(_, v)| v).sum();
        let phase = sums
            .into_iter()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .filter(|(_, v)| timed > 0 && *v > 0.0)
            .map(|(k, v)| (k, v / all));
        measured.insert(
            path,
            Lcp {
                p75,
                n: int(r, "n"),
                phase,
                timed,
                first_byte: (timed > 0).then(|| float(r, "ttfb") / timed as f64),
                load: (timed > 0 && all > 0.0).then_some(all / timed as f64),
            },
        );
    }

    // Where the slow first bytes of the pages slowed by them went.
    let by_ttfb: Vec<String> = measured
        .iter()
        .filter(|(_, m)| {
            matches!(rate(Some(m.p75)), "poor" | "needs-improvement")
                && m.phase.is_some_and(|(k, _)| k == "ttfb")
        })
        .map(|(p, _)| p.clone())
        .collect();
    let ttfb = first_bytes(&q, project, src, &w, &by_ttfb).await?;

    let out = pages
        .iter()
        .map(|(path, events)| {
            let m = measured.get(path);
            let (p75, samples) = m.map_or((None, 0), |m| (Some(m.p75), m.n));
            let rating = rate(p75);
            let cause = m
                .filter(|_| matches!(rating, "poor" | "needs-improvement"))
                .map(|m| {
                    let t = ttfb
                        .get(path)
                        .and_then(|b| Some((b.leading()?, b.median_ms.as_ref().map(|x| x.server))));
                    let share = m.phase.map(|(_, share)| share);
                    SlowCause {
                        share,
                        part_ms: share.zip(m.load).map(|(share, load)| share * load),
                        load_ms: m.load,
                        samples: m.timed,
                        ..slow_cause(m.phase.map(|(k, _)| k), t, m.first_byte)
                    }
                });
            let (inp_p75, inp_samples) = inp.get(path).map_or((None, 0), |(v, n)| (Some(*v), *n));
            PageHealth {
                path: path.clone(),
                events: *events,
                p75,
                samples,
                rating,
                cause,
                inp_p75,
                inp_samples,
                ..PageHealth::default()
            }
        })
        .collect();
    Ok((out, total))
}

/// Performance on each of `pages`, its routes, last [`DAYS`] days, and over
/// all of them together: the visits that sent a measure there, and those that
/// did well, by the rule of Home ([`crate::performance`]). A page that nobody
/// measured is not in the first.
pub(crate) async fn performance(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    pages: &[(String, i64)],
) -> Result<(BTreeMap<String, Visits>, Visits)> {
    let paths: Vec<String> = pages.iter().map(|(p, _)| p.clone()).collect();
    let Some(l) = list(&paths)? else {
        return Ok((BTreeMap::new(), Visits::default()));
    };
    // A visit is grouped per page, then over them all: that row has no page.
    let sql = format!(
        "SELECT page, count(*) AS visits, sum(CASE WHEN {good} THEN 1 ELSE 0 END) AS good FROM \
         (SELECT session_id, page, {worst} FROM \
          (SELECT session_id, {ROUTE_SQL} AS page, event, vital_name, vital_value, \
                  vital_render_delay FROM {src} \
           WHERE {w} AND event = '$vital' AND session_id IS NOT NULL AND {ROUTE_SQL} IN ({l})) e \
          GROUP BY GROUPING SETS ((session_id, page), (session_id))) v \
         WHERE {MEASURED} GROUP BY page",
        good = good_sql(),
        worst = openlens_query::visit_vitals_sql(),
        w = f.clause(DAYS)?,
    );
    let q = q.with_params(&f.params()?);
    let (mut by, mut all) = (BTreeMap::new(), Visits::default());
    for r in &q.sql(project, &sql).await?.rows {
        match text(r, "page") {
            Some(page) => {
                by.insert(page, visits_of(r));
            }
            None => all = visits_of(r),
        }
    }
    Ok((by, all))
}

/// The slow first bytes of `pages` (routes), last [`DAYS`] days, as TTFB's
/// breakdown per page (#958); the latest when there are too many.
pub(super) async fn first_bytes(
    q: &QueryEngine,
    project: &str,
    src: &str,
    w: &str,
    pages: &[String],
) -> Result<BTreeMap<String, TtfbBreakdown>> {
    let Some(l) = list(pages)? else {
        return Ok(BTreeMap::new());
    };
    let good = crate::vitals_guide("TTFB").map_or(800.0, |g| g.good);
    let sql = format!(
        "SELECT {ROUTE_SQL} AS page, vital_value AS v, ttfb_wait AS wait, ttfb_dns AS dns, ttfb_connect AS connect, \
         ttfb_server AS server, net_rtt AS rtt, net_type AS network \
         FROM {src} WHERE {w} AND event = '$vital' AND vital_name = 'TTFB' AND vital_value > {good} \
         AND {ROUTE_SQL} IN ({l}) ORDER BY timestamp DESC, uuid LIMIT {}",
        crate::ttfb::MAX_SAMPLES
    );
    let mut by: BTreeMap<String, Vec<Sample>> = BTreeMap::new();
    for r in &q.sql(project, &sql).await?.rows {
        let (Some(path), Some(ttfb)) = (text(r, "page"), part(r, "v")) else {
            continue;
        };
        by.entry(path.clone()).or_default().push(Sample {
            ttfb,
            wait: part(r, "wait"),
            dns: part(r, "dns"),
            connect: part(r, "connect"),
            server: part(r, "server"),
            rtt: part(r, "rtt"),
            network: text(r, "network"),
            path: Some(path),
        });
    }
    Ok(by
        .into_iter()
        .filter_map(|(p, s)| Some((p, TtfbBreakdown::of(&s)?)))
        .collect())
}
