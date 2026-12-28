//! Where a slow first byte went (#958). The browser SDK breaks TTFB down
//! (`$wait`, `$dns`, `$connect`, `$tls`, `$server`) and says how the
//! visitor's network looked (`$network`, `$rtt`) when the browser tells.
//! Each slow TTFB measurement is put down to one cause with fixed rules,
//! in this order:
//!
//! 1. the visitor's network is slow (`$network` 2g or 3g, or `$rtt` at
//!    least [`SLOW_RTT_MS`]): **network**;
//! 2. `$server` (request sent to first byte: the proxy and the app) is at
//!    least [`SERVER_SHARE`] of TTFB: **server**. When the server SDK
//!    sends route stats, a `$server` [`PROXY_RATIO`] times the p95 of the
//!    app's own GET routes or more is the **proxy** or the infrastructure
//!    in front of the app, else the app;
//! 3. `$dns + $connect` is at least [`SETUP_SHARE`] of TTFB:
//!    **connection** setup (a cold connection, DNS, TLS);
//! 4. else the largest part: `$wait` is **redirects** (and service worker
//!    or HTTP cache), the others as above.
//!
//! A measurement without the parts (an older SDK) is **unknown**: never
//! guessed. The keys are those of TTFB's causes in [`crate::vitals`].
//!
//! The same is given per page ([`pages`], #971): the pages with the most
//! slow first bytes, each with its share per cause and median parts, its
//! server side compared with the app's route that serves it (its GET
//! route template) or, when none matches, with every GET route pooled,
//! and said so. The parts are read from typed columns (`ttfb_*`,
//! `net_rtt`, `net_type`, #971 D-153), not from the text.

use std::collections::HashMap;

use openlens_query::QueryEngine;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::routes::RouteStat;
use crate::{Filters, Result};

pub mod pages;

pub use pages::PageTtfb;

/// From this share of TTFB spent between the request leaving and the
/// first byte, the server side (proxy and app) is the cause.
pub const SERVER_SHARE: f64 = 0.6;
/// From this share of TTFB spent on DNS and the connection (TLS included),
/// setting up the connection is the cause.
pub const SETUP_SHARE: f64 = 0.5;
/// A round trip this long or longer is a slow visitor network.
pub const SLOW_RTT_MS: f64 = 300.0;
/// The effective connection types of a slow visitor network.
pub const SLOW_NETWORKS: [&str; 3] = ["slow-2g", "2g", "3g"];
/// A `$server` this many times the app's GET p95 or more is time spent in
/// front of the app (proxy, load balancer), not in it.
pub const PROXY_RATIO: f64 = 4.0;
/// Slow measurements read at most.
pub const MAX_SAMPLES: usize = 5000;
/// The cause of a measurement without the parts.
pub const UNKNOWN: &str = "unknown";

/// One slow TTFB measurement and its parts, in ms.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sample {
    /// TTFB.
    pub ttfb: f64,
    /// Redirects, service worker, HTTP cache.
    pub wait: Option<f64>,
    /// DNS lookup.
    pub dns: Option<f64>,
    /// TCP and TLS.
    pub connect: Option<f64>,
    /// Request sent to first byte: proxy and app.
    pub server: Option<f64>,
    /// `effectiveType` (`4g`, `3g`, …) when the browser says.
    pub network: Option<String>,
    /// Round trip estimate when the browser says.
    pub rtt: Option<f64>,
    /// The page it was measured on.
    pub path: Option<String>,
}

impl Sample {
    fn slow_network(&self) -> bool {
        self.network
            .as_deref()
            .is_some_and(|n| SLOW_NETWORKS.contains(&n))
            || self.rtt.is_some_and(|r| r >= SLOW_RTT_MS)
    }
}

