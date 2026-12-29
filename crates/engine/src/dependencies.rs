//! Outgoing dependencies (#608, D-090): the `$client_stats` the Node SDK
//! (`captureOutgoing()`) and OTLP (`http.client.request.duration`) send,
//! one data point of OpenTelemetry's `http.client.request.duration`
//! histogram per (method, `server.address`, status code) per stats window
//! (1, 5 or 10 minutes, #628), summed per external host. Not an APM: no spans, no paths.
//!
//! - **Calls, failures and duration** per host, the duration as a merged
//!   histogram with the routes' bounds ([`crate::routes::BOUNDS_MS`]): p95
//!   is the upper bound of the bucket that holds it. A call **fails** when
//!   it got a 5xx or no response at all (status 0, with an `error.type`).
//! - **Against what ran before** ([`compared`]): each host called on both
//!   sides, its share of failed calls with the interval of the difference,
//!   and its p95: numbers, never a verdict (#1145, D-210). A dependency's
//!   trouble is often not the release's.
//! - **Over weeks** ([`crate::routes::drift`]): the same comparison between
//!   two periods.
//! - **Alerts:** the share of failed calls in an alert rule of the project
//!   ([`crate::rules`]); no limit of our own (#1143).
//!
//! The stats are read from `raw_events`: the `events` view leaves them
//! out, so no user KPI ever counts them.

use std::collections::HashMap;

use openlens_query::QueryEngine;
use serde::Serialize;

use crate::routes::{BUCKETS, RouteStat, bucket_sql, whole_ms_sql};
use crate::whole::{GROUPS, among, per_part_sql};
use crate::{EngineError, Result, int, text};

/// Hosts read at most (the SDK sends at most 50 per window and process).
pub const MAX_HOSTS: usize = 200;
/// Days `dependencies.list` reads at most.
pub const MAX_DAYS: i64 = 90;
/// One external host's numbers.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct DependencyStat {
    /// `server.address`: the host name only, never a path or a query.
    pub host: String,
    /// Calls.
    pub calls: i64,
    /// Calls that failed: a 5xx or no response.
    pub errors: i64,
    /// Of those, calls that got no response (network error, timeout).
    pub no_response: i64,
    /// Sum of the durations, ms.
    pub sum_ms: i64,
    /// Largest duration, ms.
    pub max_ms: i64,
    /// Calls per duration bucket ([`crate::routes::BOUNDS_MS`]).
    pub buckets: Vec<i64>,
}

impl DependencyStat {
    /// The histogram as a route's, whose quantile rule applies.
    pub(crate) fn histogram(&self) -> RouteStat {
        RouteStat {
            requests: self.calls,
            errors: self.errors,
            sum_ms: self.sum_ms,
            max_ms: self.max_ms,
            buckets: self.buckets.clone(),
            ..RouteStat::default()
        }
    }
    /// Share of calls that failed.
    #[must_use]
    pub fn error_rate(&self) -> f64 {
        self.errors as f64 / self.calls.max(1) as f64
    }
    /// p95, ms: the upper bound of its bucket.
    #[must_use]
    pub fn p95(&self) -> f64 {
        self.histogram().p95()
    }
}

/// The SQL summing the stats per host (and per the `extra` expression,
/// selected as `part`) where `w` holds, `limit` rows at most.
pub(crate) fn stats_sql(w: &str, extra: Option<&str>, limit: usize) -> String {
    // One data point of `http.client.request.duration`: OpenTelemetry
    // semantic-convention attributes, durations in seconds.
    let attr = |k: &str, pat: &str| format!("regexp_match(properties, '\"{k}\":{pat}')[1]");
    let int_of = |k: &str| format!("COALESCE(CAST({} AS BIGINT), 0)", attr(k, "([0-9]{1,18})"));
    let secs_of = |k: &str| {
        format!(
            "COALESCE(CAST({} AS DOUBLE), 0)",
            attr(k, "([0-9]{1,12}(?:\\.[0-9]{1,9})?(?:[eE][-+]?[0-9]{1,3})?)")
        )
    };
    let buckets: Vec<String> = (1..=BUCKETS)
        .map(|i| format!("sum({}) AS b{i}", bucket_sql(i)))
        .collect();
    let host = attr("server\\.address", "\"([A-Za-z0-9._:\\[\\]-]{1,253})\"");
    let status = int_of("http\\.response\\.status_code");
    let count = int_of("count");
    let (sel, group) = extra.map_or((String::new(), String::new()), |e| {
        (format!("{e} AS part, "), format!("{e}, "))
    });
    format!(
        "SELECT {sel}{host} AS host, sum({count}) AS calls, \
         sum(CASE WHEN {status} >= 500 OR {status} < 100 THEN {count} ELSE 0 END) AS errors, \
         sum(CASE WHEN {status} < 100 THEN {count} ELSE 0 END) AS no_response, \
         {sum} AS sum_ms, {max} AS max_ms, {buckets} \
         FROM raw_events WHERE event = '{event}' AND {w} \
         GROUP BY {group}{host} ORDER BY calls DESC LIMIT {limit}",
        sum = whole_ms_sql(&format!("sum({})", secs_of("sum"))),
        max = whole_ms_sql(&format!("max({})", secs_of("max"))),
        buckets = buckets.join(", "),
        event = openlens_event::names::CLIENT_STATS,
    )
}

