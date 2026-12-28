//! Routes slowing down over weeks (#771, D-121): a production-only
//! signal. The verdict (D-083) compares a release with the one before, so
//! it misses a route that gets slower with no code change (a table that
//! grows, a missing index, a database under pressure) or a little more on
//! each of many releases, none of them over its threshold. Here the
//! periods are weeks, whatever releases happened in between:
//!
//! - **the last [`RECENT_DAYS`] days** against **days
//!   [`BEFORE_TO_DAYS`] + 1 to [`BEFORE_FROM_DAYS`] ago**;
//! - a route with at least [`MIN_REQUESTS`] requests in each is slowing
//!   down when its p95 is at least [`P95_RATIO`] times and [`P95_MIN_MS`]
//!   above (the verdict's rule) **and** its mean at least [`MEAN_RATIO`]
//!   times above: the p95 is a bucket's upper bound (250, 500, 750 ms…),
//!   the mean is exact, so it confirms the move is real and not a bucket
//!   edge;
//! - a route the verdict judged slower between two releases of the span
//!   is left out ([`regressed`]): that release explains it, and the
//!   release finding already says so;
//! - health checks (D-110) and the SDKs' `(unmatched)`, `(static)` and
//!   `(regex)` names
//!   are never judged.
//!
//! What was ruled out comes with it, from data already stored: the
//! outgoing calls of both periods ([`crate::dependencies`], D-090) and the
//! runtime (event-loop delay and memory, D-087), plus the releases in
//! between that touched the route's feature code (D-095).

use std::collections::{HashMap, HashSet};

use openlens_featuremap::FeatureMap;
use openlens_meta::Meta;
use openlens_query::QueryEngine;
use serde::Serialize;

use super::{
    MAX_ROUTES, MIN_REQUESTS, P95_MIN_MS, P95_RATIO, RouteStat, attach, checks, exemplars_sql,
    picked, ranked_key_actions, row_stat, stats_sql_stores,
};
use crate::candidates::{Candidate, Group};
use crate::dependencies::{self, DependencyChange};
use crate::verdict::Outcome;
use crate::{EngineError, Result, text};

/// Days of the recent period, up to now.
pub const RECENT_DAYS: i64 = 7;
/// The earlier period starts this many days ago…
pub const BEFORE_FROM_DAYS: i64 = 28;
/// …and ends this many days ago (days 22 to 28 ago).
pub const BEFORE_TO_DAYS: i64 = 21;
/// Ratio of the mean from which a slower p95 is confirmed.
pub const MEAN_RATIO: f64 = 1.3;
/// Releases of the span read at most, for the verdict's exclusion.
pub const MAX_RELEASES: usize = 100;
/// A runtime number moved when it is this many times the earlier one…
pub const RUNTIME_RATIO: f64 = 1.5;
/// …and the event-loop delay p99 is also this many ms above.
pub const LOOP_DELAY_MIN_MS: f64 = 10.0;

/// The runtime of the two periods: what is shown next to a slower route.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct RuntimeMove {
    /// Typical event-loop delay p99 (median of the windows), ms, earlier.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before_loop_p99_ms: Option<f64>,
    /// The same, recent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recent_loop_p99_ms: Option<f64>,
    /// Largest RSS, bytes, earlier.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before_rss_bytes: Option<i64>,
    /// The same, recent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recent_rss_bytes: Option<i64>,
}