/// The cause of one measurement (the rules of the module), before the
/// server side is split into proxy and app.
pub fn classify(s: &Sample) -> &'static str {
    let (Some(wait), Some(dns), Some(connect), Some(server)) = (s.wait, s.dns, s.connect, s.server)
    else {
        return UNKNOWN;
    };
    if s.slow_network() {
        return "network";
    }
    let setup = dns + connect;
    let total = s.ttfb.max(wait + setup + server).max(1.0);
    if server / total >= SERVER_SHARE {
        "server"
    } else if setup / total >= SETUP_SHARE {
        "connection"
    } else if wait >= setup && wait >= server {
        "redirects"
    } else if setup >= server {
        "connection"
    } else {
        "server"
    }
}

/// In plain words, for a cause key.
pub fn label(cause: &str) -> &'static str {
    match cause {
        "network" => "the visitor's slow network",
        "connection" => "setting up the connection (DNS, TCP, TLS on a cold connection)",
        "server" => "the server side (the proxy and the app)",
        "proxy" => {
            "the proxy or infrastructure in front of the app (the app's own routes answer fast)"
        }
        "app" => "the app's own server work",
        "redirects" => "redirects, a service worker or the HTTP cache before the request",
        _ => "unknown (sent by a browser SDK that does not break TTFB down)",
    }
}

/// In a few words, for a cause key: a table cell.
pub fn short(cause: &str) -> &'static str {
    match cause {
        "network" => "visitor's network",
        "connection" => "connection setup",
        "server" => "server side",
        "proxy" => "proxy",
        "app" => "app",
        "redirects" => "redirects",
        _ => "unknown",
    }
}

/// Share of the slow measurements put down to one cause.
#[derive(Debug, Clone, Serialize)]
pub struct CauseShare {
    /// `network`, `connection`, `server`, `redirects` or `unknown`.
    pub cause: &'static str,
    /// In plain words.
    pub label: &'static str,
    /// Share of the slow measurements, 0-1.
    pub share: f64,
    /// Slow measurements.
    pub samples: i64,
}

/// The median of each part over the slow measurements that carry them, ms.
#[derive(Debug, Clone, Serialize)]
pub struct MedianParts {
    /// Redirects, service worker, HTTP cache.
    pub wait: f64,
    /// DNS lookup.
    pub dns: f64,
    /// TCP and TLS.
    pub connect: f64,
    /// Request sent to first byte: proxy and app.
    pub server: f64,
}

/// Where the slow first bytes of the last 7 days went.
#[derive(Debug, Clone, Serialize)]
pub struct TtfbBreakdown {
    /// TTFB measurements rated worse than good.
    pub slow_samples: i64,
    /// Those that carry the parts.
    pub with_parts: i64,
    /// Per cause, most first (`unknown` included).
    pub causes: Vec<CauseShare>,
    /// Median parts of the slow measurements that carry them.
    pub median_ms: Option<MedianParts>,
    /// When the server side leads and the server SDK sends route stats:
    /// `proxy` or `app`. `None`: no route stats to tell them apart.
    pub server_side: Option<&'static str>,
    /// The p95 of the app's GET routes over the same days, ms, when known:
    /// of the page's own route when [`TtfbBreakdown::route`] is set.
    pub app_get_p95_ms: Option<f64>,
    /// The GET route template the server side was compared with (a
    /// page's, #971); `None`: every GET route of the app pooled.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    /// Per page (#971), most slow measurements first, at most
    /// [`pages::MAX_PAGES`]; empty inside a page's own breakdown.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<PageTtfb>,
    /// The leading cause is the connection or the visitor's network: not
    /// the app's code, so no release caused it.
    pub not_the_app: bool,
}

