//! Where a slow first byte went (#958). The browser SDK breaks TTFB down
//! (`$wait`, `$dns`, `$connect`, `$tls`, `$server`) and says how the
//! visitor's network looked (`$network`, `$rtt`) when the browser tells.
//! Each slow TTFB measurement is counted under its largest part:
//!
//! - `$wait` is **redirects** (and service worker or HTTP cache);
//! - `$dns + $connect` is the **connection** (TLS included);
//! - `$server` (request sent to first byte: the proxy and the app) is the
//!   **server** side.
//!
//! A measurement without the parts (an older SDK) is **unknown**: never
//! guessed. No limit says that a network is slow or that the proxy is to
//! blame (D-200, D-253): the network types, the round trip and, next to the
//! median server time, the p95 of the app's own GET routes are given, and
//! the reader compares them. The keys of the parts are those of TTFB's
//! possible causes in [`crate::vitals`].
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

/// Slow measurements read at most.
pub const MAX_SAMPLES: usize = 5000;
/// The part of a measurement sent without the parts.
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

/// The largest part of one measurement: `redirects`, `connection`,
/// `server`, or [`UNKNOWN`] without the parts.
pub fn largest(s: &Sample) -> &'static str {
    let (Some(wait), Some(dns), Some(connect), Some(server)) = (s.wait, s.dns, s.connect, s.server)
    else {
        return UNKNOWN;
    };
    let setup = dns + connect;
    if server >= setup && server >= wait {
        "server"
    } else if setup >= wait {
        "connection"
    } else {
        "redirects"
    }
}

/// In plain words, for a part's key.
pub fn label(part: &str) -> &'static str {
    match part {
        "connection" => "connection setup (DNS, TCP and TLS on a cold connection)",
        "server" => "the server side (the proxy and the app)",
        "redirects" => {
            "the wait before the request (redirects, a service worker or the HTTP cache)"
        }
        _ => "unknown (sent by a browser SDK that does not break TTFB down)",
    }
}

/// In a few words, for a part's key: a table cell.
pub fn short(part: &str) -> &'static str {
    match part {
        "connection" => "connection setup",
        "server" => "server side",
        "redirects" => "redirects",
        _ => "unknown",
    }
}

/// The slow measurements one part is the largest of.
#[derive(Debug, Clone, Serialize)]
pub struct LargestPart {
    /// `connection`, `server`, `redirects` or `unknown`.
    pub part: &'static str,
    /// In plain words.
    pub label: &'static str,
    /// Share of the slow measurements, 0-1.
    pub share: f64,
    /// Slow measurements.
    pub samples: i64,
}

/// The slow measurements on one type of network.
#[derive(Debug, Clone, Serialize)]
pub struct NetworkCount {
    /// `effectiveType`, as the browser says it: `4g`, `3g`…
    pub network: String,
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
    /// Per largest part, most first (`unknown` included).
    pub parts: Vec<LargestPart>,
    /// Median parts of the slow measurements that carry them.
    pub median_ms: Option<MedianParts>,
    /// The visitors' networks, when the browser says, most first.
    pub networks: Vec<NetworkCount>,
    /// The median round trip the browser estimated, ms, when it says.
    pub median_rtt_ms: Option<f64>,
    /// The p95 of the app's GET routes over the same days, ms, when known:
    /// of the page's own route when [`TtfbBreakdown::route`] is set. Read
    /// when the server side is the largest part most often, to compare with
    /// the median server time: far below it, the time goes in front of the
    /// app.
    pub app_get_p95_ms: Option<f64>,
    /// The GET route template the server side was compared with (a
    /// page's, #971); `None`: every GET route of the app pooled.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    /// Per page (#971), most slow measurements first, at most
    /// [`pages::MAX_PAGES`]; empty inside a page's own breakdown.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<PageTtfb>,
}

