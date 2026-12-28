//! What OpenLens sees of the app (#1099, D-241): of the pages the server
//! served, the share a browser reported.
//!
//! A blocked script, a refused consent or a browser without scripts leaves
//! no page view, so a hole in the numbers reads as a drop. The server SDK
//! counts every page it serves, whoever asks for it. Both sides are
//! already stored, and neither names anyone:
//!
//! - **served**: the requests of `$request_stats` for a GET route answered
//!   2xx or 304;
//! - **reported**: the `$pageview` of a page load, the first view of a
//!   document (the only one that carries the screen width, `$sw`). A view
//!   made by in-app navigation asks the server for nothing and is left out.
//!
//! A route counts as a page once a page load matched it
//! ([`crate::ttfb::pages::route_for`]), in the period or in the one before,
//! so an API route is never read as an unseen page. A page's loads are
//! held to what the server served: loads answered by a cache in front of
//! the server cannot raise the share.
//!
//! With it, two shares read from the stored events: the page views sent by
//! an SDK older than this server, and the sessions that sent their vitals,
//! scrolls and form fields (D-107).
//!
//! It is a measure with its range and its change. No other number is
//! corrected by it, and nothing is judged (D-200).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{DateTime, Utc};
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::ranges::{Range, change};
use crate::routes::{RouteStat, attr_sql};
use crate::ttfb::pages::route_for;
use crate::{Filters, Result, SAMPLE_WEIGHT, Span, before, int, text};

/// Pages listed, the most served first.
pub const MAX_PAGES: usize = 20;
/// GET routes matched with the page loads, the most requested first.
const MAX_GETS: usize = 200;
/// Rows read per side (a day and a route, or a day and an address).
const MAX_ROWS: usize = 10_000;
/// SDK versions read.
const MAX_VERSIONS: usize = 200;

/// What the measure cannot tell, said with it.
pub const LEFT_OUT: &[&str] = &[
    "Refused consent is not counted on its own: nothing is sent once a person refuses, not even a count. It is part of what is not seen.",
    "Robots that ask for a page without running scripts are counted by the server only, so the real share of people seen can be higher.",
    "A page served by a cache in front of the server is counted by neither side.",
];

/// The pages served and those a browser reported.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Seen {
    /// Page requests the server answered.
    pub served: i64,
    /// Page loads the browsers reported on the same pages.
    pub reported: i64,
    /// Of `served`, those a browser reported: `reported`, held page by page
    /// to what was served.
    pub matched: i64,
    /// `matched` over `served`; none when it cannot be known.
    pub share: Option<f64>,
    /// Its 95% range (#1097, D-240).
    pub share_range: Option<Range>,
}

impl Seen {
    fn of<'a>(cells: impl IntoIterator<Item = &'a Cell>) -> Self {
        let mut s = Self::default();
        for c in cells {
            s.served = s.served.saturating_add(c.served);
            s.reported = s.reported.saturating_add(c.reported);
            s.matched = s.matched.saturating_add(c.reported.min(c.served));
        }
        s.share = (s.served > 0).then_some(s.matched as f64 / s.served as f64);
        s.share_range = Range::of(s.matched, s.served);
        s
    }
}

/// One day of the period.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct DaySeen {
    /// The day, `YYYY-MM-DD`, in the reader's zone.
    pub day: String,
    /// What was seen that day.
    #[serde(flatten)]
    pub seen: Seen,
}

/// One page of the period.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct PageSeen {
    /// Its route template, never a raw address.
    pub page: String,
    /// What was seen of it.
    #[serde(flatten)]
    pub seen: Seen,
    /// The same share over the period before.
    pub previous_share: Option<f64>,
}

/// A part of a whole, with its share.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Part {
    /// The part.
    pub count: i64,
    /// The whole.
    pub of: i64,
    /// `count` over `of`.
    pub share: f64,
}