impl RuntimeMove {
    /// The event-loop delay moved: [`RUNTIME_RATIO`] times and
    /// [`LOOP_DELAY_MIN_MS`] above.
    #[must_use]
    pub fn loop_moved(&self) -> bool {
        matches!((self.before_loop_p99_ms, self.recent_loop_p99_ms),
            (Some(b), Some(r)) if r >= b * RUNTIME_RATIO && r - b >= LOOP_DELAY_MIN_MS)
    }
    /// The largest RSS moved: [`RUNTIME_RATIO`] times the earlier one.
    #[must_use]
    pub fn memory_moved(&self) -> bool {
        matches!((self.before_rss_bytes, self.recent_rss_bytes),
            (Some(b), Some(r)) if b > 0 && r as f64 >= b as f64 * RUNTIME_RATIO)
    }
    /// Neither number was measured in both periods.
    #[must_use]
    pub fn unknown(&self) -> bool {
        (self.before_loop_p99_ms.is_none() || self.recent_loop_p99_ms.is_none())
            && (self.before_rss_bytes.is_none() || self.recent_rss_bytes.is_none())
    }
    /// One line for a person: `normal`, the numbers that moved, or that
    /// it was not measured.
    #[must_use]
    pub fn line(&self) -> String {
        if self.unknown() {
            return "Runtime: not measured in both periods (the Node SDK's express() sends it)."
                .into();
        }
        let mut moved = Vec::new();
        if self.loop_moved() {
            moved.push(format!(
                "event-loop delay p99 {:.0} → {:.0} ms",
                self.before_loop_p99_ms.unwrap_or(0.0),
                self.recent_loop_p99_ms.unwrap_or(0.0)
            ));
        }
        if self.memory_moved() {
            moved.push(format!(
                "largest memory {} → {} MB",
                self.before_rss_bytes.unwrap_or(0) >> 20,
                self.recent_rss_bytes.unwrap_or(0) >> 20
            ));
        }
        if moved.is_empty() {
            "Runtime: normal (event-loop delay and memory did not move).".into()
        } else {
            format!("Runtime moved: {}.", moved.join(", "))
        }
    }
}

/// One route slowing down over weeks, with what was ruled out.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Drift {
    /// The recent period's numbers, with its slowest request.
    pub recent: RouteStat,
    /// The earlier period's numbers.
    pub before: RouteStat,
    /// Releases that came out in the span (the first one read, already
    /// live when it starts, is not counted).
    pub releases_between: usize,
    /// Of those, the ones that touched the route's feature code (D-095);
    /// empty when the route is no feature's key action.
    pub touched_by: Vec<String>,
    /// Outgoing hosts slower or failing more in the recent period.
    pub dependencies: Vec<DependencyChange>,
    /// The runtime of the two periods.
    pub runtime: RuntimeMove,
}

/// The routes of `recent` slowing down against `before`, by this module's
/// rule, most requests first (pure).
#[must_use]
pub fn slowing(recent: &[RouteStat], before: &[RouteStat]) -> Vec<(RouteStat, RouteStat)> {
    let mut out: Vec<(RouteStat, RouteStat)> = recent
        .iter()
        .filter(|r| !super::unnamed(&r.route) && !super::health::is_health_check(&r.route, None))
        .filter_map(|r| {
            let b = before
                .iter()
                .find(|b| b.method == r.method && b.route == r.route)?;
            if r.requests < MIN_REQUESTS || b.requests < MIN_REQUESTS {
                return None;
            }
            let (pr, pb) = (r.p95(), b.p95());
            let p95 = pr >= pb * P95_RATIO && pr - pb >= P95_MIN_MS;
            let mean = r.mean_ms() >= b.mean_ms() * MEAN_RATIO;
            (p95 && mean).then(|| (r.clone(), b.clone()))
        })
        .collect();
    out.sort_by_key(|(r, _)| std::cmp::Reverse(r.requests));
    out
}

/// The route names the verdict judged slower between two consecutive
/// releases of `releases` (oldest first, each with its routes) (pure).
#[must_use]
pub fn regressed(releases: &[(String, Vec<RouteStat>)]) -> HashSet<String> {
    releases
        .windows(2)
        .flat_map(|w| match w {
            [(_, prev), (_, cur)] => checks(cur, prev),
            _ => Vec::new(),
        })
        .filter(|c| c.outcome == Outcome::Worse)
        .filter_map(|c| c.key.strip_prefix("p95:").map(str::to_owned))
        .collect()
}

/// The period of a row: `recent` or `before`.
const PART: &str =
    "CASE WHEN timestamp >= now() - INTERVAL '7 days' THEN 'recent' ELSE 'before' END";