pub(crate) fn row_stat(r: &serde_json::Map<String, serde_json::Value>) -> Option<DependencyStat> {
    Some(DependencyStat {
        host: text(r, "host")?,
        calls: int(r, "calls"),
        errors: int(r, "errors"),
        no_response: int(r, "no_response"),
        sum_ms: int(r, "sum_ms"),
        max_ms: int(r, "max_ms"),
        buckets: (1..=BUCKETS).map(|i| int(r, &format!("b{i}"))).collect(),
    })
}

/// The environment as a query parameter.
fn env_param(params: &mut openlens_sqlgen::Params, environment: &str) -> Result<String> {
    params
        .set("env", environment)
        .map_err(|_| EngineError::InvalidFilter("environment"))
}

/// Each host of `environment` over the last `days`, most calls first.
///
/// # Errors
/// A bad environment or a failed query.
pub async fn list(
    q: &QueryEngine,
    project: &str,
    environment: &str,
    days: i64,
) -> Result<Vec<DependencyStat>> {
    let days = days.clamp(1, MAX_DAYS);
    let mut params = openlens_sqlgen::Params::new();
    let env = env_param(&mut params, environment)?;
    let since = (chrono::Utc::now() - chrono::Duration::days(days)).format("%Y-%m-%d");
    let w = format!(
        "date >= '{since}' AND timestamp >= now() - INTERVAL '{days} days' AND environment = {env}"
    );
    let r = q
        .with_params(&params)
        .sql(project, &stats_sql(&w, None, MAX_HOSTS))
        .await?;
    Ok(r.rows.iter().filter_map(row_stat).collect())
}

/// The hosts of each of `releases` in `environment` since `since` (a
/// `YYYY-MM-DD` day), by release name: what the verdict shows.
///
/// # Errors
/// A bad environment or a failed query.
pub(crate) async fn by_release(
    q: &QueryEngine,
    project: &str,
    environment: &str,
    since: &str,
    releases: &[&str],
) -> Result<HashMap<String, Vec<DependencyStat>>> {
    let mut params = openlens_sqlgen::Params::new();
    let env = env_param(&mut params, environment)?;
    let only = among(&mut params, "release", releases);
    let w = format!("date >= '{since}' AND environment = {env} AND {only}");
    let sums = stats_sql(&w, Some("release"), GROUPS);
    let r = q
        .with_params(&params)
        .sql(project, &per_part_sql(&sums, "calls", MAX_HOSTS))
        .await?;
    let mut out: HashMap<String, Vec<DependencyStat>> = HashMap::new();
    for x in &r.rows {
        if let (Some(release), Some(s)) = (text(x, "part"), row_stat(x)) {
            out.entry(release).or_default().push(s);
        }
    }
    Ok(out)
}

/// The latest release of an environment with client stats and the one
/// before it, each with its hosts.
#[derive(Debug, Clone, Default)]
pub struct ReleasePair {
    /// The latest release's name.
    pub current: String,
    /// Its hosts.
    pub current_hosts: Vec<DependencyStat>,
    /// The release before it, with its hosts, when there is one.
    pub previous: Option<(String, Vec<DependencyStat>)>,
}

