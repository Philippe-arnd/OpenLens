//! `server:` routes several features claim (#999): an `info` finding each.

use std::collections::{BTreeMap, HashMap};

use openlens_featuremap::FeatureMap;

use super::{FeatureHealth, Finding, Numbers, finding};

/// A `server:` route several features claim (#999): fine, a REST update
/// route often serves several features, but its route checks and alerts
/// name all of them, and it counts once, toward the most used.
pub(super) fn shared_routes(m: &FeatureMap, rows: &[FeatureHealth]) -> Vec<Finding> {
    let mut out = Vec::new();
    let uses: HashMap<String, i64> = rows.iter().map(|r| (r.key.clone(), r.uses)).collect();
    let mut keys = crate::routes::key_actions(Some(m));
    crate::routes::rank(&mut keys, &uses);
    let shared: BTreeMap<String, Vec<String>> =
        keys.into_iter().filter(|(_, fs)| fs.len() > 1).collect();
    for (route, fs) in shared {
        let n: i64 = fs.iter().filter_map(|f| uses.get(f)).sum();
        let listed = fs
            .iter()
            .map(|f| format!("`{f}`"))
            .collect::<Vec<_>>()
            .join(", ");
        out.push(finding(
            ("shared_route", "info"),
            fs.first().map(String::as_str),
            format!(
                "`{route}` is a key action of {} features: {listed}; fine for a route that serves several features, and its route checks name all of them",
                fs.len()
            ),
            format!("{n} events in 30 days of the features that share it"),
            Numbers::count(n),
            fs.first().map(|first| {
                format!(
                    "# Nothing to change when the route serves all of them. To name one only,\n# keep the route under that feature's `server:` alone:\n- key: {first}\n  server: [\"{route}\"]"
                )
            }),
            n,
        ));
    }
    out
}
