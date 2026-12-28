//! The board's server side (#623): what the route stats (#593, #594) say
//! over the board's window, against the same length just before.
//!
//! - **Key actions** (the status strip): each feature with `server:`
//!   routes in the map, its success rate (the share of its requests not
//!   answered 5xx) now and before, and whether it degraded by the
//!   verdict's own 5xx rule ([`crate::routes::checks`]).
//! - **5xx share** (the Quality tile): requests answered 5xx over every
//!   request of the window.
//!
//! One grouped query of `$request_stats` beside the other board blocks,
//! cached with the board. Route stats carry no user: only the environment
//! (and a release filter) applies.

use std::collections::HashMap;

use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::routes::{self, RouteStat};
use crate::verdict::Outcome;
use crate::{Filters, Result, Span, before, text};

/// One key action over the window.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct KeyAction {
    /// The feature's key.
    pub feature: String,
    /// Its name in the map.
    pub name: String,
    /// Requests to its routes in the window.
    pub requests: i64,
    /// Of those, answered 5xx.
    pub errors: i64,
    /// Requests the same length before.
    pub previous_requests: i64,
    /// Of those, answered 5xx.
    pub previous_errors: i64,
    /// Its 5xx share rose by the verdict's rule (enough requests on both
    /// sides, a significant rise of at least 2 points).
    pub degraded: bool,
    /// The other features that claim its routes too (#999): a shared
    /// route counts once, toward the most used feature that claims it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shared_with: Vec<String>,
}

impl KeyAction {
    /// Share of its requests not answered 5xx; none without a request.
    #[must_use]
    pub fn success_rate(&self) -> Option<f64> {
        (self.requests > 0).then_some(1.0 - self.errors as f64 / self.requests as f64)
    }

    /// The same, the length before.
    #[must_use]
    pub fn previous_success_rate(&self) -> Option<f64> {
        (self.previous_requests > 0)
            .then_some(1.0 - self.previous_errors as f64 / self.previous_requests as f64)
    }
}

/// The server side of the board's window.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct ServerLine {
    /// Requests in the window, every route.
    pub requests: i64,
    /// Of those, answered 5xx.
    pub errors: i64,
    /// Requests the same length before.
    pub previous_requests: i64,
    /// Of those, answered 5xx.
    pub previous_errors: i64,
    /// Features with key actions in the map.
    pub declared: usize,
    /// Those with a request in the window or before: the degraded first,
    /// then the lowest success rate, by the high end of its 95% range.
    pub key_actions: Vec<KeyAction>,
}

impl ServerLine {
    /// Share of the window's requests answered 5xx; none without a
    /// request (no server stats: nothing to say, never a zero).
    #[must_use]
    pub fn error_rate(&self) -> Option<f64> {
        (self.requests > 0).then_some(self.errors as f64 / self.requests as f64)
    }

    /// The key action to show: the worst, when one had a request in the
    /// window.
    #[must_use]
    pub fn worst(&self) -> Option<&KeyAction> {
        self.key_actions.iter().find(|k| k.requests > 0)
    }
}

