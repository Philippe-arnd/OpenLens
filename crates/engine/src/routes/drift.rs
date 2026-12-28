//! Routes over weeks (#771, D-121): a production-only signal. A release is
//! compared with the one before (D-083), so a route that gets slower with
//! no code change (a table that grows, a missing index, a database under
//! pressure), or a little on each of many releases, shows in no release.
//! Here the periods are weeks, whatever releases happened in between: **the
//! last [`RECENT_DAYS`] days** against **days [`BEFORE_TO_DAYS`] + 1 to
//! [`BEFORE_FROM_DAYS`] ago**.
//!
//! Nothing says that a route is slow, or slower enough (D-200, D-253):
//!
//! - [`candidates`] compares every route and outgoing host measured in both
//!   periods, for `insights`, and the caller filters;
//! - [`one`] gives a ticket everything measured on the route it names: both
//!   periods, the outgoing calls ([`crate::dependencies`], D-090), the
//!   runtime (event-loop delay and memory, D-087) and the releases in
//!   between, with those that touched the route's feature code (D-095).
//!
//! The p95 is a bucket's upper bound (250, 500, 750 ms…), the mean is
//! exact: both are given. Health checks (D-110) and the SDKs'
//! `(unmatched)`, `(static)` and `(regex)` names are no candidate.

use std::collections::HashMap;

use openlens_featuremap::FeatureMap;
use openlens_meta::Meta;
use openlens_query::QueryEngine;
use serde::Serialize;

use super::{
    MAX_ROUTES, RouteStat, attach, exemplars_sql, picked, ranked_key_actions, row_stat,
    stats_sql_stores,
};
use crate::candidates::{Candidate, Group};
use crate::dependencies;
use crate::{EngineError, Result, text};

/// Days of the recent period, up to now.
pub const RECENT_DAYS: i64 = 7;
/// The earlier period starts this many days ago…
pub const BEFORE_FROM_DAYS: i64 = 28;
/// …and ends this many days ago (days 22 to 28 ago).
pub const BEFORE_TO_DAYS: i64 = 21;
/// Releases of the span read at most.
pub const MAX_RELEASES: usize = 100;

/// The runtime of the two periods: what is shown next to the route.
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
    /// One line for a person: the numbers of both periods, or that they
    /// were not measured.
    #[must_use]
    pub fn line(&self) -> String {
        let mut parts = Vec::new();
        if let (Some(b), Some(r)) = (self.before_loop_p99_ms, self.recent_loop_p99_ms) {
            parts.push(format!("event-loop delay p99 {b:.0} → {r:.0} ms"));
        }
        if let (Some(b), Some(r)) = (self.before_rss_bytes, self.recent_rss_bytes) {
            parts.push(format!("largest memory {} → {} MB", b >> 20, r >> 20));
        }
        if parts.is_empty() {
            "Runtime: not measured in both periods (the Node SDK's express() sends it).".into()
        } else {
            format!("Runtime: {}.", parts.join(", "))
        }
    }
}

/// One route over weeks, with what else was measured.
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
    /// The outgoing hosts called in both periods, most calls first.
    pub dependencies: Vec<dependencies::Compared>,
    /// The runtime of the two periods.
    pub runtime: RuntimeMove,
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

/// The releases seen in the span, oldest first.
async fn releases(q: &QueryEngine, project: &str, environment: &str) -> Result<Vec<String>> {
    let since = (chrono::Utc::now() - chrono::Duration::days(BEFORE_FROM_DAYS)).format("%Y-%m-%d");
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
    Ok(r.rows.iter().filter_map(|x| text(x, "part")).collect())
}

/// The route `name` (`GET /api/orders`) of `environment` in both periods,
/// whatever its numbers, with what else was measured; none when it had no
/// request in one of them. `meta` gives the features each release touched.
///
/// # Errors
/// A bad environment or a failed query.
pub async fn one(
    q: &QueryEngine,
    meta: &Meta,
    project: &str,
    environment: &str,
    map: Option<&FeatureMap>,
    name: &str,
) -> Result<Option<Drift>> {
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
    let of = |all: Vec<RouteStat>| all.into_iter().find(|s| s.requests > 0 && s.name() == name);
    let (Some(recent), Some(before)) = (of(recent), of(before)) else {
        return Ok(None);
    };
    // What else was measured: the outgoing calls and the runtime of both
    // periods, and the releases.
    let deps_sql = dependencies::stats_sql(&w, Some(PART), dependencies::MAX_HOSTS * 2);
    let rt_sql = runtime_sql(&w);
    let (d, rt, rel) = futures::join!(
        qp.sql(project, &deps_sql),
        qp.sql(project, &rt_sql),
        releases(q, project, environment)
    );
    let rel = rel?;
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
    let deps = dependencies::compared(&d_recent, &d_before);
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
    let between = rel.get(1..).unwrap_or_default();
    let touched: HashMap<String, Vec<String>> =
        crate::release_features::by_release(meta, project, environment)
            .into_iter()
            .map(|(release, fs)| (release, fs.into_iter().map(|f| f.key).collect()))
            .collect();
    // Any feature sharing the route counts (#999).
    let touched_by: Vec<String> = between
        .iter()
        .filter(|r| {
            touched
                .get(*r)
                .is_some_and(|fs| recent.features().any(|f| fs.iter().any(|x| x == f)))
        })
        .cloned()
        .collect();
    Ok(Some(Drift {
        recent,
        before,
        releases_between: between.len(),
        touched_by,
        dependencies: deps,
        runtime,
    }))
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
            min_size: Some(50),
            min_difference: Some(200.0),
            ..Pick::default()
        };
        let got = pick(Compared::of(all), &former);
        assert_eq!((got.compared, got.matched), (6, 2));
        assert!(got.candidates.iter().all(|c| c.subject == "GET /api/x"));
        assert!(got.candidates.iter().all(|c| c.p.is_none()));
    }

    #[test]
    fn the_runtime_line_gives_both_periods_whatever_the_move() {
        let mut m = RuntimeMove {
            before_loop_p99_ms: Some(20.0),
            recent_loop_p99_ms: Some(22.0),
            before_rss_bytes: Some(200 << 20),
            recent_rss_bytes: Some(210 << 20),
        };
        let line = m.line();
        assert!(
            line.contains("20 → 22 ms") && line.contains("200 → 210 MB"),
            "{line}"
        );
        m.recent_rss_bytes = None;
        assert!(m.line().contains("event-loop") && !m.line().contains("memory"));
        assert!(RuntimeMove::default().line().contains("not measured"));
    }
}