impl TtfbBreakdown {
    /// The breakdown of these slow measurements, before any route check.
    pub fn of(samples: &[Sample]) -> Option<Self> {
        if samples.is_empty() {
            return None;
        }
        let mut counts: HashMap<&'static str, i64> = HashMap::new();
        for s in samples {
            *counts.entry(classify(s)).or_default() += 1;
        }
        let n = samples.len() as i64;
        let mut causes: Vec<CauseShare> = counts
            .into_iter()
            .map(|(cause, k)| CauseShare {
                cause,
                label: label(cause),
                share: k as f64 / n as f64,
                samples: k,
            })
            .collect();
        causes.sort_by(|a, b| b.samples.cmp(&a.samples).then_with(|| a.cause.cmp(b.cause)));
        let timed: Vec<&Sample> = samples.iter().filter(|s| classify(s) != UNKNOWN).collect();
        let median_ms = (!timed.is_empty()).then(|| MedianParts {
            wait: median(timed.iter().filter_map(|s| s.wait).collect()),
            dns: median(timed.iter().filter_map(|s| s.dns).collect()),
            connect: median(timed.iter().filter_map(|s| s.connect).collect()),
            server: median(timed.iter().filter_map(|s| s.server).collect()),
        });
        let mut out = Self {
            slow_samples: n,
            with_parts: timed.len() as i64,
            causes,
            median_ms,
            server_side: None,
            app_get_p95_ms: None,
            route: None,
            pages: Vec::new(),
            not_the_app: false,
        };
        out.not_the_app = matches!(out.leading(), Some("connection" | "network"));
        Some(out)
    }

    /// The cause of most slow measurements, once enough of them carry the
    /// parts to say ([`crate::insights::MIN_GROUP`]).
    pub fn leading(&self) -> Option<&'static str> {
        if self.with_parts < crate::insights::MIN_GROUP {
            return None;
        }
        self.causes
            .iter()
            .find(|c| c.cause != UNKNOWN)
            .map(|c| c.cause)
    }

    /// The key of the leading cause in TTFB's causes: the server side
    /// split into `proxy` when the route stats say so.
    pub fn cause_key(&self) -> Option<&'static str> {
        match (self.leading()?, self.server_side) {
            ("server", Some("proxy")) => Some("proxy"),
            (c, _) => Some(c),
        }
    }

    /// The leading cause, the server side split into `proxy` or `app`
    /// when the route stats say which: what a page's cell shows.
    pub fn side(&self) -> Option<&'static str> {
        match (self.leading()?, self.server_side) {
            ("server", Some(side)) => Some(side),
            (c, _) => Some(c),
        }
    }

    /// Split the server side with the p95 of the app's GET routes.
    pub fn with_routes(self, app_get_p95: Option<f64>) -> Self {
        self.compared_with(app_get_p95, None)
    }

    /// Split the server side with the p95 of `route` (a GET route
    /// template), or of every GET route pooled when `route` is `None`.
    pub fn compared_with(mut self, app_get_p95: Option<f64>, route: Option<String>) -> Self {
        self.app_get_p95_ms = app_get_p95;
        self.route = route;
        if let (Some("server"), Some(p95), Some(m)) =
            (self.leading(), app_get_p95, self.median_ms.as_ref())
        {
            self.server_side = Some(if m.server >= PROXY_RATIO * p95.max(1.0) {
                "proxy"
            } else {
                "app"
            });
        }
        self
    }

    /// One sentence: where the time went, or that it is unknown.
    pub fn sentence(&self) -> String {
        let Some(lead) = self.leading() else {
            return if self.with_parts == 0 {
                format!(
                    "Where the time of the {} slow first bytes went is unknown: they were sent by a browser SDK older than the breakdown (OpenLens 0.14). A `/c.js` install gets it with the server upgrade, an npm install with @openlens-obs/web 0.14 or later; the measurements sent since carry it.",
                    self.slow_samples
                )
            } else {
                format!(
                    "Too few slow first bytes carry the breakdown to say where the time went ({} of {}).",
                    self.with_parts, self.slow_samples
                )
            };
        };
        let share = self
            .causes
            .iter()
            .find(|c| c.cause == lead)
            .map_or(0.0, |c| c.share);
        let who = match (lead, self.server_side) {
            ("server", Some(side)) => label(side),
            _ => label(lead),
        };
        let mut s = format!(
            "{} of the slow first bytes: {who}.",
            crate::shares::words(share)
        );
        if let Some(m) = &self.median_ms {
            s.push_str(&format!(
                " Median of their parts: connection setup {:.0} ms, server {:.0} ms, waiting before the request {:.0} ms.",
                m.dns + m.connect,
                m.server,
                m.wait
            ));
        }
        if let (Some(p95), Some(_)) = (self.app_get_p95_ms, self.server_side) {
            match &self.route {
                Some(r) => s.push_str(&format!(
                    " Its route GET {r} answers in {p95:.0} ms at p95."
                )),
                None => s.push_str(&format!(
                    " The app's GET routes answer in {p95:.0} ms at p95."
                )),
            }
        }
        if self.not_the_app {
            s.push_str(" This is not the app's code: no release caused it.");
        }
        s
    }
}

fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// The slow TTFB measurements of the last 7 days, their parts and page,
/// from the typed columns (#971), [`MAX_SAMPLES`] at most.
fn samples_sql(src: &str, w7: &str, good: f64) -> String {
    format!(
        "SELECT vital_value AS v, ttfb_wait AS wait, ttfb_dns AS dns, ttfb_connect AS connect, \
         ttfb_server AS server, net_rtt AS rtt, net_type AS network, path \
         FROM {src} WHERE {w7} AND event = '$vital' AND vital_name = 'TTFB' AND vital_value > {good} \
         LIMIT {MAX_SAMPLES}"
    )
}

fn part(r: &Map<String, Value>, k: &str) -> Option<f64> {
    r.get(k)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite() && *v >= 0.0)
}

/// The app's GET routes over the last 7 days in `environment`, from the
/// server SDK's route stats ([`crate::routes::MAX_ROUTES`] at most); empty
/// without any.
async fn get_routes(q: &QueryEngine, project: &str, environment: &str) -> Vec<RouteStat> {
    use crate::routes::{row_stat, stats_sql};
    let mut params = openlens_sqlgen::Params::new();
    let Ok(env) = params.set("env", environment) else {
        return Vec::new();
    };
    let since = (chrono::Utc::now() - chrono::Duration::days(7)).format("%Y-%m-%d");
    let w = format!(
        "date >= '{since}' AND timestamp >= now() - INTERVAL '7 days' AND environment = {env}"
    );
    let sql = stats_sql(&w, None, crate::routes::MAX_ROUTES);
    let Ok(r) = q.with_params(&params).sql(project, &sql).await else {
        return Vec::new();
    };
    let none = HashMap::new();
    r.rows
        .iter()
        .filter_map(|r| row_stat(r, &none))
        .filter(|s| s.method == "GET" && s.requests > 0)
        .collect()
}

/// The p95 of every GET route pooled (their histograms merged), ms;
/// `None` without any.
fn pooled_p95(gets: &[RouteStat]) -> Option<f64> {
    let mut all = RouteStat {
        method: "GET".into(),
        route: "*".into(),
        buckets: vec![0; crate::routes::BUCKETS],
        ..RouteStat::default()
    };
    for s in gets {
        all.merge(s);
    }
    (all.requests > 0).then(|| all.p95())
}