/// The `WHERE` of both periods in `environment` (`env` is its parameter).
fn periods(env: &str) -> String {
    let first = (chrono::Utc::now() - chrono::Duration::days(BEFORE_FROM_DAYS)).format("%Y-%m-%d");
    format!(
        "date >= '{first}' AND environment = {env} \
         AND timestamp >= now() - INTERVAL '{BEFORE_FROM_DAYS} days' \
         AND (timestamp >= now() - INTERVAL '{RECENT_DAYS} days' \
              OR timestamp < now() - INTERVAL '{BEFORE_TO_DAYS} days')"
    )
}

/// Per kind and name: the numbers of the recent and the earlier period.
type Sides = HashMap<(&'static str, String), [Option<RouteStat>; 2]>;

/// Every route and every outgoing host measured in both periods, compared
/// (#1149): the share of failed answers, with its test, and the mean and
/// the p95 of the durations. The mean is exact; the p95 is the upper bound
/// of its bucket. The durations keep no spread per request, so they have
/// no p-value. Health checks and the SDKs' `(unmatched)` names are left
/// out, as everywhere.
///
/// # Errors
/// A bad environment or a failed query.
pub async fn candidates(
    q: &QueryEngine,
    project: &str,
    environment: &str,
) -> Result<Vec<Candidate>> {
    let mut params = openlens_sqlgen::Params::new();
    let env = params
        .set("env", environment)
        .map_err(|_| EngineError::InvalidFilter("environment"))?;
    let w = periods(&env);
    let q = q.with_params(&params);
    let routes = stats_sql_stores(&w, Some(PART), MAX_ROUTES * 2);
    let hosts = dependencies::stats_sql(&w, Some(PART), dependencies::MAX_HOSTS * 2);
    let (r, d) = futures::join!(q.sql(project, &routes), q.sql(project, &hosts));
    let keys = HashMap::new();
    let mut sides: Sides = HashMap::new();
    let mut add = |kind: &'static str, name: String, part: Option<String>, s: RouteStat| {
        let i = match part.as_deref() {
            Some("recent") => 0,
            Some("before") => 1,
            _ => return,
        };
        if let Some(side) = sides.entry((kind, name)).or_default().get_mut(i) {
            *side = Some(s);
        }
    };
    for x in &r?.rows {
        if let Some(s) = row_stat(x, &keys)
            && !super::unnamed(&s.route)
            && !super::health::is_health_check(&s.route, None)
        {
            add("route", s.name(), text(x, "part"), s);
        }
    }
    for x in &d?.rows {
        if let Some(s) = dependencies::row_stat(x) {
            add("dependency", s.host.clone(), text(x, "part"), s.histogram());
        }
    }
    let mut out: Vec<Candidate> = sides
        .into_iter()
        .filter_map(|((kind, name), side)| match side {
            [Some(recent), Some(before)] => Some(compared(kind, &name, &recent, &before)),
            _ => None,
        })
        .flatten()
        .collect();
    out.sort_by(|a, b| (a.kind, &a.subject, &a.measure).cmp(&(b.kind, &b.subject, &b.measure)));
    Ok(out)
}

/// One route or host in both periods (pure).
fn compared(
    kind: &'static str,
    name: &str,
    recent: &RouteStat,
    before: &RouteStat,
) -> Vec<Candidate> {
    let now = format!("the last {RECENT_DAYS} days");
    let then = format!("days {} to {BEFORE_FROM_DAYS} ago", BEFORE_TO_DAYS + 1);
    let time = |measure: &str, value: fn(&RouteStat) -> f64| {
        let side = |who: &str, s: &RouteStat| Group {
            who: who.to_owned(),
            value: value(s),
            n: s.requests,
        };
        Candidate::values(
            kind,
            name,
            measure,
            "ms",
            side(&now, recent),
            side(&then, before),
        )
    };
    let mut out = vec![
        time("mean duration", RouteStat::mean_ms),
        time("p95, the upper bound of its bucket", RouteStat::p95),
    ];
    out.extend(Candidate::shares(
        kind,
        name,
        "answers that failed (5xx or no answer)",
        (now.as_str(), recent.errors, recent.requests),
        (then.as_str(), before.errors, before.requests),
    ));
    out
}

