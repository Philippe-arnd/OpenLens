//! The backend of a release's comparison, ready to show (#623, #1145): its
//! **Backend** group (routes, new server error groups, restarts, outgoing
//! dependencies) and the **routes**, each with its numbers before and now,
//! its top server error and the browser sessions that made the request
//! (#593 C, #624). Key actions come first, then the most requested:
//! nothing here says which one got worse.
//!
//! Everything but the errors and sessions comes from the comparison itself
//! ([`crate::verdict::Report`]): the group adds no query, and a release
//! without server stats has no Backend group (#594 A). The errors and
//! sessions are one query of the release's server errors and one of their
//! linked sessions.

use std::collections::HashMap;

use openlens_query::QueryEngine;
use serde::Serialize;

use crate::board_verdict::{Layer, Row, points};
use crate::findings::Finding;
use crate::routes::{Exemplar, RouteStat};
use crate::verdict::{Check, Report, difference};
use crate::{EngineError, Result, int, text};

/// Routes the table shows at most.
pub const MAX_ROUTES: usize = 8;
/// Routes the group shows at most, each with its 5xx share and its p95.
const GROUP_ROUTES: usize = 4;
/// New server errors the group shows at most.
const MAX_NEW_ERRORS: usize = 3;
/// Outgoing dependencies the group shows at most.
const MAX_HOSTS: usize = 3;
/// Browser sessions shown per route at most.
pub const MAX_SESSIONS: usize = 3;

/// A route check's kind (`5xx`, `p95`) and route name.
fn route_of(c: &Check) -> Option<(&str, &str)> {
    if c.kind != "route" {
        return None;
    }
    c.key.split_once(':')
}

fn stat<'a>(list: &'a [RouteStat], name: &str) -> Option<&'a RouteStat> {
    list.iter().find(|s| s.name() == name)
}

/// The routes compared, in the comparison's order: key actions first, then
/// most requests.
fn names(r: &Report) -> Vec<&str> {
    let mut names: Vec<&str> = Vec::new();
    for (_, n) in r.checks.iter().filter_map(route_of) {
        if !names.contains(&n) {
            names.push(n);
        }
    }
    names
}

/// The Backend group of a comparison; none when the release sent no server
/// stats, no runtime stats, has no new server error and called no
/// dependency.
#[must_use]
pub fn backend_layer(r: &Report) -> Option<Layer> {
    let names = names(r);
    let mut rows = Vec::new();
    for name in names.iter().take(GROUP_ROUTES) {
        let key = stat(&r.current.routes, name).is_some_and(|s| s.key_of.is_some());
        for c in &r.checks {
            if let Some((kind, n)) = route_of(c)
                && n == *name
            {
                rows.push(Row {
                    key,
                    ..Row::of(format!("{name} {kind}"), c)
                });
            }
        }
    }
    let new_errors: Vec<&Check> = r
        .checks
        .iter()
        .filter(|c| crate::board_verdict::server_error(r, c))
        .collect();
    for c in new_errors.iter().take(MAX_NEW_ERRORS) {
        let sample = r
            .current
            .new_errors
            .iter()
            .find(|e| e.fingerprint == c.key)
            .map(|e| e.sample.chars().take(60).collect::<String>())
            .unwrap_or_default();
        rows.push(Row::of(format!("New server error: {sample}"), c));
    }
    // Restarts per day (#610, #631).
    if let Some(c) = r.checks.iter().find(|c| c.kind == "runtime") {
        rows.push(Row::of(c.label.clone(), c));
    }
    // Outgoing dependencies (#630).
    for d in r.dependencies.iter().take(MAX_HOSTS) {
        let sample = Some(format!("{} → {}", d.previous_calls, d.calls));
        let share = crate::shares::words;
        rows.push(Row {
            label: format!("{} failed calls", d.host),
            from: Some(share(d.previous_error_rate)),
            to: share(d.error_rate),
            interval: d.interval.map(points),
            sample: sample.clone(),
            key: false,
        });
        rows.push(Row {
            label: format!("{} p95", d.host),
            from: Some(format!("{:.0} ms", d.previous_p95_ms)),
            to: format!("{:.0} ms", d.p95_ms),
            sample,
            ..Row::default()
        });
    }
    let more = names.len().saturating_sub(GROUP_ROUTES)
        + new_errors.len().saturating_sub(MAX_NEW_ERRORS)
        + r.dependencies.len().saturating_sub(MAX_HOSTS);
    (!rows.is_empty()).then_some(Layer {
        name: "Backend",
        rows,
        more,
    })
}

/// The top server error of a route on the release.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TopError {
    /// Its group (as on the Errors page).
    pub fingerprint: String,
    /// One real message.
    pub sample: String,
    /// Distinct users of the browser sessions it reached (the `$server`
    /// pseudo user is none).
    pub users: i64,
    /// Occurrences on the release.
    pub count: i64,
}

/// A browser session that made a request to the route: an exemplar's
/// session (#607) or a session linked to its server error (#624). Never
/// its user.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RouteSession {
    /// The browser's session id.
    pub session: String,
    /// When (UTC): where its replay opens.
    pub at: String,
    /// A recording of it exists.
    pub replay: bool,
}