impl TtfbBreakdown {
    /// The breakdown of these slow measurements, before any route check.
    pub fn of(samples: &[Sample]) -> Option<Self> {
        if samples.is_empty() {
            return None;
        }
        let mut counts: HashMap<&'static str, i64> = HashMap::new();
        for s in samples {
            *counts.entry(largest(s)).or_default() += 1;
        }
        let n = samples.len() as i64;
        let mut parts: Vec<LargestPart> = counts
            .into_iter()
            .map(|(part, k)| LargestPart {
                part,
                label: label(part),
                share: k as f64 / n as f64,
                samples: k,
            })
            .collect();
        parts.sort_by(|a, b| b.samples.cmp(&a.samples).then_with(|| a.part.cmp(b.part)));
        let timed: Vec<&Sample> = samples.iter().filter(|s| largest(s) != UNKNOWN).collect();
        let median_ms = (!timed.is_empty()).then(|| MedianParts {
            wait: median(timed.iter().filter_map(|s| s.wait).collect()),
            dns: median(timed.iter().filter_map(|s| s.dns).collect()),
            connect: median(timed.iter().filter_map(|s| s.connect).collect()),
            server: median(timed.iter().filter_map(|s| s.server).collect()),
        });
        let mut seen: HashMap<&str, i64> = HashMap::new();
        for t in samples.iter().filter_map(|s| s.network.as_deref()) {
            *seen.entry(t).or_default() += 1;
        }
        let mut networks: Vec<NetworkCount> = seen
            .into_iter()
            .map(|(network, samples)| NetworkCount {
                network: network.to_owned(),
                samples,
            })
            .collect();
        networks.sort_by(|a, b| {
            b.samples
                .cmp(&a.samples)
                .then_with(|| a.network.cmp(&b.network))
        });
        let rtt: Vec<f64> = samples.iter().filter_map(|s| s.rtt).collect();
        Some(Self {
            slow_samples: n,
            with_parts: timed.len() as i64,
            parts,
            median_ms,
            networks,
            median_rtt_ms: (!rtt.is_empty()).then(|| median(rtt)),
            app_get_p95_ms: None,
            route: None,
            pages: Vec::new(),
        })
    }

    /// The part that is the largest most often, over the measurements that
    /// carry the parts, however few ([`TtfbBreakdown::with_parts`]).
    pub fn heaviest(&self) -> Option<&LargestPart> {
        self.parts.iter().find(|p| p.part != UNKNOWN)
    }