/// Where the slow first bytes of the last 7 days went, over a source
/// already filtered by `f`'s parameters; `None` without a slow one.
pub(crate) async fn breakdown(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
) -> Result<Option<TtfbBreakdown>> {
    let good = crate::vitals_guide("TTFB").map_or(800.0, |g| g.good);
    let rows = q
        .sql(project, &samples_sql(src, &f.clause(7)?, good))
        .await?
        .rows;
    let samples: Vec<Sample> = rows
        .iter()
        .filter_map(|r| {
            Some(Sample {
                ttfb: part(r, "v")?,
                wait: part(r, "wait"),
                dns: part(r, "dns"),
                connect: part(r, "connect"),
                server: part(r, "server"),
                rtt: part(r, "rtt"),
                network: r.get("network").and_then(Value::as_str).map(str::to_owned),
                path: r.get("path").and_then(Value::as_str).map(str::to_owned),
            })
        })
        .collect();
    let Some(b) = TtfbBreakdown::of(&samples) else {
        return Ok(None);
    };
    let by_page = pages::by_page(&samples);
    // Only a server-led breakdown, of the project or of a page, is worth
    // the route stats' read.
    let server_led = |b: &TtfbBreakdown| b.leading() == Some("server");
    let gets = if server_led(&b) || by_page.iter().any(|(_, p)| server_led(p)) {
        get_routes(q, project, &f.environment).await
    } else {
        Vec::new()
    };
    let pooled = pooled_p95(&gets);
    let mut b = b.with_routes(pooled);
    b.pages = by_page
        .into_iter()
        .map(|(path, page)| pages::compare(path, page, &gets, pooled))
        .collect();
    Ok(Some(b))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn timed(ttfb: f64, wait: f64, dns: f64, connect: f64, server: f64) -> Sample {
        Sample {
            ttfb,
            wait: Some(wait),
            dns: Some(dns),
            connect: Some(connect),
            server: Some(server),
            ..Sample::default()
        }
    }

    #[test]
    fn each_part_points_to_its_cause() {
        assert_eq!(
            classify(&timed(1500.0, 5.0, 300.0, 1100.0, 20.0)),
            "connection"
        );
        assert_eq!(classify(&timed(1500.0, 5.0, 10.0, 30.0, 1400.0)), "server");
        assert_eq!(
            classify(&timed(1500.0, 900.0, 10.0, 100.0, 300.0)),
            "redirects"
        );
        let mut slow = timed(1500.0, 5.0, 10.0, 30.0, 1400.0);
        slow.network = Some("3g".into());
        assert_eq!(
            classify(&slow),
            "network",
            "a slow network explains the rest"
        );
        assert_eq!(
            classify(&Sample {
                ttfb: 1500.0,
                ..Sample::default()
            }),
            UNKNOWN,
            "never guessed"
        );
    }

    #[test]
    fn cold_connections_are_not_the_app() {
        let mut v: Vec<Sample> = (0..10)
            .map(|_| timed(1500.0, 5.0, 300.0, 1100.0, 20.0))
            .collect();
        v.push(timed(1500.0, 5.0, 10.0, 30.0, 1400.0));
        let b = TtfbBreakdown::of(&v).unwrap().with_routes(None);
        assert_eq!(b.cause_key(), Some("connection"));
        assert!(b.not_the_app);
        assert!(b.causes[0].share > b.causes[1].share);
        assert!(b.sentence().contains("not the app"), "{}", b.sentence());
    }

    #[test]
    fn a_slow_server_is_split_by_the_routes_when_they_are_known() {
        let v: Vec<Sample> = (0..10)
            .map(|_| timed(1500.0, 5.0, 10.0, 30.0, 1400.0))
            .collect();
        let b = TtfbBreakdown::of(&v).unwrap();
        assert!(!b.not_the_app);
        assert_eq!(b.clone().with_routes(None).cause_key(), Some("server"));
        assert_eq!(b.clone().with_routes(Some(25.0)).cause_key(), Some("proxy"));
        let app = b.with_routes(Some(1300.0));
        assert_eq!(
            (app.cause_key(), app.server_side),
            (Some("server"), Some("app"))
        );
    }

    #[test]
    fn without_parts_the_cause_is_unknown() {
        let v: Vec<Sample> = (0..10)
            .map(|_| Sample {
                ttfb: 2000.0,
                ..Sample::default()
            })
            .collect();
        let b = TtfbBreakdown::of(&v).unwrap();
        assert!(b.leading().is_none() && b.median_ms.is_none() && !b.not_the_app);
        assert!(b.sentence().contains("unknown"));
        assert!(TtfbBreakdown::of(&[]).is_none());
    }
}
