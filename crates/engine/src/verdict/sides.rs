//! What a side of a comparison is made of besides its sessions: the
//! server stats of the releases that ran in a period, and the stages of
//! the map's features.

use openlens_featuremap::{Feature, FeatureMap};

use super::Side;
use crate::dependencies::DependencyStat;
use crate::routes::RouteStat;
use crate::runtime::RuntimeStat;

/// The map's stages on `side`: its features in beta and those retiring,
/// in map order.
pub fn set_stages(side: &mut Side, m: &FeatureMap) {
    let keys = |keep: fn(&Feature) -> bool| -> Vec<String> {
        m.features
            .iter()
            .filter(|f| keep(f))
            .map(|f| f.key.clone())
            .collect()
    };
    side.beta = keys(Feature::is_beta);
    side.retiring = keys(Feature::is_retiring);
}

/// `into`'s server routes, runtime and outgoing dependencies: those of
/// `parts` together. They are measured per release, so a period takes them
/// from the releases that ran in it.
pub fn server_side(into: &mut Side, parts: &[Side]) {
    let mut routes: Vec<RouteStat> = Vec::new();
    let mut hosts: Vec<DependencyStat> = Vec::new();
    let mut runtime: Option<RuntimeStat> = None;
    for p in parts {
        for r in &p.routes {
            match routes.iter_mut().find(|x| x.name() == r.name()) {
                Some(x) => x.merge(r),
                None => routes.push(r.clone()),
            }
        }
        for h in &p.dependencies {
            match hosts.iter_mut().find(|x| x.host == h.host) {
                Some(x) => merge_host(x, h),
                None => hosts.push(h.clone()),
            }
        }
        if let Some(r) = &p.runtime {
            runtime = Some(match runtime {
                Some(mut x) => {
                    merge_runtime(&mut x, r);
                    x
                }
                None => r.clone(),
            });
        }
    }
    into.routes = routes;
    into.dependencies = hosts;
    into.runtime = runtime;
}

fn merge_host(a: &mut DependencyStat, b: &DependencyStat) {
    a.calls = a.calls.saturating_add(b.calls);
    a.errors = a.errors.saturating_add(b.errors);
    a.no_response = a.no_response.saturating_add(b.no_response);
    a.sum_ms = a.sum_ms.saturating_add(b.sum_ms);
    a.max_ms = a.max_ms.max(b.max_ms);
    if a.buckets.len() < b.buckets.len() {
        a.buckets.resize(b.buckets.len(), 0);
    }
    for (x, y) in a.buckets.iter_mut().zip(&b.buckets) {
        *x = x.saturating_add(*y);
    }
}

fn larger(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (x, y) => x.or(y),
    }
}

/// Restarts and hours added up (the restarts check is a rate per day),
/// the largest memory and event-loop delay kept: shown only.
fn merge_runtime(a: &mut RuntimeStat, b: &RuntimeStat) {
    a.starts = a.starts.saturating_add(b.starts);
    a.restarts = a.restarts.saturating_add(b.restarts);
    a.hours += b.hours;
    a.rss_max_bytes = a.rss_max_bytes.max(b.rss_max_bytes);
    a.heap_used_max_bytes = a.heap_used_max_bytes.max(b.heap_used_max_bytes);
    a.loop_delay_p50_ms = larger(a.loop_delay_p50_ms, b.loop_delay_p50_ms);
    a.loop_delay_p99_ms = larger(a.loop_delay_p99_ms, b.loop_delay_p99_ms);
}