/// The runtime of both periods where `w` holds.
fn runtime_sql(w: &str) -> String {
    let attr = |k: &str, pat: &str| format!("regexp_match(properties, '\"{k}\":{pat}')[1]");
    let bytes = |k: &str| format!("CAST({} AS BIGINT)", attr(k, "([0-9]{1,18})"));
    let secs = |k: &str| {
        format!(
            "CAST({} AS DOUBLE)",
            attr(k, "([0-9]{1,12}(?:\\.[0-9]{1,9})?(?:[eE][-+]?[0-9]{1,3})?)")
        )
    };
    format!(
        "SELECT {PART} AS part, max({rss}) AS rss, median({p99}) AS p99_s \
         FROM raw_events WHERE event = '{event}' AND {w} GROUP BY {PART}",
        rss = bytes("process\\.memory\\.usage"),
        p99 = secs("nodejs\\.eventloop\\.delay\\.p99"),
        event = openlens_event::names::RUNTIME_STATS,
    )
}

/// The releases first seen in the span, oldest first, with their routes.
async fn releases(
    q: &QueryEngine,
    project: &str,
    environment: &str,
    map: Option<&FeatureMap>,
) -> Result<Vec<(String, Vec<RouteStat>)>> {
    let since = (chrono::Utc::now() - chrono::Duration::days(BEFORE_FROM_DAYS))
        .format("%Y-%m-%d")
        .to_string();
    let mut params = openlens_sqlgen::Params::new();
    let env = params
        .set("env", environment)
        .map_err(|_| EngineError::InvalidFilter("environment"))?;
    let r = q
        .with_params(&params)
        .sql(
            project,
            &format!(
                "SELECT release AS part, min(timestamp) AS first_ts FROM raw_events \
                 WHERE event = '{event}' AND date >= '{since}' AND environment = {env} \
                 AND release IS NOT NULL AND release <> '' \
                 GROUP BY release ORDER BY first_ts LIMIT {MAX_RELEASES}",
                event = openlens_event::names::REQUEST_STATS,
            ),
        )
        .await?;
    let names: Vec<String> = r.rows.iter().filter_map(|x| text(x, "part")).collect();
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let mut by = super::by_release(q, project, environment, &since, map).await?;
    Ok(names
        .into_iter()
        .map(|n| {
            let routes = by.remove(&n).unwrap_or_default();
            (n, routes)
        })
        .collect())
}

