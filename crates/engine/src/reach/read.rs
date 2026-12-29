//! Reading what server reach needs (#959, D-157): the browser's failed
//! requests with a trace id, and around them the server SDKs' trace
//! filters, process starts and routes; then classifying each request.
//! Every read is bounded: the latest [`MAX_CLASSIFIED`] traced requests,
//! [`MAX_FILTERS`] filters over at most [`MAX_RANGES`] stretches of time.

use std::collections::HashMap;

use chrono::{DateTime, Duration, TimeZone, Utc};
use openlens_query::QueryEngine;
use serde::Serialize;

use super::{Asked, Evidence, Filter, Reach, SKEW_S, Template, WINDOW_S, Why, classify};
use crate::errors::{INTERRUPTED, SERVER_ID, TRACE_ID};
use crate::routes::{Exemplar, attr_sql, exemplars_of};
use crate::{Result, int, text};

/// Traced failed requests classified at most: the latest ones. Older
/// ones count as unknown, and the split says it was capped.
pub const MAX_CLASSIFIED: usize = 2_000;
/// Trace filters read at most.
pub const MAX_FILTERS: usize = 500;
/// Stretches of time the filters are read over at most (the latest).
pub const MAX_RANGES: usize = 100;
/// Process starts read at most.
const MAX_STARTS: usize = 1_000;
/// Latest classified requests listed with their server side.
pub const RECENT_MAX: usize = 10;
/// Days of route stats whose routes say what the server SDK counts.
pub const ROUTE_DAYS: i64 = 30;
/// Routes read at most.
const MAX_ROUTES: usize = 1_000;

/// One failed request of the browser, as read.
#[derive(Debug, Clone, Default)]
pub struct Failed {
    /// Its user (never `$server`), to count people by: the user on that
    /// day when some are measured anonymously (D-322).
    pub uid: Option<String>,
    /// When the browser saw it fail.
    pub at: DateTime<Utc>,
    /// `$ms`: how long after it was sent.
    pub ms: Option<f64>,
    /// Its trace id.
    pub trace: Option<String>,
    /// `$method`.
    pub method: Option<String>,
    /// `$path`.
    pub path: Option<String>,
    /// `$status` (0 without a response).
    pub status: i64,
}

impl Failed {
    /// The request to classify.
    #[must_use]
    pub fn asked(&self) -> Asked<'_> {
        Asked {
            trace: self.trace.as_deref(),
            at: self.at,
            ms: self.ms,
            method: self.method.as_deref(),
            path: self.path.as_deref(),
        }
    }
}

/// The columns [`row`] reads, on events of the `events` view.
pub(crate) fn columns() -> String {
    format!(
        "on_day(nullif(distinct_id, '{SERVER_ID}'), timestamp) AS uid, \
         CAST(date_part('epoch', timestamp) * 1000 AS BIGINT) AS at_ms, \
         {TRACE_ID} AS trace, \
         CAST(regexp_match(properties, '\"\\$ms\":([0-9]{{1,10}}(?:\\.[0-9]{{1,9}})?)[,}}]')[1] AS DOUBLE) AS ms, \
         regexp_match(properties, '\"\\$method\":\"([A-Za-z]{{1,10}})\"')[1] AS method, \
         regexp_match(properties, '\"\\$path\":\"([^\"]{{1,300}})\"')[1] AS target, \
         CAST(regexp_match(properties, '\"\\$status\":([0-9]{{1,3}})')[1] AS BIGINT) AS status"
    )
}

/// A row of [`columns`].
pub(crate) fn row(r: &serde_json::Map<String, serde_json::Value>) -> Option<Failed> {
    let at = Utc.timestamp_millis_opt(int(r, "at_ms")).single()?;
    Some(Failed {
        uid: text(r, "uid"),
        at,
        ms: r.get("ms").and_then(serde_json::Value::as_f64),
        trace: text(r, "trace").filter(|t| super::valid_trace_id(t)),
        method: text(r, "method").map(|m| m.to_ascii_uppercase()),
        path: text(r, "target"),
        status: int(r, "status"),
    })
}

