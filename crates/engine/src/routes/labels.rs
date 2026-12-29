//! A route's requests by the label its app gives them (#1239, D-321): who
//! calls (`token`, `web`), or what is called behind one address
//! (`mcp:list_tasks`). The SDK sends a point per label where it sent one per
//! route and status code, so a label never adds a request: every other read
//! sums them. The label is checked at capture
//! ([`openlens_event::route_label`]).

use std::collections::HashMap;

use openlens_event::route_label::{LABEL, OTHER};
use serde::Serialize;

use super::{BUCKETS, RouteStat, attr_sql, row_stat, stats_sql};
use crate::text;
use crate::whole::{GROUPS, ROWS};

/// Labels given per route at most, the most requested; the others are one
/// more, [`OTHER`].
pub const MAX_LABELS: usize = 50;

/// The requests of a route with one label.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct LabelStat {
    /// As the app gave it, or `(other)`.
    pub label: String,
    /// Requests.
    pub requests: i64,
    /// Requests answered 5xx.
    pub errors: i64,
    /// Share of requests answered 5xx.
    pub error_rate: f64,
    /// Median duration, ms (upper bound of its histogram bucket).
    pub p50_ms: f64,
    /// 95th percentile, ms (upper bound of its histogram bucket).
    pub p95_ms: f64,
}

/// The SQL summing the labelled stats per route and label (`label`) where
/// `w` holds. Its regular expressions read only the points with a label, so
/// an app that sends none pays for the scan alone.
pub(super) fn sql(w: &str) -> String {
    let name = LABEL.replace('$', "\\$");
    let label = attr_sql(&name, "\"([^\"\\\\]{1,64})\"");
    let sums = stats_sql(
        &format!("{w} AND properties LIKE '%\"{LABEL}\":\"%'"),
        Some(&label),
        GROUPS,
    );
    let kept = format!("CASE WHEN r.rk <= {MAX_LABELS} THEN r.part ELSE '{OTHER}' END");
    let buckets: Vec<String> = (1..=BUCKETS)
        .map(|i| format!("sum(r.b{i}) AS b{i}"))
        .collect();
    // The rank first, then the sums again: the labels past the most that are
    // given are added up here, where all of them are.
    format!(
        "SELECT * FROM (SELECT {kept} AS label, r.method AS method, r.route AS route, \
         sum(r.requests) AS requests, sum(r.errors) AS errors, sum(r.sum_ms) AS sum_ms, \
         max(r.max_ms) AS max_ms, {buckets} \
         FROM (SELECT *, row_number() OVER (PARTITION BY method, route ORDER BY requests DESC, part) AS rk \
         FROM ({sums}) s) r GROUP BY {kept}, r.method, r.route) t ORDER BY requests DESC LIMIT {ROWS}",
        buckets = buckets.join(", "),
    )
}

/// Put on each route of `list` its labels from [`sql`]'s rows, the most
/// requested first and [`OTHER`] last.
pub(super) fn attach(list: &mut [RouteStat], rows: &[serde_json::Map<String, serde_json::Value>]) {
    let none = HashMap::new();
    let mut by_route: HashMap<String, Vec<LabelStat>> = HashMap::new();
    for x in rows {
        let (Some(label), Some(s)) = (text(x, "label"), row_stat(x, &none)) else {
            continue;
        };
        by_route.entry(s.name()).or_default().push(LabelStat {
            label,
            requests: s.requests,
            errors: s.errors,
            error_rate: s.error_rate(),
            p50_ms: s.p50(),
            p95_ms: s.p95(),
        });
    }
    for s in list {
        if let Some(mut labels) = by_route.remove(&s.name()) {
            labels.sort_by(|a, b| {
                (a.label == OTHER, b.requests, &a.label).cmp(&(
                    b.label == OTHER,
                    a.requests,
                    &b.label,
                ))
            });
            s.labels = labels;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_go_on_their_route_the_most_requested_first_and_the_others_last() {
        let row = |route: &str, label: &str, requests: i64| {
            serde_json::json!({
                "label": label, "method": "POST", "route": route, "requests": requests,
                "errors": requests / 2, "sum_ms": 0, "max_ms": 90, "b3": requests,
            })
        };
        let rows: Vec<serde_json::Map<String, serde_json::Value>> = [
            row("/mcp", OTHER, 90),
            row("/mcp", "mcp:b", 10),
            row("/mcp", "mcp:a", 40),
            row("/gone", "web", 5),
        ]
        .iter()
        .filter_map(|v| v.as_object().cloned())
        .collect();
        let route = |route: &str| RouteStat {
            method: "POST".into(),
            route: route.into(),
            requests: 150,
            ..RouteStat::default()
        };
        let mut list = vec![route("/api/items"), route("/mcp")];
        attach(&mut list, &rows);
        assert!(list[0].labels.is_empty());
        let labels: Vec<&str> = list[1].labels.iter().map(|l| l.label.as_str()).collect();
        assert_eq!(labels, ["mcp:a", "mcp:b", OTHER]);
        let first = &list[1].labels[0];
        assert_eq!((first.requests, first.errors), (40, 20));
        assert!(first.error_rate > 0.4 && first.p95_ms > 0.0);
        let wire = serde_json::to_value(&list[0]).unwrap_or_default();
        assert!(wire.get("labels").is_none(), "nothing new without a label");
    }
}