    /// The key of [`TtfbBreakdown::heaviest`].
    pub fn leading(&self) -> Option<&'static str> {
        self.heaviest().map(|p| p.part)
    }

    /// Put next to the server time the p95 of `route` (a GET route
    /// template), or of every GET route pooled when `route` is `None`.
    pub fn compared_with(mut self, app_get_p95: Option<f64>, route: Option<String>) -> Self {
        self.app_get_p95_ms = app_get_p95;
        self.route = route;
        self
    }

    /// In words: the part that is the largest most often, the medians, the
    /// app's own routes and the networks; or that it is unknown.
    pub fn sentence(&self) -> String {
        let Some(lead) = self.heaviest() else {
            return format!(
                "Where the time of the {} slow first bytes went is unknown: they were sent by a browser SDK older than the breakdown (OpenLens 0.14). A `/c.js` install gets it with the server upgrade, an npm install with @openlens-obs/web 0.14 or later; the measurements sent since carry it.",
                self.slow_samples
            );
        };
        let mut s = format!(
            "In {} of the {} slow first bytes ({}), the largest part is {}.",
            lead.samples,
            self.slow_samples,
            crate::shares::words(lead.share),
            lead.label
        );
        if let Some(m) = &self.median_ms {
            s.push_str(&format!(
                " Median of their parts: connection setup {:.0} ms, server {:.0} ms, waiting before the request {:.0} ms.",
                m.dns + m.connect,
                m.server,
                m.wait
            ));
        }
        if let Some(p95) = self.app_get_p95_ms {
            match &self.route {
                Some(r) => s.push_str(&format!(
                    " Its route GET {r} answers in {p95:.0} ms at p95."
                )),
                None => s.push_str(&format!(
                    " The app's GET routes answer in {p95:.0} ms at p95."
                )),
            }
        }
        if !self.networks.is_empty() {
            let of: Vec<String> = self
                .networks
                .iter()
                .map(|n| format!("{} {}", n.network, n.samples))
                .collect();
            s.push_str(&format!(" Visitors' networks: {}", of.join(", ")));
            if let Some(rtt) = self.median_rtt_ms {
                s.push_str(&format!(", median round trip {rtt:.0} ms"));
            }
            s.push('.');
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
/// from the typed columns (#971): the latest [`MAX_SAMPLES`] at most.
fn samples_sql(src: &str, w7: &str, good: f64) -> String {
    format!(
        "SELECT vital_value AS v, ttfb_wait AS wait, ttfb_dns AS dns, ttfb_connect AS connect, \
         ttfb_server AS server, net_rtt AS rtt, net_type AS network, path \
         FROM {src} WHERE {w7} AND event = '$vital' AND vital_name = 'TTFB' AND vital_value > {good} \
         ORDER BY timestamp DESC, uuid LIMIT {MAX_SAMPLES}"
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
    let mut b = if server_led(&b) {
        b.compared_with(pooled, None)
    } else {
        b
    };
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
    fn each_measurement_counts_under_its_largest_part() {
        assert_eq!(
            largest(&timed(1500.0, 5.0, 300.0, 1100.0, 20.0)),
            "connection"
        );
        // The largest, however small its lead (D-253).
        assert_eq!(largest(&timed(1500.0, 5.0, 100.0, 640.0, 755.0)), "server");
        assert_eq!(
            largest(&timed(1500.0, 900.0, 10.0, 100.0, 300.0)),
            "redirects"
        );
        assert_eq!(
            largest(&Sample {
                ttfb: 1500.0,
                ..Sample::default()
            }),
            UNKNOWN,
            "never guessed"
        );
    }

    /// A 3g visitor is counted, and hides nothing: the part stays the one
    /// measured.
    #[test]
    fn the_networks_are_counted_next_to_the_parts() {
        let on = |network: &str, rtt: f64| Sample {
            network: Some(network.into()),
            rtt: Some(rtt),
            ..timed(1500.0, 5.0, 10.0, 30.0, 1400.0)
        };
        let v = [on("3g", 400.0), on("4g", 50.0), on("4g", 60.0)];
        let b = TtfbBreakdown::of(&v).unwrap();
        assert_eq!(b.leading(), Some("server"));
        let seen: Vec<(&str, i64)> = b
            .networks
            .iter()
            .map(|n| (n.network.as_str(), n.samples))
            .collect();
        assert_eq!(seen, [("4g", 2), ("3g", 1)]);
        assert_eq!(b.median_rtt_ms, Some(60.0));
        assert!(b.sentence().contains("4g 2, 3g 1"), "{}", b.sentence());
    }

    #[test]
    fn cold_connections_lead_with_their_share_and_sample() {
        let mut v: Vec<Sample> = (0..10)
            .map(|_| timed(1500.0, 5.0, 300.0, 1100.0, 20.0))
            .collect();
        v.push(timed(1500.0, 5.0, 10.0, 30.0, 1400.0));
        let b = TtfbBreakdown::of(&v).unwrap();
        let lead = b.heaviest().unwrap();
        assert_eq!((lead.part, lead.samples), ("connection", 10));
        assert!(b.parts[0].share > b.parts[1].share);
        assert!(b.sentence().contains("10 of the 11"), "{}", b.sentence());
        // One measurement is enough to say what it is made of.
        let one = TtfbBreakdown::of(&v[..1]).unwrap();
        assert_eq!((one.leading(), one.with_parts), (Some("connection"), 1));
    }

    #[test]
    fn a_slow_server_is_put_next_to_the_apps_own_routes() {
        let v: Vec<Sample> = (0..10)
            .map(|_| timed(1500.0, 5.0, 10.0, 30.0, 1400.0))
            .collect();
        let b = TtfbBreakdown::of(&v).unwrap();
        assert!(!b.sentence().contains("p95"));
        // Neither the proxy nor the app is named: both times are given.
        let fast = b.compared_with(Some(25.0), None);
        assert_eq!(fast.leading(), Some("server"));
        assert_eq!(fast.app_get_p95_ms, Some(25.0));
        let said = fast.sentence();
        assert!(
            said.contains("server 1400 ms") && said.contains("25 ms at p95"),
            "{said}"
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
        assert!(b.leading().is_none() && b.median_ms.is_none() && b.networks.is_empty());
        assert!(b.sentence().contains("unknown"));
        assert!(TtfbBreakdown::of(&[]).is_none());
    }
}
