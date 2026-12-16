//! Which features a server route is a key action of (#594, #999): the
//! map's `server:` entries, every feature that claims a route, the most
//! used first when several share it.

use std::collections::HashMap;

use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;

use super::RouteStat;
use crate::{int, text};

/// `GET /api/login` → the features whose key action it is, from the map's
/// `server:` entries: every feature that claims it, in map order, each
/// once (#999: a REST update route often serves several features).
#[must_use]
pub fn key_actions(map: Option<&FeatureMap>) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for f in map.map(|m| m.features.as_slice()).unwrap_or_default() {
        for r in &f.server {
            let list = out.entry(normalize(r)).or_default();
            if !list.contains(&f.key) {
                list.push(f.key.clone());
            }
        }
    }
    out
}

/// Days of feature uses that rank the features sharing a route (#999),
/// the map health's own period.
pub const USES_DAYS: i64 = 30;

/// Each shared route's features, the most used first by `uses` (events
/// per feature); a tie keeps map order, so the result is deterministic.
pub fn rank(keys: &mut HashMap<String, Vec<String>>, uses: &HashMap<String, i64>) {
    for list in keys.values_mut().filter(|l| l.len() > 1) {
        // A stable sort: equal uses keep their map order.
        list.sort_by_key(|f| std::cmp::Reverse(uses.get(f).copied().unwrap_or(0)));
    }
}

/// [`key_actions`] with each shared route's features ranked by their uses
/// over the last [`USES_DAYS`] days ([`rank`]): one grouped query, run only
/// when some route is shared. When it fails, map order stays.
pub async fn ranked_key_actions(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
) -> HashMap<String, Vec<String>> {
    let mut keys = key_actions(map);
    if keys.values().all(|l| l.len() < 2) {
        return keys;
    }
    let since = (chrono::Utc::now() - chrono::Duration::days(USES_DAYS)).format("%Y-%m-%d");
    let sql = format!(
        "SELECT feature, count(*) AS n FROM {} WHERE date >= '{since}' AND feature IS NOT NULL GROUP BY feature",
        crate::source(map)
    );
    if let Ok(r) = q.sql(project, &sql).await {
        let uses: HashMap<String, i64> = r
            .rows
            .iter()
            .filter_map(|x| Some((text(x, "feature")?, int(x, "n"))))
            .collect();
        rank(&mut keys, &uses);
    }
    keys
}

/// Set `s`'s [`RouteStat::key_of`] and [`RouteStat::shared_with`] from
/// `keys`.
pub fn assign(s: &mut RouteStat, keys: &HashMap<String, Vec<String>>) {
    let mut list = keys.get(&s.name()).cloned().unwrap_or_default().into_iter();
    s.key_of = list.next();
    s.shared_with = list.collect();
}

/// `post  /api/x` → `POST /api/x`.
pub(super) fn normalize(r: &str) -> String {
    let mut it = r.split_whitespace();
    match (it.next(), it.next()) {
        (Some(m), Some(p)) => format!("{} {p}", m.to_uppercase()),
        (Some(p), None) => p.to_owned(),
        _ => String::new(),
    }
}