/// The latest `limit` failed requests over `src` where `w` holds, with a
/// trace id, not interrupted by the visitor (#971), newest first.
///
/// # Errors
/// A failed query.
pub async fn traced(
    q: &QueryEngine,
    project: &str,
    src: &str,
    w: &str,
    limit: usize,
) -> Result<Vec<Failed>> {
    let sql = format!(
        "SELECT {cols} FROM {src} WHERE {w} AND event = '$request_failed' \
         AND NOT {INTERRUPTED} AND {TRACE_ID} IS NOT NULL ORDER BY timestamp DESC LIMIT {limit}",
        cols = columns()
    );
    Ok(q.sql(project, &sql)
        .await?
        .rows
        .iter()
        .filter_map(row)
        .collect())
}

/// A SQL timestamp literal (UTC, to the microsecond).
fn lit(t: DateTime<Utc>) -> String {
    format!(
        "CAST('{}' AS TIMESTAMP)",
        t.format("%Y-%m-%dT%H:%M:%S%.6fZ")
    )
}

/// The stretches of time a filter around one of `asked` may be stamped
/// in (its window's start, with the clock skew), merged, the latest
/// [`MAX_RANGES`] at most.
#[must_use]
pub fn ranges(asked: &[Asked<'_>]) -> Vec<(DateTime<Utc>, DateTime<Utc>)> {
    let mut spans: Vec<(DateTime<Utc>, DateTime<Utc>)> = asked
        .iter()
        .filter(|a| a.trace.is_some())
        .map(|a| {
            let (from, to) = a.span();
            (
                from - Duration::seconds(WINDOW_S + SKEW_S),
                to + Duration::seconds(SKEW_S),
            )
        })
        .collect();
    spans.sort_by_key(|s| s.0);
    let mut merged: Vec<(DateTime<Utc>, DateTime<Utc>)> = Vec::new();
    for (from, to) in spans {
        match merged.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => merged.push((from, to)),
        }
    }
    let skip = merged.len().saturating_sub(MAX_RANGES);
    merged.split_off(skip)
}

/// The SQL condition of `ranges` on the column `timestamp`.
fn ranges_sql(ranges: &[(DateTime<Utc>, DateTime<Utc>)]) -> String {
    ranges
        .iter()
        .map(|(a, b)| format!("(timestamp >= {} AND timestamp <= {})", lit(*a), lit(*b)))
        .collect::<Vec<_>>()
        .join(" OR ")
}