impl Part {
    fn new(count: i64, of: i64) -> Option<Self> {
        (of > 0).then(|| {
            let count = count.clamp(0, of);
            Self {
                count,
                of,
                share: count as f64 / of as f64,
            }
        })
    }
}

/// What OpenLens sees of the app over a period.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct CaptureCoverage {
    /// Every page together.
    #[serde(flatten)]
    pub seen: Seen,
    /// Why `share` is unknown, when it is.
    pub why: Option<String>,
    /// The same over the period before, when it is known.
    pub previous: Option<Seen>,
    /// `share` minus the share before.
    pub change: Option<f64>,
    /// The 95% range of `change`.
    pub change_range: Option<Range>,
    /// Day by day, oldest first; a day without a page served is left out.
    pub days: Vec<DaySeen>,
    /// The pages, the most served first (at most [`MAX_PAGES`]).
    pub pages: Vec<PageSeen>,
    /// Pages beyond those listed.
    pub pages_more: usize,
    /// GET routes that no page load matched: an API, or a page no browser
    /// ever reported. In no number above.
    pub other_routes: usize,
    /// Page loads that match no route of the server (static files, another
    /// server). In no number above.
    pub other_loads: i64,
    /// Of the browser SDK's page views, those sent by a version older than
    /// this server's; none without a page view.
    pub older_sdk: Option<Part>,
    /// Of the sessions with vitals, scrolls and form fields to send, the
    /// estimated share that sent them (D-107): under 1 on large apps only.
    /// No number that counts people or sessions depends on them.
    pub detailed: Option<Part>,
    /// What this measure cannot tell.
    pub left_out: &'static [&'static str],
}

impl CaptureCoverage {
    /// In a sentence: "about 85% of page loads", or that it is unknown and
    /// why.
    #[must_use]
    pub fn sentence(&self) -> String {
        match self.seen.share {
            Some(s) => format!("about {} of page loads", crate::shares::words(s)),
            None => format!("unknown. {}", self.why.as_deref().unwrap_or_default()),
        }
    }
}

/// Requests of a route, or loads of an address, on one day.
#[derive(Debug, Clone, PartialEq)]
struct Row {
    /// In the period, else in the one before.
    now: bool,
    day: String,
    /// The route template or the address.
    key: String,
    n: i64,
}

/// One page's two counts.
#[derive(Debug, Clone, Copy, Default)]
struct Cell {
    served: i64,
    reported: i64,
}