/// A route of the release, next to what it was before.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ComparedRoute {
    /// `GET`, `POST`…
    pub method: String,
    /// Route template.
    pub route: String,
    /// The feature whose key action it is (the most used, when several
    /// claim it).
    pub key_of: Option<String>,
    /// The other features that claim it (#999).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shared_with: Vec<String>,
    /// Requests on the release.
    pub requests: i64,
    /// Requests before.
    pub previous_requests: Option<i64>,
    /// Share answered 5xx.
    pub error_rate: f64,
    /// Before.
    pub previous_error_rate: Option<f64>,
    /// The interval of the difference between the two shares, valid at
    /// every look (D-243).
    pub interval: Option<(f64, f64)>,
    /// p95, ms.
    pub p95_ms: f64,
    /// Before.
    pub previous_p95_ms: Option<f64>,
    /// Its most frequent server error on the release, by users.
    pub top_error: Option<TopError>,
    /// Browser sessions that made the request, latest first, at most
    /// [`MAX_SESSIONS`].
    pub sessions: Vec<RouteSession>,
    /// Its slowest request on the release (#607), its replay marked
    /// (#629). Never the user.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slowest: Option<Exemplar>,
}

impl ComparedRoute {
    /// Every feature whose key action it is, in words (`complete-task,
    /// move-task`); none when it is no key action (#999).
    #[must_use]
    pub fn key_names(&self) -> Option<String> {
        let first = self.key_of.as_ref()?;
        Some(
            std::iter::once(first)
                .chain(&self.shared_with)
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", "),
        )
    }
}

/// The routes of the release, key actions first, then the most requested,
/// at most [`MAX_ROUTES`], without their errors and sessions yet.
#[must_use]
pub fn routes(r: &Report) -> Vec<ComparedRoute> {
    let previous = r.previous.as_ref().map(|p| p.routes.as_slice());
    names(r)
        .into_iter()
        .take(MAX_ROUTES)
        .filter_map(|name| {
            let s = stat(&r.current.routes, name)?;
            let p = previous
                .and_then(|l| stat(l, name))
                .filter(|p| p.requests > 0);
            // The exemplars' sessions first: they made the request.
            let sessions = [&s.first_5xx, &s.slowest]
                .into_iter()
                .flatten()
                .filter_map(|e| {
                    Some(RouteSession {
                        session: e.session_id.clone()?,
                        at: e.time.clone(),
                        replay: false,
                    })
                })
                .collect();
            Some(ComparedRoute {
                method: s.method.clone(),
                route: s.route.clone(),
                key_of: s.key_of.clone(),
                shared_with: s.shared_with.clone(),
                requests: s.requests,
                previous_requests: p.map(|p| p.requests),
                error_rate: s.error_rate(),
                previous_error_rate: p.map(RouteStat::error_rate),
                interval: p
                    .and_then(|p| difference((s.errors, s.requests), (p.errors, p.requests)))
                    .map(|d| d.0),
                p95_ms: s.p95(),
                previous_p95_ms: p.map(RouteStat::p95),
                top_error: None,
                sessions,
                slowest: s.slowest.clone(),
            })
        })
        .collect()
}