/// What the server SDKs of environment `env` (a SQL expression: a bound
/// placeholder or a literal, on `q`'s parameters) sent around `asked`.
/// Nothing is read when none carries a trace id.
///
/// # Errors
/// A failed query.
pub async fn evidence(
    q: &QueryEngine,
    project: &str,
    env: &str,
    asked: &[Asked<'_>],
) -> Result<Evidence> {
    let ranges = ranges(asked);
    let Some(first) = ranges.first().map(|r| r.0) else {
        return Ok(Evidence::default());
    };
    let since = first.format("%Y-%m-%d");
    let within = ranges_sql(&ranges);
    let routes_since = (first - Duration::days(ROUTE_DAYS)).format("%Y-%m-%d");
    let filters_sql = format!(
        "SELECT CAST(date_part('epoch', timestamp) * 1000 AS BIGINT) AS at_ms, properties FROM raw_events \
         WHERE event = '{filter}' AND date >= '{since}' AND environment = {env} AND ({within}) \
         ORDER BY timestamp DESC LIMIT {MAX_FILTERS}",
        filter = openlens_event::names::TRACE_FILTER,
    );
    let starts_sql = format!(
        "SELECT CAST(date_part('epoch', timestamp) * 1000 AS BIGINT) AS at_ms FROM raw_events \
         WHERE event = '{runtime}' AND date >= '{since}' AND environment = {env} \
         AND strpos(properties, '\"process.start\":true') > 0 AND ({within}) LIMIT {MAX_STARTS}",
        runtime = openlens_event::names::RUNTIME_STATS,
    );
    let routes_sql = format!(
        "SELECT DISTINCT {method} AS method, {route} AS route FROM raw_events \
         WHERE event = '{stats}' AND date >= '{routes_since}' AND environment = {env} LIMIT {MAX_ROUTES}",
        method = attr_sql("http\\.request\\.method", "\"([A-Z]{1,10})\""),
        route = attr_sql("http\\.route", "\"((?:[^\"\\\\]|\\\\.){1,300})\""),
        stats = openlens_event::names::REQUEST_STATS,
    );
    let (filters, starts, routes) = futures::join!(
        q.sql(project, &filters_sql),
        q.sql(project, &starts_sql),
        q.sql(project, &routes_sql)
    );
    let at = |r: &serde_json::Map<String, serde_json::Value>| {
        Utc.timestamp_millis_opt(int(r, "at_ms")).single()
    };
    Ok(Evidence {
        filters: filters?
            .rows
            .iter()
            .filter_map(|r| Filter::parse(at(r)?, &text(r, "properties")?))
            .collect(),
        starts: starts?.rows.iter().filter_map(at).collect(),
        routes: routes?
            .rows
            .iter()
            .filter_map(|r| {
                Some(Template {
                    method: text(r, "method")?,
                    route: text(r, "route")?,
                })
            })
            .collect(),
    })
}

/// The server's side of a received request: the route stats exemplar
/// with its trace id, when the server SDK kept one (the slowest request
/// of its route and window, or its first 5xx).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ServerSide {
    /// `PUT /api/tasks/:id`.
    pub route: String,
    /// The status code the server answered.
    pub status: i64,
    /// How long the server took, ms.
    pub ms: f64,
}