/// The measure from the rows of both sides. `cut`: a side had more rows
/// than one read holds.
fn assess(served: &[Row], loads: &[Row], cut: bool) -> CaptureCoverage {
    let mut out = CaptureCoverage {
        left_out: LEFT_OUT,
        ..CaptureCoverage::default()
    };
    if cut {
        out.why = Some("There are too many different page addresses to match them with the server's routes over this period.".into());
        return out;
    }
    let mut by_route: BTreeMap<&str, i64> = BTreeMap::new();
    for r in served.iter().filter(|r| r.key.starts_with('/')) {
        *by_route.entry(r.key.as_str()).or_default() += r.n;
    }
    let mut gets: Vec<RouteStat> = by_route
        .into_iter()
        .map(|(route, requests)| RouteStat {
            method: "GET".into(),
            route: route.to_owned(),
            requests,
            ..RouteStat::default()
        })
        .collect();
    // Stable: routes with as many requests stay in name order.
    gets.sort_by_key(|g| std::cmp::Reverse(g.requests));
    gets.truncate(MAX_GETS);
    // Each address is matched once, whatever its days.
    let mut route_of: HashMap<&str, Option<&str>> = HashMap::new();
    for l in loads {
        route_of
            .entry(l.key.as_str())
            .or_insert_with(|| route_for(&gets, &l.key).map(|g| g.route.as_str()));
    }
    let pages: BTreeSet<&str> = route_of.values().flatten().copied().collect();
    out.other_routes = gets.len().saturating_sub(pages.len());
    // Per page: the period, the one before, and the period's days.
    let mut now: BTreeMap<&str, Cell> = BTreeMap::new();
    let mut earlier: BTreeMap<&str, Cell> = BTreeMap::new();
    let mut days: BTreeMap<&str, BTreeMap<&str, Cell>> = BTreeMap::new();
    for r in served {
        let Some(page) = pages.get(r.key.as_str()).copied() else {
            continue;
        };
        let side = if r.now { &mut now } else { &mut earlier };
        side.entry(page).or_default().served += r.n;
        if r.now {
            let day = days.entry(r.day.as_str()).or_default();
            day.entry(page).or_default().served += r.n;
        }
    }
    for l in loads {
        let Some(page) = route_of.get(l.key.as_str()).copied().flatten() else {
            if l.now {
                out.other_loads += l.n;
            }
            continue;
        };
        let side = if l.now { &mut now } else { &mut earlier };
        side.entry(page).or_default().reported += l.n;
        if l.now {
            let day = days.entry(l.day.as_str()).or_default();
            day.entry(page).or_default().reported += l.n;
        }
    }
    out.seen = Seen::of(now.values());
    if out.seen.share.is_none() {
        let any = served.iter().any(|r| r.now);
        out.why = Some(
            if any {
                "The server's route stats have no page that a browser also reported over this period: another server or a cache may serve the pages."
            } else {
                "No server SDK sends route stats over this period, so the pages served cannot be compared with the page views received."
            }
            .into(),
        );
        return out;
    }
    out.previous = Some(Seen::of(earlier.values())).filter(|p| p.share.is_some());
    if let Some(p) = &out.previous {
        out.change = out.seen.share.zip(p.share).map(|(a, b)| a - b);
        out.change_range = change((p.matched, p.served), (out.seen.matched, out.seen.served));
    }
    out.days = days
        .iter()
        .map(|(day, cells)| DaySeen {
            day: (*day).to_owned(),
            seen: Seen::of(cells.values()),
        })
        .filter(|d| d.seen.share.is_some())
        .collect();
    let mut listed: Vec<PageSeen> = now
        .iter()
        .filter(|(_, c)| c.served > 0)
        .map(|(page, c)| PageSeen {
            page: (*page).to_owned(),
            seen: Seen::of([c]),
            previous_share: earlier.get(page).and_then(|c| Seen::of([c]).share),
        })
        .collect();
    listed.sort_by_key(|p| std::cmp::Reverse(p.seen.served));
    out.pages_more = listed.len().saturating_sub(MAX_PAGES);
    listed.truncate(MAX_PAGES);
    out.pages = listed;
    out
}

/// A version's numbers, `1.4.2` as (1, 4, 2); what follows a `-` or a `+`
/// is left out. None when it is not one.
fn version(v: &str) -> Option<(u32, u32, u32)> {
    let mut parts = v
        .split(['-', '+'])
        .next()?
        .split('.')
        .map(str::parse::<u32>);
    let mut next = || parts.next()?.ok();
    Some((next()?, next()?, next()?))
}

/// Of the page views per SDK version, those older than `current`. A view
/// without a readable version is from an SDK that did not send one: older.
fn older(rows: &[(Option<String>, i64)], current: &str) -> Option<Part> {
    let current = version(current)?;
    let all: i64 = rows.iter().map(|(_, n)| n).sum();
    let old: i64 = rows
        .iter()
        .filter(|(v, _)| v.as_deref().and_then(version).is_none_or(|v| v < current))
        .map(|(_, n)| n)
        .sum();
    Part::new(old, all)
}

