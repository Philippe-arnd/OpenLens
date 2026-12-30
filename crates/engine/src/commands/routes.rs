//! Server routes as a command (#594, D-083): requests, 5xx share and
//! durations per route over a period, from the server SDKs' route stats,
//! each route with its p95 over the last ten days and how it moved since
//! the release before (#622), and its exemplars: the slowest request of
//! the period and the first answered 5xx, with their session (#607), and
//! the browser's failed requests on it by whether the server ever saw
//! them (#959, [`crate::reach`]). The rules are in [`crate::routes`].

use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};
use crate::routes::{self, BUCKETS, Change, MAX_DAYS, P95Range, RouteStat};

/// The input of `routes.list`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListInput {
    /// Project id.
    pub project: String,
    /// Environment (production when absent).
    #[serde(default)]
    pub environment: Option<String>,
    /// Days of the period, 1 to 90 (7 when absent).
    #[serde(default)]
    pub days: Option<i64>,
}

/// One route, as listed.
#[derive(Debug, Clone, Serialize)]
pub struct Route {
    /// The route's numbers.
    #[serde(flatten)]
    pub stat: RouteStat,
    /// Share of requests answered 5xx.
    pub error_rate: f64,
    /// Median duration, ms (upper bound of its histogram bucket).
    pub p50_ms: f64,
    /// 95th percentile, ms (upper bound of its histogram bucket).
    pub p95_ms: f64,
    /// The 95% range of `p95_ms` (#1386): `high_ms` is null when nothing
    /// bounds it above. Null without a request.
    pub p95_range: Option<P95Range>,
    /// p95 on each of `trend_days`, ms (`None` without requests that day),
    /// each from that day's merged histograms.
    pub trend_p95_ms: Vec<Option<f64>>,
    /// `release` next to `previous_release`, when both answered it.
    pub change: Option<Change>,
    /// The browser's failed requests with a trace id whose path matches
    /// this route, by whether the server saw them (#959, D-157); absent
    /// when there are none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser_failed: Option<crate::reach::read::RouteReach>,
}

/// The routes of one environment.
#[derive(Debug, Clone, Serialize)]
pub struct Routes {
    /// Environment read.
    pub environment: String,
    /// Days read.
    pub days: i64,
    /// Key actions first, then most requests. A key action declared
    /// in the feature map without a request is listed with zeros.
    pub routes: Vec<Route>,
    /// Requests over the period, every route.
    pub requests: i64,
    /// Of those, answered 5xx.
    pub errors: i64,
    /// The latest release with route stats.
    pub release: Option<String>,
    /// The release before it.
    pub previous_release: Option<String>,
    /// The days of `trend_p95_ms` (UTC, oldest first, today last).
    pub trend_days: Vec<String>,
    /// Why the list is empty, when it is.
    pub note: Option<String>,
}

/// The order of [`Routes::routes`]: key actions first, then most requests.
pub fn sort(list: &mut [Route]) {
    list.sort_by_key(|r| (r.stat.key_of.is_none(), std::cmp::Reverse(r.stat.requests)));
}

/// `routes.list`: the project's server routes.
pub struct List;

impl Command for List {
    const NAME: &'static str = "routes.list";
    const ACCESS: Access = Access::Read;
    type Input = ListInput;
    type Output = Routes;