/// The exemplars of environment `env` carrying one of `traces` (at most
/// [`RECENT_MAX`]) within `ranges`, by trace id.
///
/// # Errors
/// A failed query.
pub async fn server_sides(
    q: &QueryEngine,
    project: &str,
    env: &str,
    traces: &[(&str, Asked<'_>)],
) -> Result<HashMap<String, ServerSide>> {
    let traces: Vec<&(&str, Asked<'_>)> = traces
        .iter()
        .filter(|(t, _)| super::valid_trace_id(t))
        .take(RECENT_MAX)
        .collect();
    let asked: Vec<Asked<'_>> = traces.iter().map(|(_, a)| *a).collect();
    let ranges = ranges(&asked);
    let Some(first) = ranges.first().map(|r| r.0) else {
        return Ok(HashMap::new());
    };
    // Trace ids are 32 hex digits (checked): safe inside the SQL text.
    let any = traces
        .iter()
        .map(|(t, _)| format!("strpos(properties, '{t}') > 0"))
        .collect::<Vec<_>>()
        .join(" OR ");
    let sql = format!(
        "SELECT {method} AS method, {route} AS route, \
         CAST({status} AS BIGINT) AS status, properties FROM raw_events \
         WHERE event = '{stats}' AND date >= '{since}' AND environment = {env} \
         AND ({within}) AND ({any}) LIMIT {limit}",
        method = attr_sql("http\\.request\\.method", "\"([A-Z]{1,10})\""),
        route = attr_sql("http\\.route", "\"((?:[^\"\\\\]|\\\\.){1,300})\""),
        status = attr_sql("http\\.response\\.status_code", "([0-9]{1,3})"),
        stats = openlens_event::names::REQUEST_STATS,
        since = first.format("%Y-%m-%d"),
        within = ranges_sql(&ranges),
        limit = RECENT_MAX * 4,
    );
    let mut out = HashMap::new();
    for r in &q.sql(project, &sql).await?.rows {
        let (Some(method), Some(route), Some(props)) =
            (text(r, "method"), text(r, "route"), text(r, "properties"))
        else {
            continue;
        };
        for e in exemplars_of(&props, int(r, "status")) {
            let Exemplar {
                trace_id: Some(t),
                ms,
                status,
                ..
            } = e
            else {
                continue;
            };
            if traces.iter().any(|(x, _)| *x == t) {
                out.entry(t).or_insert_with(|| ServerSide {
                    route: format!("{method} {route}"),
                    status,
                    ms,
                });
            }
        }
    }
    Ok(out)
}

/// One failed request with what the server saw of it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Classified {
    /// When the browser saw it fail (RFC 3339, UTC).
    pub time: String,
    /// `GET`, `PUT`…
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// Its path as the browser SDK sent it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The status the browser got (0: no response).
    pub status: i64,
    /// Its trace id (random, not personal): open it in your tracing tool.
    pub trace_id: String,
    /// Whether the server saw it.
    pub reach: Reach,
    /// Why not known, when `reach` is `unknown`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<Why>,
    /// The server's side, when received and an exemplar has its trace id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server: Option<ServerSide>,
}

/// Each of `failed` classified against `ev` at `now`, in order.
#[must_use]
pub fn classify_all(
    failed: &[Failed],
    ev: &Evidence,
    now: DateTime<Utc>,
) -> Vec<(Reach, Option<Why>)> {
    failed
        .iter()
        .map(|f| classify(&f.asked(), ev, now))
        .collect()
}

/// The template among `ev`'s routes that `f`'s path matches, by name.
#[must_use]
pub fn route_of(f: &Failed, ev: &Evidence) -> Option<String> {
    ev.routes
        .iter()
        .find(|t| {
            super::matches(
                t,
                f.method.as_deref(),
                f.path.as_deref().unwrap_or_default(),
            )
        })
        .map(Template::name)
}

/// The latest [`RECENT_MAX`] of `failed` (newest first) as listed, with
/// the server's side of the received ones.
///
/// # Errors
/// A failed query.
pub async fn recent(
    q: &QueryEngine,
    project: &str,
    env: &str,
    failed: &[Failed],
    verdicts: &[(Reach, Option<Why>)],
) -> Result<Vec<Classified>> {
    let list: Vec<(&Failed, &(Reach, Option<Why>))> =
        failed.iter().zip(verdicts).take(RECENT_MAX).collect();
    let received: Vec<(&str, Asked<'_>)> = list
        .iter()
        .filter(|(_, v)| v.0 == Reach::Received)
        .filter_map(|(f, _)| Some((f.trace.as_deref()?, f.asked())))
        .collect();
    let sides = if received.is_empty() {
        HashMap::new()
    } else {
        server_sides(q, project, env, &received).await?
    };
    Ok(list
        .into_iter()
        .filter_map(|(f, (reach, why))| {
            let trace = f.trace.clone()?;
            Some(Classified {
                time: f.at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                method: f.method.clone(),
                path: f.path.clone(),
                status: f.status,
                server: sides.get(&trace).cloned(),
                trace_id: trace,
                reach: *reach,
                why: *why,
            })
        })
        .collect())
}

/// Failure rows the alert reads at most; past it, nobody is left out.
const MAX_ALERT_ROWS: usize = 5_000;

/// The users of production whose every failure from `from` to `now` (an
/// `$error`, or a `$request_failed` the visitor did not interrupt) is a
/// request that never reached the server: the failing-requests alert
/// leaves them out (#959, D-157). The team is left out here as it is of the
/// count they are taken off. With anonymous users, each one counts once a
/// day (D-322). 0 when anything is unknown or the read is capped: never more
/// alerts left out than proven.
///
/// # Errors
/// A failed query.
pub async fn unreached_users(
    q: &QueryEngine,
    project: &str,
    from: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<i64> {
    let sql = format!(
        "SELECT {cols}, event AS ev FROM events WHERE date >= '{since}' \
         AND timestamp >= {from} AND timestamp <= {to} AND environment = 'production' \
         AND event IN ('$request_failed', '$error') AND NOT (event = '$request_failed' AND {INTERRUPTED}) \
         AND NOT is_internal(distinct_id) LIMIT {limit}",
        cols = columns(),
        since = from.format("%Y-%m-%d"),
        from = lit(from),
        to = lit(now),
        limit = MAX_ALERT_ROWS + 1,
    );
    let rows = q.sql(project, &sql).await?.rows;
    if rows.len() > MAX_ALERT_ROWS {
        return Ok(0);
    }
    let mut failed = Vec::new();
    let mut other: std::collections::HashSet<String> = std::collections::HashSet::new();
    for r in &rows {
        let Some(f) = row(r) else { continue };
        let Some(uid) = f.uid.clone() else { continue };
        if text(r, "ev").as_deref() == Some("$request_failed") && f.trace.is_some() {
            failed.push(f);
        } else {
            other.insert(uid);
        }
    }
    if failed.is_empty() {
        return Ok(0);
    }
    let asked: Vec<Asked<'_>> = failed.iter().map(Failed::asked).collect();
    let ev = evidence(q, project, "'production'", &asked).await?;
    for (f, (reach, _)) in failed.iter().zip(classify_all(&failed, &ev, now)) {
        if reach != Reach::NotReceived
            && let Some(u) = &f.uid
        {
            other.insert(u.clone());
        }
    }
    let unreached: std::collections::HashSet<&String> = failed
        .iter()
        .filter_map(|f| f.uid.as_ref())
        .filter(|u| !other.contains(*u))
        .collect();
    Ok(unreached.len() as i64)
}

/// A route's browser failures with a trace id, by whether the server saw
/// them (#959): what `routes.list` shows beside the server's numbers.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct RouteReach {
    /// Received (probably: a Bloom filter has false positives).
    pub received: i64,
    /// Never reached the server: the network or the device.
    pub not_received: i64,
    /// Not known (no filter, saturated, a restart, too recent).
    pub unknown: i64,
}

/// The browser's traced failures of `environment` over the last `days`,
/// by the route template of the server SDK their path matches (`PUT
/// /api/tasks/:id`). Failures matching no route are not listed.
///
/// # Errors
/// A bad environment or a failed query.
pub async fn per_route(
    q: &QueryEngine,
    project: &str,
    environment: &str,
    days: i64,
) -> Result<HashMap<String, RouteReach>> {
    let mut params = openlens_sqlgen::Params::new();
    let env = params
        .set("env", environment)
        .map_err(|_| crate::EngineError::InvalidFilter("environment"))?;
    let since = (Utc::now() - Duration::days(days)).format("%Y-%m-%d");
    let w = format!(
        "date >= '{since}' AND timestamp >= now() - INTERVAL '{days} days' AND environment = {env}"
    );
    let q = &q.with_params(&params);
    let failed = traced(q, project, "events", &w, MAX_CLASSIFIED).await?;
    if failed.is_empty() {
        return Ok(HashMap::new());
    }
    let asked: Vec<Asked<'_>> = failed.iter().map(Failed::asked).collect();
    let ev = evidence(q, project, &env, &asked).await?;
    let mut out: HashMap<String, RouteReach> = HashMap::new();
    for (f, (reach, _)) in failed.iter().zip(classify_all(&failed, &ev, Utc::now())) {
        let Some(name) = route_of(f, &ev) else {
            continue;
        };
        let r = out.entry(name).or_default();
        match reach {
            Reach::Received => r.received += 1,
            Reach::NotReceived => r.not_received += 1,
            Reach::Unknown => r.unknown += 1,
        }
    }
    Ok(out)
}