/// The measure over `current` against `previous` (just before it), on `q`
/// with `f`'s parameters bound. Route stats carry no person, so only the
/// environment and a release filter apply.
///
/// # Errors
/// A failed query.
pub(crate) async fn read(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    (current, previous): (Span, Span),
    now: DateTime<Utc>,
) -> Result<CaptureCoverage> {
    let within = |from: i64| {
        let since = (now - chrono::Duration::seconds(from)).format("%Y-%m-%d");
        let mut w = format!(
            "date >= '{since}' AND timestamp >= {} AND environment = $env",
            before(now, from)
        );
        if current.end > 0 {
            w.push_str(&format!(" AND timestamp < {}", before(now, current.end)));
        }
        if f.release.is_some() {
            w.push_str(" AND release = $release");
        }
        w
    };
    let (both, period) = (within(previous.start), within(current.start));
    let day = f.day()?;
    let part = format!(
        "CASE WHEN timestamp >= {} THEN 'now' ELSE 'before' END",
        before(now, current.start)
    );
    let status = attr_sql("http\\.response\\.status_code", "([0-9]{3})");
    let served_sql = format!(
        "SELECT {part} AS part, {day} AS day, {route} AS k, \
         sum(COALESCE(CAST({count} AS BIGINT), 0)) AS n \
         FROM raw_events WHERE {both} AND event = '{event}' AND {method} = 'GET' \
         AND ({status} LIKE '2%' OR {status} = '304') \
         GROUP BY 1, 2, 3 ORDER BY n DESC LIMIT {MAX_ROWS}",
        route = attr_sql("http\\.route", "\"((?:[^\"\\\\]|\\\\.){1,300})\""),
        count = attr_sql("count", "([0-9]{1,18})"),
        method = attr_sql("http\\.request\\.method", "\"([A-Z]{1,10})\""),
        event = openlens_event::names::REQUEST_STATS,
    );
    // Ids in an address become one, so a page is a row and not one per
    // record: every `/` is doubled first, for two ids in a row.
    let address = "replace(regexp_replace(concat(replace(path, '/', '//'), '/'), \
                   '/([0-9]+|[0-9a-fA-F-]{16,})/', '/0/', 'g'), '//', '/')";
    let loads_sql = format!(
        "SELECT {part} AS part, {day} AS day, {address} AS k, count(*) AS n \
         FROM raw_events WHERE {both} AND event = '$pageview' AND path IS NOT NULL \
         AND strpos(properties, '\"$sw\":') > 0 \
         GROUP BY 1, 2, 3 ORDER BY n DESC LIMIT {MAX_ROWS}"
    );
    let versions_sql = format!(
        "SELECT {} AS v, count(*) AS n FROM raw_events WHERE {period} AND event = '$pageview' \
         AND strpos(properties, '\"$lib\":\"web\"') > 0 GROUP BY 1 ORDER BY n DESC LIMIT {MAX_VERSIONS}",
        attr_sql("\\$lib_version", "\"([0-9A-Za-z.+-]{1,40})\"")
    );
    let sampled_sql = format!(
        "SELECT count(*) AS n, CAST(round(sum({SAMPLE_WEIGHT})) AS BIGINT) AS whole \
         FROM raw_events WHERE {period} AND event IN ('$vital', '$scroll', '$field')"
    );
    let (served, loads, versions, sampled) = futures::try_join!(
        q.sql(project, &served_sql),
        q.sql(project, &loads_sql),
        q.sql(project, &versions_sql),
        q.sql(project, &sampled_sql),
    )?;
    let rows = |r: &openlens_query::QueryResult| -> Vec<Row> {
        r.rows
            .iter()
            .filter_map(|x| {
                Some(Row {
                    now: text(x, "part")? == "now",
                    day: text(x, "day")?,
                    key: text(x, "k")?,
                    n: int(x, "n"),
                })
            })
            .collect()
    };
    let cut = |r: &openlens_query::QueryResult| r.truncated || r.rows.len() >= MAX_ROWS;
    let mut out = assess(&rows(&served), &rows(&loads), cut(&served) || cut(&loads));
    let versions: Vec<(Option<String>, i64)> = versions
        .rows
        .iter()
        .map(|r| (text(r, "v"), int(r, "n")))
        .collect();
    out.older_sdk = older(&versions, env!("CARGO_PKG_VERSION"));
    out.detailed = sampled
        .rows
        .first()
        .and_then(|r| Part::new(int(r, "n"), int(r, "whole")));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(now: bool, day: &str, key: &str, n: i64) -> Row {
        Row {
            now,
            day: day.into(),
            key: key.into(),
            n,
        }
    }

    /// The issue's own case: 30% of the loads blocked reads 70%, per page
    /// and overall, and an API route is not an unseen page.
    #[test]
    fn blocked_loads_show_as_a_hole_and_an_api_does_not() {
        let served = [
            row(true, "2026-12-27", "/pricing", 100),
            row(true, "2026-12-27", "/users/:id", 50),
            row(true, "2026-12-27", "/api/items", 900),
            row(true, "2026-12-27", "(static)", 5_000),
            row(false, "2026-12-20", "/pricing", 100),
        ];
        let loads = [
            row(true, "2026-12-27", "/pricing/", 70),
            row(true, "2026-12-27", "/users/0/", 35),
            row(true, "2026-12-27", "/elsewhere/", 4),
            row(false, "2026-12-20", "/pricing/", 100),
        ];
        let c = assess(&served, &loads, false);
        assert_eq!(c.seen.share, Some(0.7));
        assert!(c.why.is_none());
        assert_eq!((c.other_routes, c.other_loads), (1, 4));
        assert!(c.pages.iter().all(|p| p.seen.share == Some(0.7)), "{c:?}");
        assert_eq!(c.pages[0].page, "/pricing");
        assert_eq!(c.pages[0].previous_share, Some(1.0));
        // The change is a measure with its range, below zero here.
        assert!(c.change.unwrap() < 0.0);
        assert!(c.change_range.unwrap().high < 0.0, "{c:?}");
        assert_eq!(c.days.len(), 1);
        assert!(c.sentence().contains("70%"), "{}", c.sentence());
    }

    /// A cache in front of one page cannot hide the hole of another.
    #[test]
    fn loads_the_server_did_not_serve_do_not_raise_the_share() {
        let served = [
            row(true, "d", "/cached", 10),
            row(true, "d", "/pricing", 100),
        ];
        let loads = [
            row(true, "d", "/cached", 500),
            row(true, "d", "/pricing", 50),
        ];
        let c = assess(&served, &loads, false);
        assert_eq!((c.seen.matched, c.seen.served), (60, 110));
        assert_eq!(c.seen.reported, 550, "the raw count stays");
    }

    /// Unknown says why, and never reads as 0% or 100%.
    #[test]
    fn without_a_server_side_it_is_unknown_and_says_why() {
        let loads = [row(true, "d", "/pricing", 50)];
        let none = assess(&[], &loads, false);
        assert!(none.seen.share.is_none());
        assert!(none.why.as_deref().unwrap().contains("No server SDK"));
        let api = assess(&[row(true, "d", "/api/items", 9)], &loads, false);
        assert!(api.seen.share.is_none() && api.why != none.why, "{api:?}");
        assert!(api.sentence().starts_with("unknown"));
        let cut = assess(&[row(true, "d", "/pricing", 60)], &loads, true);
        assert!(cut.seen.share.is_none() && cut.why.is_some());
    }

    #[test]
    fn an_sdk_older_than_the_server_is_counted_and_a_newer_one_is_not() {
        let rows = [
            (Some("0.18.2".to_owned()), 3),
            (Some("0.19.0".to_owned()), 5),
            (Some("0.20.0-beta.1".to_owned()), 1),
            (None, 1),
        ];
        let p = older(&rows, "0.19.0").unwrap();
        assert_eq!((p.count, p.of), (4, 10));
        assert!(older(&[], "0.19.0").is_none());
    }
}