/// The line from the routes of the window and of the length before.
#[must_use]
pub fn line(current: &[RouteStat], previous: &[RouteStat], map: Option<&FeatureMap>) -> ServerLine {
    let sum = |l: &[RouteStat]| {
        l.iter().fold((0i64, 0i64), |(r, e), s| {
            (r.saturating_add(s.requests), e.saturating_add(s.errors))
        })
    };
    let ((requests, errors), (previous_requests, previous_errors)) = (sum(current), sum(previous));
    let keys = routes::key_actions(map);
    let names: HashMap<&str, &str> = map
        .map(|m| m.features.as_slice())
        .unwrap_or_default()
        .iter()
        .map(|f| (f.key.as_str(), f.name.as_str()))
        .collect();
    // Each feature's routes merged, on each side. A route several features
    // claim counts once (#999), toward the one its stat names (the most
    // used), else the first in map order; the others are kept to be named.
    let mut merged: HashMap<&str, (RouteStat, RouteStat, Vec<String>)> = HashMap::new();
    for (side, list) in [(0, current), (1, previous)] {
        for s in list {
            let Some(claims) = keys.get(&s.name()) else {
                continue;
            };
            let Some(feature) = s
                .key_of
                .as_ref()
                .filter(|k| claims.contains(*k))
                .or_else(|| claims.first())
            else {
                continue;
            };
            let e = merged.entry(feature.as_str()).or_insert_with(|| {
                let empty = RouteStat {
                    method: String::new(),
                    route: feature.clone(),
                    buckets: vec![0; routes::BUCKETS],
                    ..RouteStat::default()
                };
                (empty.clone(), empty, Vec::new())
            });
            for other in claims.iter().filter(|o| *o != feature) {
                if !e.2.contains(other) {
                    e.2.push(other.clone());
                }
            }
            if side == 0 { &mut e.0 } else { &mut e.1 }.merge(s);
        }
    }
    let mut key_actions: Vec<KeyAction> = merged
        .into_iter()
        .map(|(feature, (c, p, shared_with))| KeyAction {
            feature: feature.to_owned(),
            name: names.get(feature).copied().unwrap_or(feature).to_owned(),
            requests: c.requests,
            errors: c.errors,
            previous_requests: p.requests,
            previous_errors: p.errors,
            degraded: routes::checks(std::slice::from_ref(&c), std::slice::from_ref(&p))
                .iter()
                .any(|x| x.key.starts_with("5xx:") && x.outcome == Outcome::Worse),
            shared_with,
        })
        .collect();
    key_actions.sort_by(|a, b| {
        b.degraded
            .cmp(&a.degraded)
            .then(
                // The careful end of each rate (#1097, D-240): one failed
                // request out of one does not come before 60 out of 100.
                crate::ranges::at_most(a.requests - a.errors, a.requests)
                    .total_cmp(&crate::ranges::at_most(b.requests - b.errors, b.requests)),
            )
            .then(a.feature.cmp(&b.feature))
    });
    let mut declared: Vec<&String> = keys.values().flatten().collect();
    declared.sort();
    declared.dedup();
    ServerLine {
        requests,
        errors,
        previous_requests,
        previous_errors,
        declared: declared.len(),
        key_actions,
    }
}

