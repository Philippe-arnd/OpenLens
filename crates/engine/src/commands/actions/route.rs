//! What a ticket about a route over weeks says: its numbers, whatever they
//! are (#771, D-121, D-253).

use super::Finding;
use crate::routes::RouteStat;
use crate::routes::drift::{BEFORE_FROM_DAYS, BEFORE_TO_DAYS, Drift, RECENT_DAYS};

/// Outgoing hosts a ticket names, the most called first.
const MAX_HOSTS: usize = 5;

/// A route over weeks (#771, D-121) in `env` (pure).
#[must_use]
pub fn from_drift(pid: &str, env: &str, d: &Drift) -> Finding {
    let (r, b) = (&d.recent, &d.before);
    let name = r.name();
    let mut evidence = vec![format!(
        "p95 {:.0} → {:.0} ms, mean {:.0} → {:.0} ms, {} → {} requests (days {}–{} ago, then the last {} days)",
        b.p95(),
        r.p95(),
        b.mean_ms(),
        r.mean_ms(),
        b.requests,
        r.requests,
        BEFORE_TO_DAYS + 1,
        BEFORE_FROM_DAYS,
        RECENT_DAYS,
    )];
    // Every feature sharing the route is named (#999).
    let features = if r.shared_with.is_empty() {
        "its feature"
    } else {
        "its features"
    };
    evidence.push(match (r.key_names(), d.touched_by.is_empty()) {
        (Some(f), true) => format!(
            "{} releases in between, none touched the code of {features} {f}.",
            d.releases_between
        ),
        (Some(f), false) => format!(
            "{} releases in between; these touched the code of {features} {f}: {}.",
            d.releases_between,
            d.touched_by.join(", ")
        ),
        (None, _) => format!(
            "{} releases in between; its feature is not known (declare the route under `server:` in the feature map).",
            d.releases_between
        ),
    });
    evidence.push(if d.dependencies.is_empty() {
        "Outgoing calls: no host was called in both periods.".into()
    } else {
        let left_out = d.dependencies.len().saturating_sub(MAX_HOSTS);
        let mut hosts: Vec<String> = d
            .dependencies
            .iter()
            .take(MAX_HOSTS)
            .map(|c| {
                format!(
                    "{} p95 {:.0} → {:.0} ms, failures {:.1}% → {:.1}% ({} → {} calls)",
                    c.host,
                    c.previous_p95_ms,
                    c.p95_ms,
                    c.previous_error_rate * 100.0,
                    c.error_rate * 100.0,
                    c.previous_calls,
                    c.calls
                )
            })
            .collect();
        if left_out > 0 {
            hosts.push(format!("{left_out} more hosts"));
        }
        format!("Outgoing calls, most calls first: {}.", hosts.join("; "))
    });
    evidence.push(d.runtime.line());
    let mut links = vec![format!("/p/{pid}/errors")];
    if let Some(x) = &r.slowest {
        evidence.push(format!(
            "Slowest recent request: {:.0} ms at {}",
            x.ms, x.time
        ));
        if let Some(sid) = x.session_id.as_ref().filter(|_| x.replay) {
            links.push(format!("/p/{pid}/replays/{sid}"));
        }
    }
    evidence.push(stores_line(r, b));
    evidence.push(
        "What can slow a route down: data growth or a missing index, contention, an outgoing call, \
         or code when releases touched the feature."
            .into(),
    );
    Finding {
        kind: "route".into(),
        subject: format!("{env}:{name}"),
        title: format!("{name} over weeks: p95 {:.0} → {:.0} ms", b.p95(), r.p95()),
        evidence,
        links,
        priority: None,
        written: None,
        app_outcomes: Vec::new(),
    }
}

/// Where the route's time goes in data stores (#772), recent against
/// earlier, or how to measure it.
fn stores_line(recent: &RouteStat, before: &RouteStat) -> String {
    if recent.stores.is_empty() {
        return "Data stores: not measured (the Node SDK's instrumentPg(pool) and captureOutgoing() add it)."
            .into();
    }
    let parts: Vec<String> = recent
        .stores
        .iter()
        .map(|s| {
            let was = before.stores.iter().find(|b| b.kind == s.kind);
            let mut line = format!(
                "{}: {:.0}% of the time{}, {:.1} calls per request{}",
                s.kind,
                s.time_share * 100.0,
                was.map_or_else(String::new, |b| format!(
                    " (was {:.0}%)",
                    b.time_share * 100.0
                )),
                s.calls_per_request,
                was.map_or_else(String::new, |b| format!(
                    " (was {:.1})",
                    b.calls_per_request
                )),
            );
            if s.wait_ms > 0.0 {
                line.push_str(&format!(
                    ", {:.0}% waiting for a connection{}",
                    s.wait_share * 100.0,
                    was.map_or_else(String::new, |b| format!(
                        " (was {:.0}%)",
                        b.wait_share * 100.0
                    )),
                ));
            }
            line
        })
        .collect();
    format!("Data stores: {}.", parts.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routes::StoreStat;
    use crate::routes::drift::RuntimeMove;

    fn drift(key: Option<&str>, stores: Vec<StoreStat>) -> Drift {
        let stat = |ms: i64| RouteStat {
            method: "GET".into(),
            route: "/api/x".into(),
            requests: 100,
            sum_ms: ms * 100,
            key_of: key.map(str::to_owned),
            stores: stores.clone(),
            ..RouteStat::default()
        };
        Drift {
            recent: stat(800),
            before: stat(200),
            releases_between: 3,
            touched_by: Vec::new(),
            dependencies: Vec::new(),
            runtime: RuntimeMove::default(),
        }
    }

    #[test]
    fn measured_stores_replace_the_hint() {
        let plain = from_drift("p", "production", &drift(None, Vec::new()));
        let unmeasured = |f: &Finding| {
            f.evidence
                .iter()
                .any(|e| e.starts_with("Data stores: not measured"))
        };
        assert!(unmeasured(&plain));
        let pg = StoreStat {
            kind: "postgresql".into(),
            calls: 300,
            time_ms: 60_000.0,
            ..StoreStat::default()
        };
        let measured = from_drift("p", "production", &drift(None, vec![pg]));
        assert!(measured.evidence.iter().any(|e| e.contains("postgresql")));
        assert!(!unmeasured(&measured));
    }

    /// The outgoing hosts are given whatever they did (D-253), the most
    /// called first, and those past the list are counted.
    #[test]
    fn the_outgoing_hosts_are_given_in_numbers() {
        use crate::dependencies::Compared;
        let mut d = drift(None, Vec::new());
        d.dependencies = (0..7)
            .map(|i| Compared {
                host: format!("h{i}.example"),
                calls: 10,
                previous_calls: 12,
                p95_ms: 100.0,
                previous_p95_ms: 100.0,
                ..Compared::default()
            })
            .collect();
        let f = from_drift("p", "production", &d);
        let said = f
            .evidence
            .iter()
            .find(|e| e.starts_with("Outgoing calls"))
            .cloned()
            .unwrap_or_default();
        assert!(said.contains("h0.example p95 100 → 100 ms"), "{said}");
        assert!(said.contains("12 → 10 calls") && said.contains("2 more hosts"));
    }
}
