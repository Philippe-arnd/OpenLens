//! Where a slow first byte went, per page (#971): the pages with the most
//! slow first bytes, each with its own largest parts and medians.
//! A page whose server side leads is put next to the app's route that
//! serves it: the
//! GET route template that matches its path (`/products/:id`,
//! `/products/{id}`, `/docs/*`), the most specific first. When no route
//! matches, it is put next to every GET route pooled, and
//! [`PageTtfb::pooled`] says so.

use std::collections::HashMap;

use serde::Serialize;

use super::{Sample, TtfbBreakdown};
use crate::routes::RouteStat;

/// Pages given at most, most slow first bytes first.
pub const MAX_PAGES: usize = 10;

/// Where the slow first bytes of one page went.
#[derive(Debug, Clone, Serialize)]
pub struct PageTtfb {
    /// The page's path.
    pub path: String,
    /// Its server time is next to every GET route of the app pooled: no
    /// route template matches the page.
    pub pooled: bool,
    /// The page's breakdown: its [`TtfbBreakdown::route`] is the route
    /// template matched, when one is.
    pub breakdown: TtfbBreakdown,
}

impl PageTtfb {
    /// One sentence: where the time went on this page.
    pub fn sentence(&self) -> String {
        let mut s = self.breakdown.sentence();
        if self.pooled {
            s.push_str(" No route of the app matches this page: compared with all its GET routes.");
        }
        s
    }
}

/// The breakdown of each page, most slow measurements first, at most
/// [`MAX_PAGES`].
pub(super) fn by_page(samples: &[Sample]) -> Vec<(String, TtfbBreakdown)> {
    let mut groups: HashMap<&str, Vec<Sample>> = HashMap::new();
    for s in samples {
        if let Some(p) = s.path.as_deref() {
            groups.entry(p).or_default().push(s.clone());
        }
    }
    let mut out: Vec<(String, TtfbBreakdown)> = groups
        .into_iter()
        .filter_map(|(p, v)| Some((p.to_owned(), TtfbBreakdown::of(&v)?)))
        .collect();
    out.sort_by(|a, b| {
        b.1.slow_samples
            .cmp(&a.1.slow_samples)
            .then_with(|| a.0.cmp(&b.0))
    });
    out.truncate(MAX_PAGES);
    out
}

/// A page's breakdown with, when its server side leads, the p95 of its own
/// route, else `pooled` (the p95 of every GET route).
pub(super) fn compare(
    path: String,
    page: TtfbBreakdown,
    gets: &[RouteStat],
    pooled: Option<f64>,
) -> PageTtfb {
    let (breakdown, pooled) = if page.leading() != Some("server") {
        (page, false)
    } else if let Some(r) = route_for(gets, &path) {
        (
            page.compared_with(Some(r.p95()), Some(r.route.clone())),
            false,
        )
    } else {
        (page.compared_with(pooled, None), pooled.is_some())
    };
    PageTtfb {
        path,
        pooled,
        breakdown,
    }
}

/// A segment of a route template that stands for one path segment:
/// `:id`, `{id}`, `<id>` or `[id]`.
fn param(seg: &str) -> bool {
    seg.starts_with(':')
        || (seg.starts_with('{') && seg.ends_with('}') && !seg.starts_with("{*"))
        || (seg.starts_with('<') && seg.ends_with('>'))
        || (seg.starts_with('[') && seg.ends_with(']') && !seg.starts_with("[..."))
}

/// A segment of a route template that stands for the rest of the path:
/// `*`, `**`, `{*rest}` or `[...rest]`.
fn rest(seg: &str) -> bool {
    seg == "*" || seg == "**" || seg.starts_with("{*") || seg.starts_with("[...")
}

/// Whether the route template `route` matches `path` (no query, no
/// fragment; a trailing slash does not count). `None`: no match; else
/// its specificity, higher is closer (literal segments, then length).
pub fn route_match(route: &str, path: &str) -> Option<(usize, usize)> {
    let clean = |p: &str| -> String {
        let p = p.split(['?', '#']).next().unwrap_or("");
        p.trim_end_matches('/').to_owned()
    };
    let (r, p) = (clean(route), clean(path));
    let rs: Vec<&str> = r.split('/').collect();
    let ps: Vec<&str> = p.split('/').collect();
    let mut literal = 0usize;
    for (i, seg) in rs.iter().enumerate() {
        if rest(seg) {
            return (ps.len() > i).then_some((literal, rs.len()));
        }
        let ps_i = ps.get(i)?;
        if param(seg) {
            if ps_i.is_empty() {
                return None;
            }
        } else if seg == ps_i {
            literal += 1;
        } else {
            return None;
        }
    }
    (rs.len() == ps.len()).then_some((literal, rs.len()))
}

/// The GET route that serves `path`: the most specific template that
/// matches it, ties to the one with more requests.
pub fn route_for<'a>(gets: &'a [RouteStat], path: &str) -> Option<&'a RouteStat> {
    gets.iter()
        .filter_map(|r| route_match(&r.route, path).map(|k| (k, r)))
        .max_by(|(ka, a), (kb, b)| {
            ka.cmp(kb)
                .then_with(|| a.requests.cmp(&b.requests))
                .then_with(|| b.route.cmp(&a.route))
        })
        .map(|(_, r)| r)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn get(route: &str, requests: i64) -> RouteStat {
        RouteStat {
            method: "GET".into(),
            route: route.into(),
            requests,
            ..RouteStat::default()
        }
    }

    #[test]
    fn a_page_gets_the_most_specific_route_that_serves_it() {
        let gets = [
            get("/*", 900),
            get("/products/:id", 50),
            get("/products/new", 5),
            get("/users/{id}/edit", 10),
            get("/api/tasks", 2000),
        ];
        let route = |p: &str| route_for(&gets, p).map(|r| r.route.as_str());
        assert_eq!(route("/products/new"), Some("/products/new"));
        assert_eq!(route("/products/42/"), Some("/products/:id"));
        assert_eq!(route("/users/7/edit?tab=a"), Some("/users/{id}/edit"));
        assert_eq!(route("/pricing"), Some("/*"), "the catch-all, last");
        let no_catch_all = &gets[1..];
        assert!(route_for(no_catch_all, "/pricing").is_none());
        assert!(route_for(no_catch_all, "/products").is_none());
    }

    #[test]
    fn a_page_is_compared_with_its_route_else_with_every_route_and_says_so() {
        let slow_server: Vec<Sample> = (0..10)
            .map(|_| Sample {
                ttfb: 1500.0,
                wait: Some(5.0),
                dns: Some(10.0),
                connect: Some(30.0),
                server: Some(1400.0),
                ..Sample::default()
            })
            .collect();
        let page = TtfbBreakdown::of(&slow_server).unwrap();
        // The page's own route is slow; every route pooled is fast, and
        // would have said the time goes in front of the app.
        let mut product = get("/products/:id", 50);
        product.buckets = vec![0; crate::routes::BUCKETS];
        product.buckets[11] = 50;
        product.max_ms = 1400;
        let gets = [product];
        let own = compare("/products/7".into(), page.clone(), &gets, Some(25.0));
        assert_eq!(own.breakdown.route.as_deref(), Some("/products/:id"));
        assert!(own.breakdown.app_get_p95_ms > Some(25.0));
        assert!(!own.pooled);
        let other = compare("/pricing".into(), page, &gets, Some(25.0));
        assert!(other.pooled && other.breakdown.route.is_none());
        assert_eq!(other.breakdown.app_get_p95_ms, Some(25.0));
        assert!(
            other.sentence().contains("No route"),
            "{}",
            other.sentence()
        );
    }
}