/// The routes of `f`'s environment (and release) over `current` and over
/// `previous` (just before it, the same length), on `q` with `f`'s
/// parameters bound: one grouped query, [`routes::MAX_ROUTES`] routes a
/// side at most.
///
/// # Errors
/// A failed query.
pub(crate) async fn read(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    (current, previous): (Span, Span),
    map: Option<&FeatureMap>,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<ServerLine> {
    // The spans were resolved at `now` (the board's): the bounds are its
    // instants, not the query's own `now()` (#568).
    let since = (now - chrono::Duration::seconds(previous.start)).format("%Y-%m-%d");
    let mut w = format!(
        "date >= '{since}' AND timestamp >= {} AND environment = $env",
        before(now, previous.start)
    );
    if current.end > 0 {
        w.push_str(&format!(" AND timestamp < {}", before(now, current.end)));
    }
    if f.release.is_some() {
        w.push_str(" AND release = $release");
    }
    let part = format!(
        "CASE WHEN timestamp >= {} THEN 'now' ELSE 'before' END",
        before(now, current.start)
    );
    let sql = routes::stats_sql(&w, Some(&part), routes::MAX_ROUTES * 2);
    let (keys, r) = futures::join!(
        routes::ranked_key_actions(q, project, map),
        q.sql(project, &sql)
    );
    let r = r?;
    let (mut now_l, mut before) = (Vec::new(), Vec::new());
    for x in &r.rows {
        let Some(s) = routes::row_stat(x, &keys) else {
            continue;
        };
        if text(x, "part").as_deref() == Some("now") {
            now_l.push(s);
        } else {
            before.push(s);
        }
    }
    Ok(line(&now_l, &before, map))
}

/// The spans of the board's server line: the window and the one before,
/// or the last 7 days and the 7 before for the fixed windows (the Quality
/// tile's own).
pub(crate) fn spans(window: Option<(Span, Span)>) -> (Span, Span) {
    window.unwrap_or((
        Span::days(7),
        Span {
            start: 14 * 86_400,
            end: 7 * 86_400,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stat(route: &str, requests: i64, errors: i64) -> RouteStat {
        let mut buckets = vec![0; routes::BUCKETS];
        if let Some(b) = buckets.get_mut(3) {
            *b = requests;
        }
        RouteStat {
            method: "POST".into(),
            route: route.into(),
            requests,
            errors,
            max_ms: 40,
            buckets,
            ..RouteStat::default()
        }
    }

    fn map() -> FeatureMap {
        openlens_featuremap::parse(
            "features:\n  - key: sign-in\n    name: Sign-in\n    server: ['POST /api/auth/sign-in']\n  - key: export\n    name: Export\n    server: ['POST /api/export']\n",
        )
        .map
        .unwrap()
    }

    #[test]
    fn a_key_action_failing_more_than_before_is_degraded_and_comes_first() {
        let m = map();
        let now = [
            stat("/api/auth/sign-in", 400, 120),
            stat("/api/export", 300, 0),
            stat("/api/other", 1_000, 10),
        ];
        let before = [
            stat("/api/auth/sign-in", 400, 1),
            stat("/api/export", 300, 0),
            stat("/api/other", 1_000, 10),
        ];
        let l = line(&now, &before, Some(&m));
        assert_eq!(l.declared, 2);
        let worst = l.worst().unwrap();
        assert_eq!(worst.name, "Sign-in");
        assert!(worst.degraded);
        assert!(worst.success_rate() < worst.previous_success_rate());
        // Export did not move: listed, not degraded.
        assert!(
            l.key_actions
                .iter()
                .any(|k| k.feature == "export" && !k.degraded)
        );
        // The 5xx share counts every route.
        let rate = l.error_rate().unwrap();
        assert!(rate > 10.0 / 1_000.0 && rate < 120.0 / 400.0, "{rate}");
    }

    /// #1097: one failed request out of one is not the worst key action
    /// next to one that fails more than half of a hundred.
    #[test]
    fn a_key_action_with_one_request_does_not_come_first() {
        let now = [
            stat("/api/auth/sign-in", 1, 1),
            stat("/api/export", 100, 60),
        ];
        let l = line(&now, &now, Some(&map()));
        assert_eq!(l.worst().map(|k| k.feature.as_str()), Some("export"));
        let first = &l.key_actions[0];
        assert!(first.success_rate() > l.key_actions[1].success_rate());
    }

    #[test]
    fn the_same_share_is_fine_and_no_stats_say_nothing() {
        let m = map();
        let same = [stat("/api/auth/sign-in", 400, 2)];
        let l = line(&same, &same, Some(&m));
        assert!(l.key_actions.iter().all(|k| !k.degraded));
        // No route stats: no rate, no key action to show, never zeros.
        let none = line(&[], &[], Some(&m));
        assert!(none.error_rate().is_none() && none.worst().is_none());
        assert_eq!(none.declared, 2, "still declared");
        // No map: nothing declared.
        assert_eq!(line(&same, &same, None).declared, 0);
    }

    /// #999: a route several features claim degrades once, toward the
    /// feature its stat names (the most used), the others named beside it.
    #[test]
    fn a_shared_route_counts_once_and_names_the_features_sharing_it() {
        let m = openlens_featuremap::parse(
            "features:\n  - key: complete\n    name: Complete\n    server: ['POST /api/tasks']\n  - key: reopen\n    name: Reopen\n    server: ['POST /api/tasks']\n",
        )
        .map
        .unwrap();
        let (now, before) = ([stat("/api/tasks", 400, 120)], [stat("/api/tasks", 400, 1)]);
        let l = line(&now, &before, Some(&m));
        assert_eq!(l.declared, 2);
        assert_eq!(l.key_actions.len(), 1, "one route, one degradation");
        let k = &l.key_actions[0];
        assert!(k.degraded);
        assert_eq!(k.feature, "complete", "map order without a ranked stat");
        assert_eq!(k.shared_with, ["reopen"]);
        // The stat names the most used: it takes the route.
        let ranked = |s: &RouteStat| RouteStat {
            key_of: Some("reopen".into()),
            shared_with: vec!["complete".into()],
            ..s.clone()
        };
        let l = line(&[ranked(&now[0])], &[ranked(&before[0])], Some(&m));
        assert_eq!(l.key_actions.len(), 1);
        assert_eq!(l.key_actions[0].feature, "reopen");
        assert_eq!(l.key_actions[0].shared_with, ["complete"]);
    }
}
