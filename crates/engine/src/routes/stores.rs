//! Data-store time per route (#772): what the server SDKs send per route
//! and per store kind (`store.<kind>.calls`, `.calls_max`, `.time`,
//! `.wait` on `$request_stats`, durations in seconds), and on an exemplar
//! (the same keys, for that one request, in `filtered_attributes`).

use serde::Serialize;

use super::MAX_EXEMPLAR_S;
use crate::{float, int};

/// Data-store kinds read per route (#772): `db.system.name` values of the
/// OpenTelemetry semantic conventions, plus `http` for outgoing calls, as
/// the Node SDK sends them (`STORE_KINDS`). An adapter for a new driver
/// adds its kind here and in the SDK.
pub const STORE_KINDS: [&str; 2] = ["postgresql", "http"];

/// One data-store kind's use by a route (#772): summed over the period,
/// with what it means per request.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct StoreStat {
    /// `postgresql`, `http`…
    pub kind: String,
    /// Calls (queries, commands, outgoing requests).
    pub calls: i64,
    /// Most calls in one request.
    pub calls_max: i64,
    /// Time in those calls, ms.
    pub time_ms: f64,
    /// Time waiting for a free connection, ms.
    pub wait_ms: f64,
    /// Calls per request, mean.
    pub calls_per_request: f64,
    /// Share of the route's time spent in these calls.
    pub time_share: f64,
    /// Share of the route's time spent waiting for a connection.
    pub wait_share: f64,
}

impl StoreStat {
    /// Fill the per-request numbers from the route's `requests` and its
    /// summed duration `sum_ms`.
    pub(crate) fn derive(&mut self, requests: i64, sum_ms: i64) {
        let total = sum_ms.max(1) as f64;
        self.calls_per_request = self.calls as f64 / requests.max(1) as f64;
        self.time_share = (self.time_ms / total).clamp(0.0, 1.0);
        self.wait_share = (self.wait_ms / total).clamp(0.0, 1.0);
    }
}

/// One data-store kind's use by one real request (an exemplar's, #772).
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct StoreUse {
    /// `postgresql`, `http`…
    pub kind: String,
    /// Calls.
    pub calls: i64,
    /// Time in those calls, ms.
    pub time_ms: f64,
    /// Time waiting for a free connection, ms.
    pub wait_ms: f64,
}

/// Seconds to ms, rounded to the µs.
pub(crate) fn secs_ms(s: f64) -> f64 {
    (s * 1_000_000.0).round() / 1000.0
}

/// The SQL columns of every kind's sums, from the stats query's own
/// property readers (`int_of`, `secs_of`).
pub(crate) fn sql_columns(
    int_of: impl Fn(&str) -> String,
    secs_of: impl Fn(&str) -> String,
) -> String {
    STORE_KINDS
        .iter()
        .map(|k| {
            let key = |f: &str| format!("store\\.{k}\\.{f}");
            format!(
                ", sum({c}) AS {k}_calls, max({m}) AS {k}_calls_max, sum({t}) AS {k}_time_s, sum({wt}) AS {k}_wait_s",
                c = int_of(&key("calls")),
                m = int_of(&key("calls_max")),
                t = secs_of(&key("time")),
                wt = secs_of(&key("wait")),
            )
        })
        .collect()
}

/// A stats row's store use, per kind with calls or wait; `requests` and
/// `sum_ms` are the route's, for the per-request numbers.
pub(crate) fn read(
    r: &serde_json::Map<String, serde_json::Value>,
    requests: i64,
    sum_ms: i64,
) -> Vec<StoreStat> {
    STORE_KINDS
        .iter()
        .filter_map(|k| {
            let calls = int(r, &format!("{k}_calls"));
            let wait_s = float(r, &format!("{k}_wait_s"));
            if calls <= 0 && wait_s <= 0.0 {
                return None;
            }
            let mut st = StoreStat {
                kind: (*k).to_owned(),
                calls,
                calls_max: int(r, &format!("{k}_calls_max")),
                time_ms: secs_ms(float(r, &format!("{k}_time_s"))),
                wait_ms: secs_ms(wait_s),
                ..StoreStat::default()
            };
            st.derive(requests, sum_ms);
            Some(st)
        })
        .collect()
}

/// Add `other`'s store use to `into`, then derive again against the
/// merged route's `requests` and `sum_ms`.
pub(crate) fn merge(into: &mut Vec<StoreStat>, other: &[StoreStat], requests: i64, sum_ms: i64) {
    for o in other {
        match into.iter_mut().find(|x| x.kind == o.kind) {
            Some(x) => {
                x.calls = x.calls.saturating_add(o.calls);
                x.calls_max = x.calls_max.max(o.calls_max);
                x.time_ms += o.time_ms;
                x.wait_ms += o.wait_ms;
            }
            None => into.push(o.clone()),
        }
    }
    for x in into.iter_mut() {
        x.derive(requests, sum_ms);
    }
}

/// An exemplar's store use, from its `filtered_attributes`: known kinds
/// and bounded, finite numbers only.
pub(crate) fn exemplar_uses(attrs: Option<&serde_json::Value>) -> Vec<StoreUse> {
    let num = |k: String| {
        attrs
            .and_then(|a| a.get(&k))
            .and_then(serde_json::Value::as_f64)
            .filter(|v| v.is_finite() && (0.0..=MAX_EXEMPLAR_S * 1000.0).contains(v))
    };
    STORE_KINDS
        .iter()
        .filter_map(|k| {
            let calls = num(format!("store.{k}.calls"))?;
            Some(StoreUse {
                kind: (*k).to_owned(),
                calls: calls as i64,
                time_ms: secs_ms(num(format!("store.{k}.time")).unwrap_or(0.0)),
                wait_ms: secs_ms(num(format!("store.{k}.wait")).unwrap_or(0.0)),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rows_store_use_is_shared_out_of_the_routes_time_and_bad_input_is_ignored() {
        let row: serde_json::Map<String, serde_json::Value> = serde_json::from_str(
            r#"{"postgresql_calls": 300, "postgresql_calls_max": 7, "postgresql_time_s": 6.0,
                "postgresql_wait_s": 2.0, "http_calls": 0, "http_wait_s": 0.0}"#,
        )
        .unwrap_or_default();
        // 100 requests, 10 s in all: 3 queries a request, 60 % in them,
        // 20 % waiting for a connection; no outgoing calls, no `http` entry.
        let got = read(&row, 100, 10_000);
        assert_eq!(got.len(), 1);
        let pg = got.first().cloned().unwrap_or_default();
        assert!(pg.calls_per_request > 2.9 && pg.calls_per_request < 3.1);
        assert!(pg.time_share > pg.wait_share && pg.wait_share > 0.0);
        let attrs = serde_json::json!({
            "store.postgresql.calls": 4, "store.postgresql.time": 0.5,
            "store.mongodb.calls": 9, "store.http.calls": "x"
        });
        let uses = exemplar_uses(Some(&attrs));
        assert_eq!(uses.len(), 1, "unknown kinds and non-numbers are left out");
        assert!(
            uses.iter()
                .all(|u| u.kind == "postgresql" && u.time_ms > 400.0)
        );
    }
}