/// The newest release compared with the days before it, by layer, with its
/// routes (the Releases page, #623).
#[derive(Debug, Clone, Serialize)]
pub struct LatestCompared {
    /// The release.
    pub release: String,
    /// Its environment.
    pub environment: String,
    /// What it is compared with.
    pub previous_release: Option<String>,
    /// What the owner or their agent concluded on it (#1144).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finding: Option<Finding>,
    /// Its measures by layer (Browser, Backend, Features).
    pub layers: Vec<Layer>,
    /// The release sent server route stats.
    pub backend: bool,
    /// Its routes, key actions first.
    pub routes: Vec<ComparedRoute>,
    /// Runtime health next to the release before (#610, #631): none when
    /// the release sent no runtime stats.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runtime: Option<crate::runtime::RuntimeShown>,
    /// Why the routes' errors and sessions are missing, when they could
    /// not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Per route name: its top server error and its linked sessions.
type RouteErrors = HashMap<String, (Option<TopError>, Vec<RouteSession>)>;

/// [`route_errors`], kept as long as the comparison it is shown with, and so
/// is why they could not be read (D-481): the page that asked may be gone.
async fn route_errors_kept(
    q: &QueryEngine,
    project: &str,
    environment: &str,
    release: &str,
) -> std::result::Result<RouteErrors, String> {
    let key = format!("{environment:?} {release:?}");
    let read = async {
        let read = route_errors(q, project, environment, release).await;
        Ok::<_, std::convert::Infallible>(read.map_err(|e| e.to_string()))
    };
    let keep = |_| crate::verdict_read::LATEST_FOR;
    let kept = q.kept();
    match kept
        .get(project, "route errors", key, keep, Box::pin(read))
        .await
    {
        Ok(read) => read.value,
        Err(never) => match never {},
    }
}

/// The server errors of `release` in `environment` per route (their
/// `http.route` and `http.request.method`), with the browser sessions
/// linked to them as on the Errors page (#624), over the releases'
/// window. Bounded: 500 (route, group) pairs, the latest sessions of each
/// route.
async fn route_errors(
    q: &QueryEngine,
    project: &str,
    environment: &str,
    release: &str,
) -> Result<RouteErrors> {
    let mut params = openlens_sqlgen::Params::new();
    let env = params
        .set("env", environment)
        .map_err(|_| EngineError::InvalidFilter("environment"))?;
    let rel = params
        .set("rel", release)
        .map_err(|_| EngineError::InvalidFilter("release"))?;
    let since = (chrono::Utc::now() - chrono::Duration::days(crate::releases::WINDOW_DAYS))
        .format("%Y-%m-%d");
    let browser = format!("date >= '{since}' AND environment = {env}");
    let w = format!("{browser} AND release = {rel}");
    let method = crate::routes::attr_sql("http\\.request\\.method", "\"([A-Z]{1,10})\"");
    let route = crate::routes::attr_sql("http\\.route", "\"((?:[^\"\\\\]|\\\\.){1,300})\"");
    let base = format!(
        "WITH e AS (SELECT nullif(distinct_id, '{server}') AS uid, \
           on_day(nullif(distinct_id, '{server}'), timestamp) AS who, session_id, timestamp, \
           error_message AS msg, error_source AS source, {srv} AS srv, {trace} AS trace, \
           {method} AS m, {route} AS r, {occ} AS occ FROM events WHERE {w} AND event = '$error'), \
         g AS (SELECT *, {fp} AS efp, concat(m, ' ', r) AS fp FROM e \
           WHERE srv = 1 AND m IS NOT NULL AND r IS NOT NULL)",
        server = crate::errors::SERVER_ID,
        srv = crate::errors::SERVER_ERROR,
        trace = crate::errors::TRACE_ID,
        fp = crate::errors::FINGERPRINT,
        occ = crate::OCCURRENCES,
    );
    let top_sql = format!(
        "{base} SELECT fp, efp, min(msg) AS sample, sum(occ) AS n, {users} AS users \
         FROM g GROUP BY fp, efp ORDER BY users DESC, n DESC LIMIT 500",
        users = crate::population::all_per_day_between(
            "count(DISTINCT who)",
            "min(timestamp)",
            "max(timestamp)"
        ),
    );
    let linked_sql = crate::errors::linked_sql(&base, "events", &browser);
    let qp = q.with_params(&params);
    let (top, linked) = futures::join!(qp.sql(project, &top_sql), qp.sql(project, &linked_sql));
    let mut out: RouteErrors = HashMap::new();
    for x in &top?.rows {
        let Some(fp) = text(x, "fp") else { continue };
        let e = out.entry(fp).or_default();
        if e.0.is_none() {
            e.0 = Some(TopError {
                fingerprint: text(x, "efp").unwrap_or_default(),
                sample: text(x, "sample").unwrap_or_else(|| "(no message)".into()),
                users: int(x, "users"),
                count: int(x, "n"),
            });
        }
    }
    for x in &linked?.rows {
        let (Some(fp), Some(session)) = (text(x, "fp"), text(x, "sid")) else {
            continue;
        };
        let e = out.entry(fp).or_default();
        if e.1.len() < MAX_SESSIONS {
            e.1.push(RouteSession {
                session,
                at: text(x, "seen").unwrap_or_default(),
                replay: false,
            });
        }
    }
    Ok(out)
}

/// [`LatestCompared`] of the report `r` of `environment`: its sessions
/// marked when a recording of them is kept under `data_dir`.
pub async fn latest(
    q: &QueryEngine,
    data_dir: &std::path::Path,
    project: &str,
    environment: &str,
    r: &Report,
) -> LatestCompared {
    let mut routes = routes(r);
    let mut note = None;
    if !routes.is_empty() {
        match route_errors_kept(q, project, environment, &r.release).await {
            Ok(found) => {
                for w in &mut routes {
                    if let Some((top, linked)) = found.get(&format!("{} {}", w.method, w.route)) {
                        w.top_error.clone_from(top);
                        for s in linked {
                            if !w.sessions.iter().any(|x| x.session == s.session) {
                                w.sessions.push(s.clone());
                            }
                        }
                    }
                }
            }
            Err(e) => {
                note = Some(format!(
                    "The server errors and sessions behind these routes could not be read now: {e}"
                ));
            }
        }
        for w in &mut routes {
            w.sessions.truncate(MAX_SESSIONS);
            for s in &mut w.sessions {
                s.replay = openlens_replay::exists(data_dir, project, &s.session);
            }
            if let Some(e) = &mut w.slowest {
                e.mark_replay(data_dir, project);
            }
        }
    }
    LatestCompared {
        release: r.release.clone(),
        environment: environment.to_owned(),
        previous_release: r.previous_release.clone(),
        finding: r.finding.clone(),
        layers: crate::board_verdict::layers(r),
        backend: !r.current.routes.is_empty(),
        routes,
        runtime: r.runtime.clone(),
        note,
    }
}

#[cfg(test)]
mod tests;