/// The two latest releases of `environment` by their first client stats
/// over the releases' window, with their hosts; `None` without a release
/// in the stats.
///
/// # Errors
/// A bad environment or a failed query.
pub async fn latest_releases(
    q: &QueryEngine,
    project: &str,
    environment: &str,
) -> Result<Option<ReleasePair>> {
    let since = (chrono::Utc::now() - chrono::Duration::days(crate::releases::WINDOW_DAYS))
        .format("%Y-%m-%d")
        .to_string();
    let mut params = openlens_sqlgen::Params::new();
    let env = env_param(&mut params, environment)?;
    let w = format!(
        "event = '{event}' AND date >= '{since}' AND environment = {env} \
         AND release IS NOT NULL AND release <> ''",
        event = openlens_event::names::CLIENT_STATS,
    );
    let r = q
        .with_params(&params)
        .sql(
            project,
            &format!(
                "SELECT release AS part, min(timestamp) AS first_ts FROM raw_events WHERE {w} \
                 GROUP BY release ORDER BY first_ts DESC LIMIT 2"
            ),
        )
        .await?;
    let names: Vec<String> = r.rows.iter().filter_map(|x| text(x, "part")).collect();
    let Some(current) = names.first().cloned() else {
        return Ok(None);
    };
    let previous = names.get(1).cloned();
    let mut list = vec![params.set("cur", &current)];
    if let Some(p) = &previous {
        list.push(params.set("prev", p));
    }
    // A release name the query cannot hold: no comparison.
    let Ok(list) = list.into_iter().collect::<std::result::Result<Vec<_>, _>>() else {
        return Ok(None);
    };
    let w = format!(
        "date >= '{since}' AND environment = {env} AND ({})",
        list.iter()
            .map(|r| format!("release = {r}"))
            .collect::<Vec<_>>()
            .join(" OR ")
    );
    let r = q
        .with_params(&params)
        .sql(project, &stats_sql(&w, Some("release"), MAX_HOSTS * 2))
        .await?;
    let mut out = ReleasePair {
        current: current.clone(),
        ..ReleasePair::default()
    };
    let mut before = Vec::new();
    for x in &r.rows {
        let (Some(release), Some(s)) = (text(x, "part"), row_stat(x)) else {
            continue;
        };
        if release == current {
            out.current_hosts.push(s);
        } else {
            before.push(s);
        }
    }
    out.previous = previous.map(|p| (p, before));
    Ok(Some(out))
}

/// One host on two sides: numbers, and no word on what they mean (#1145).
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Compared {
    /// The host.
    pub host: String,
    /// Calls now.
    pub calls: i64,
    /// Calls before.
    pub previous_calls: i64,
    /// Share of failed calls now.
    pub error_rate: f64,
    /// The same, before.
    pub previous_error_rate: f64,
    /// The interval of the difference between the two shares, valid at
    /// every look (D-243).
    pub interval: Option<(f64, f64)>,
    /// p95 now, ms.
    pub p95_ms: f64,
    /// p95 before, ms.
    pub previous_p95_ms: f64,
}

/// Each host called on both sides, most calls first.
#[must_use]
pub fn compared(current: &[DependencyStat], previous: &[DependencyStat]) -> Vec<Compared> {
    let mut out: Vec<Compared> = current
        .iter()
        .filter(|c| c.calls > 0)
        .filter_map(|c| {
            let p = previous.iter().find(|p| p.calls > 0 && p.host == c.host)?;
            Some(Compared {
                host: c.host.clone(),
                calls: c.calls,
                previous_calls: p.calls,
                error_rate: c.error_rate(),
                previous_error_rate: p.error_rate(),
                interval: crate::verdict::difference((c.errors, c.calls), (p.errors, p.calls))
                    .map(|d| d.0),
                p95_ms: c.p95(),
                previous_p95_ms: p.p95(),
            })
        })
        .collect();
    out.sort_by_key(|c| std::cmp::Reverse(c.calls));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stat(host: &str, calls: i64, errors: i64, bucket: usize) -> DependencyStat {
        let mut buckets = vec![0; BUCKETS];
        buckets[bucket] = calls;
        DependencyStat {
            host: host.into(),
            calls,
            errors,
            no_response: 0,
            sum_ms: 0,
            max_ms: 20_000,
            buckets,
        }
    }

    #[test]
    fn a_host_that_fails_more_or_slows_down_shows_in_its_numbers() {
        let before = [stat("api.stripe.com", 400, 0, 5)];
        let one = |now: DependencyStat| compared(&[now], &before).remove(0);
        let failing = one(stat("api.stripe.com", 400, 80, 5));
        assert!(failing.interval.is_some_and(|(low, _)| low > 0.0));
        let slow = one(stat("api.stripe.com", 400, 0, 10));
        assert!(slow.p95_ms > slow.previous_p95_ms);
        let same = one(before[0].clone());
        assert_eq!(same.p95_ms, same.previous_p95_ms);
        assert!(
            same.interval
                .is_none_or(|(low, high)| low <= 0.0 && high >= 0.0)
        );
    }

    #[test]
    fn hosts_are_compared_in_numbers_whatever_their_calls() {
        let before = [
            stat("api.stripe.com", 400, 0, 5),
            stat("gone.example", 9, 0, 5),
        ];
        let now = [
            stat("api.stripe.com", 10, 1, 10),
            stat("new.example", 900, 0, 5),
        ];
        let all = compared(&now, &before);
        assert_eq!(all.len(), 1, "only the hosts of both sides: {all:?}");
        let c = &all[0];
        assert_eq!((c.calls, c.previous_calls), (10, 400));
        assert!((c.error_rate - 0.1).abs() < 1e-9 && c.previous_error_rate == 0.0);
        // Ten calls: a wide interval says how little they show.
        assert!(c.interval.is_some_and(|(lo, hi)| hi - lo > 0.2), "{c:?}");
    }
}