    async fn run<H: Host>(host: &H, _: &Caller, input: ListInput) -> Result<Routes, Error> {
        let days = input.days.unwrap_or(7);
        if !(1..=MAX_DAYS).contains(&days) {
            return Err(Error::Invalid(format!(
                "days must be between 1 and {MAX_DAYS}"
            )));
        }
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let environment = input
            .environment
            .as_deref()
            .map(str::trim)
            .filter(|e| !e.is_empty())
            .unwrap_or(crate::releases::PRODUCTION)
            .to_owned();
        let map = host.feature_map(&p.id).await;
        let map = map.as_ref().map(|(m, _)| m);
        let trend_days = routes::trend_days(chrono::Utc::now());
        let q = host.query();
        let (list, trend, pair, reach) = futures::join!(
            routes::list(q, &p.id, &environment, days, map),
            routes::trend(q, &p.id, &environment, &trend_days),
            routes::latest_releases(q, &p.id, &environment, map),
            crate::reach::read::per_route(q, &p.id, &environment, days),
        );
        // Whether the server saw the browser's failures: unknown (absent)
        // when it cannot be read, never the routes without their numbers.
        let reach = reach.unwrap_or_default();
        let failed = |e: crate::EngineError| match e {
            crate::EngineError::InvalidFilter(_) => Error::Invalid(e.to_string()),
            _ => Error::Unavailable(e.to_string()),
        };
        let mut list = list.map_err(failed)?;
        let trend = trend.map_err(failed)?;
        let pair = pair.map_err(failed)?;
        let note = list.is_empty().then(|| {
            "No server route stats yet: add the Node SDK's middleware (`@openlens-obs/node`, see sdk/SERVER.md)."
                .to_owned()
        });
        // Declared key actions without a request still show, as zeros.
        if !list.is_empty() {
            // A shared route without a request keeps map order (#999):
            // ranking its features would cost a uses query for nothing.
            let mut declared: Vec<(String, Vec<String>)> =
                routes::key_actions(map).into_iter().collect();
            declared.sort();
            for (name, features) in declared {
                let Some((method, route)) = name.split_once(' ') else {
                    continue;
                };
                if list.iter().any(|s| s.name() == name) || list.len() >= routes::MAX_ROUTES {
                    continue;
                }
                let mut features = features.into_iter();
                list.push(RouteStat {
                    method: method.to_owned(),
                    route: route.to_owned(),
                    buckets: vec![0; BUCKETS],
                    key_of: features.next(),
                    shared_with: features.collect(),
                    ..RouteStat::default()
                });
            }
        }
        let (release, previous_release, changes) = match pair {
            Some(pair) => {
                let changes = pair
                    .previous
                    .as_ref()
                    .map(|(_, before)| routes::changes(&pair.current_routes, before))
                    .unwrap_or_default();
                (Some(pair.current), pair.previous.map(|(p, _)| p), changes)
            }
            None => (None, None, std::collections::HashMap::new()),
        };
        let mut out: Vec<Route> = list
            .into_iter()
            .map(|stat| {
                let name = stat.name();
                Route {
                    error_rate: stat.error_rate(),
                    p50_ms: stat.p50(),
                    p95_ms: stat.p95(),
                    p95_range: stat.p95_range(),
                    trend_p95_ms: trend
                        .get(&name)
                        .cloned()
                        .unwrap_or_else(|| vec![None; trend_days.len()]),
                    change: changes.get(&name).cloned(),
                    browser_failed: reach.get(&name).cloned(),
                    stat,
                }
            })
            .collect();
        sort(&mut out);
        // Which exemplars' sessions were recorded (#629): their replay opens.
        for r in &mut out {
            for e in [&mut r.stat.slowest, &mut r.stat.first_5xx]
                .into_iter()
                .flatten()
            {
                e.mark_replay(host.data_dir(), &p.id);
            }
        }
        Ok(Routes {
            environment,
            days,
            requests: out.iter().map(|r| r.stat.requests).sum(),
            errors: out.iter().map(|r| r.stat.errors).sum(),
            release,
            previous_release,
            trend_days,
            routes: out,
            note,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_actions_come_first_then_the_most_requested() {
        let route = |name: &str, requests: i64, key: bool| Route {
            stat: RouteStat {
                method: "GET".into(),
                route: name.into(),
                requests,
                buckets: vec![0; BUCKETS],
                key_of: key.then(|| "export".to_owned()),
                ..RouteStat::default()
            },
            error_rate: 0.0,
            p50_ms: 0.0,
            p95_ms: 0.0,
            p95_range: None,
            trend_p95_ms: Vec::new(),
            browser_failed: None,
            change: None,
        };
        let mut list = vec![
            route("/quiet", 100, false),
            route("/busy", 9_000, false),
            route("/key-quiet", 0, true),
            route("/key-busy", 50, true),
        ];
        sort(&mut list);
        let order: Vec<&str> = list.iter().map(|r| r.stat.route.as_str()).collect();
        assert_eq!(order, ["/key-busy", "/key-quiet", "/busy", "/quiet"]);
    }
}