/// The routes of `environment` slowing down over weeks, with what was
/// ruled out. `meta` gives the features each release touched.
///
/// # Errors
/// A bad environment or a failed query.
pub async fn find(
    q: &QueryEngine,
    meta: &Meta,
    project: &str,
    environment: &str,
    map: Option<&FeatureMap>,
) -> Result<Vec<Drift>> {
    let mut params = openlens_sqlgen::Params::new();
    let env = params
        .set("env", environment)
        .map_err(|_| EngineError::InvalidFilter("environment"))?;
    let w = periods(&env);
    let qp = q.with_params(&params);
    let sums = stats_sql_stores(&w, Some(PART), MAX_ROUTES * 2);
    let picks = exemplars_sql(&w, Some(PART), MAX_ROUTES * 4);
    let (keys, r, ex) = futures::join!(
        ranked_key_actions(q, project, map),
        qp.sql(project, &sums),
        qp.sql(project, &picks)
    );
    let (mut recent, mut before) = (Vec::new(), Vec::new());
    for x in &r?.rows {
        let Some(s) = row_stat(x, &keys) else {
            continue;
        };
        match text(x, "part").as_deref() {
            Some("recent") => recent.push(s),
            Some("before") => before.push(s),
            _ => {}
        }
    }
    attach(&mut recent, &picked(&ex?.rows), Some("recent"));
    let found = slowing(&recent, &before);
    if found.is_empty() {
        return Ok(Vec::new());
    }
    let rel = releases(q, project, environment, map).await?;
    let excluded = regressed(&rel);
    let found: Vec<(RouteStat, RouteStat)> = found
        .into_iter()
        .filter(|(r, _)| !excluded.contains(&r.name()))
        .collect();
    if found.is_empty() {
        return Ok(Vec::new());
    }
    // What was ruled out: the outgoing calls and the runtime of both periods.
    let deps_sql = dependencies::stats_sql(&w, Some(PART), dependencies::MAX_HOSTS * 2);
    let rt_sql = runtime_sql(&w);
    let (d, rt) = futures::join!(qp.sql(project, &deps_sql), qp.sql(project, &rt_sql));
    let (mut d_recent, mut d_before) = (Vec::new(), Vec::new());
    for x in &d?.rows {
        let Some(s) = dependencies::row_stat(x) else {
            continue;
        };
        match text(x, "part").as_deref() {
            Some("recent") => d_recent.push(s),
            Some("before") => d_before.push(s),
            _ => {}
        }
    }
    let deps = dependencies::shown(&d_recent, &d_before);
    let mut runtime = RuntimeMove::default();
    for x in &rt?.rows {
        let rss = x
            .get("rss")
            .and_then(serde_json::Value::as_i64)
            .filter(|v| *v > 0);
        let p99 = x
            .get("p99_s")
            .and_then(serde_json::Value::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|s| s * 1000.0);
        match text(x, "part").as_deref() {
            Some("recent") => {
                runtime.recent_rss_bytes = rss;
                runtime.recent_loop_p99_ms = p99;
            }
            Some("before") => {
                runtime.before_rss_bytes = rss;
                runtime.before_loop_p99_ms = p99;
            }
            _ => {}
        }
    }
    // The releases between the two periods, and those that touched the
    // route's feature.
    let between: Vec<&str> = rel.iter().skip(1).map(|(n, _)| n.as_str()).collect();
    let touched: HashMap<String, Vec<String>> =
        crate::release_features::by_release(meta, project, environment)
            .into_iter()
            .map(|(release, fs)| (release, fs.into_iter().map(|f| f.key).collect()))
            .collect();
    Ok(found
        .into_iter()
        .map(|(recent, before)| {
            // Any feature sharing the route counts (#999).
            let touched_by: Vec<String> = between
                .iter()
                .filter(|r| {
                    touched
                        .get(**r)
                        .is_some_and(|fs| recent.features().any(|f| fs.iter().any(|x| x == f)))
                })
                .map(|r| (*r).to_owned())
                .collect();
            Drift {
                recent,
                before,
                releases_between: between.len(),
                touched_by,
                dependencies: deps.clone(),
                runtime: runtime.clone(),
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routes::BUCKETS;

    /// A route with `n` requests all in the bucket of `ms`, mean `mean`.
    fn stat(route: &str, n: i64, ms: f64, mean: f64) -> RouteStat {
        let mut buckets = vec![0; BUCKETS];
        let i = super::super::BOUNDS_MS
            .iter()
            .position(|b| *b >= ms)
            .unwrap_or(BUCKETS - 1);
        if let Some(b) = buckets.get_mut(i) {
            *b = n;
        }
        RouteStat {
            method: "GET".into(),
            route: route.into(),
            requests: n,
            sum_ms: (mean * n as f64) as i64,
            max_ms: ms as i64,
            buckets,
            ..RouteStat::default()
        }
    }

    #[test]
    fn a_route_slower_in_p95_and_mean_is_found_and_a_bucket_edge_is_not() {
        let before = [
            stat("/api/x", 200, 250.0, 180.0),
            stat("/api/y", 200, 250.0, 230.0),
        ];
        // x: p95 250 → 500 ms, mean 180 → 400 ms: slowing down.
        // y: p95 250 → 500 ms (just over the bucket edge), mean 230 → 260 ms.
        let recent = [
            stat("/api/x", 200, 500.0, 400.0),
            stat("/api/y", 200, 500.0, 260.0),
        ];
        let found = slowing(&recent, &before);
        assert!(found.iter().any(|(r, _)| r.route == "/api/x"));
        assert!(
            !found.iter().any(|(r, _)| r.route == "/api/y"),
            "a bucket edge alone"
        );
    }

    #[test]
    fn too_few_requests_unnamed_and_health_routes_are_never_judged() {
        let slow = |r: &str, n: i64| stat(r, n, 1000.0, 900.0);
        let fast = |r: &str, n: i64| stat(r, n, 100.0, 80.0);
        let before = [
            fast("/api/x", 10),
            fast("(unmatched)", 500),
            fast("/health", 500),
        ];
        let recent = [
            slow("/api/x", 500),
            slow("(unmatched)", 500),
            slow("/health", 500),
        ];
        assert!(slowing(&recent, &before).is_empty());
    }

    #[test]
    fn a_slowdown_no_release_was_judged_on_is_found_but_a_regressed_release_is_left_to_the_verdict()
    {
        // Apps that ship twice a day: each release has too few requests to
        // be judged, so the verdict calls none of them worse…
        let rel = |name: &str, ms: f64| {
            (
                name.to_owned(),
                vec![stat("/api/x", MIN_REQUESTS - 1, ms, ms * 0.8)],
            )
        };
        let quiet = [rel("a", 250.0), rel("b", 500.0), rel("c", 1000.0)];
        assert!(regressed(&quiet).is_empty());
        // …while the weeks compare 250 → 1000 ms: found.
        let found = slowing(
            &[stat("/api/x", 200, 1000.0, 800.0)],
            &[stat("/api/x", 200, 250.0, 200.0)],
        );
        assert_eq!(found.len(), 1);
        // One busy release that jumped 100 → 1000 ms is the verdict's.
        let busy = |name: &str, ms: f64| (name.to_owned(), vec![stat("/api/x", 200, ms, ms * 0.8)]);
        let jump = [busy("a", 100.0), busy("b", 1000.0)];
        assert!(regressed(&jump).contains("GET /api/x"));
    }

    /// #1149: the former limits of a slowing route (50 requests, 200 ms)
    /// find it again, and what they hid is there too.
    #[test]
    fn a_route_is_compared_whatever_its_traffic_and_found_with_the_former_limits() {
        use crate::candidates::{Compared, Pick, pick};
        let mut all = compared(
            "route",
            "GET /api/x",
            &stat("/api/x", 200, 1000.0, 800.0),
            &stat("/api/x", 200, 250.0, 200.0),
        );
        all.extend(compared(
            "route",
            "GET /api/rare",
            &stat("/api/rare", 4, 100.0, 90.0),
            &stat("/api/rare", 3, 100.0, 80.0),
        ));
        assert_eq!(all.len(), 6, "{all:?}");
        let former = Pick {
            min_size: Some(MIN_REQUESTS),
            min_difference: Some(P95_MIN_MS),
            ..Pick::default()
        };
        let got = pick(Compared::of(all), &former);
        assert_eq!((got.compared, got.matched), (6, 2));
        assert!(got.candidates.iter().all(|c| c.subject == "GET /api/x"));
        assert!(got.candidates.iter().all(|c| c.p.is_none()));
    }

    #[test]
    fn the_runtime_line_says_what_moved_or_normal() {
        let mut m = RuntimeMove {
            before_loop_p99_ms: Some(20.0),
            recent_loop_p99_ms: Some(22.0),
            before_rss_bytes: Some(200 << 20),
            recent_rss_bytes: Some(210 << 20),
        };
        assert!(m.line().contains("normal"));
        m.recent_loop_p99_ms = Some(80.0);
        assert!(m.loop_moved() && m.line().contains("event-loop"));
        assert!(RuntimeMove::default().line().contains("not measured"));
    }
}
