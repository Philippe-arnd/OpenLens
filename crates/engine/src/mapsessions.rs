//! What each session did with the features of the map, last 30 days
//! (#283): the input of the split, merge and step order suggestions (the
//! relations are added up in SQL, `mapdays`, #483). One bounded read, like
//! `flows.rs`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;

use crate::{Filters, Result, source, text};

/// Rows read at most (one per session, feature and page or event). The
/// engine may cut a read before: see [`whole_before`].
const MAX_ROWS: usize = 300_000;

/// One feature inside one session.
#[derive(Debug, Clone, Default)]
pub struct Visit {
    /// When the session first used it (seconds since the epoch).
    pub first: f64,
    /// Pages (as route patterns, starting with `/`) and the app's own
    /// events (names) seen with it, each with its first time.
    pub units: BTreeMap<String, f64>,
}

/// One session.
#[derive(Debug, Clone, Default)]
pub struct Session {
    /// Who.
    pub user: String,
    /// Feature key → its visit.
    pub features: BTreeMap<String, Visit>,
    /// Success events (of any feature) that fired in the session.
    pub successes: BTreeSet<String>,
}

/// Session id → what it did.
pub type Sessions = HashMap<String, Session>;

/// Read the sessions of the last 30 days that used a feature.
pub(crate) async fn load(
    q: &QueryEngine,
    project: &str,
    m: &FeatureMap,
    f: &Filters,
) -> Result<Sessions> {
    let src = source(Some(m));
    let w30 = f.clause(30)?;
    let units = format!(
        "SELECT session_id, min(distinct_id) AS who, feature, \
         CASE WHEN event = '$pageview' THEN path WHEN event NOT LIKE '$%' THEN event END AS unit, \
         date_part('epoch', min(timestamp)) AS t \
         FROM {src} WHERE {w30} AND feature IS NOT NULL AND session_id IS NOT NULL \
         GROUP BY session_id, feature, 4 ORDER BY session_id LIMIT {MAX_ROWS}"
    );
    let successes: Vec<String> = m
        .features
        .iter()
        .filter_map(|x| x.success.as_deref())
        .filter_map(|s| crate::lit(s).ok())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut out = Sessions::new();
    let read = q.sql(project, &units).await?;
    let mut cuts = vec![whole_before(&read)];
    for r in &read.rows {
        let (Some(sid), Some(feat)) = (text(r, "session_id"), text(r, "feature")) else {
            continue;
        };
        let t = r
            .get("t")
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.0);
        let s = out.entry(sid).or_default();
        if s.user.is_empty() {
            s.user = text(r, "who").unwrap_or_default();
        }
        let v = s.features.entry(feat).or_insert_with(|| Visit {
            first: t,
            units: BTreeMap::new(),
        });
        v.first = v.first.min(t);
        if let Some(u) = text(r, "unit") {
            let u = if u.starts_with('/') {
                crate::maphealth::route_for(&u)
            } else {
                u
            };
            let e = v.units.entry(u).or_insert(t);
            *e = e.min(t);
        }
    }
    if !successes.is_empty() && !out.is_empty() {
        let sql = format!(
            "SELECT session_id, event FROM {src} WHERE {w30} AND session_id IS NOT NULL \
             AND event IN ({}) GROUP BY 1, 2 ORDER BY session_id LIMIT {MAX_ROWS}",
            successes.join(", ")
        );
        let read = q.sql(project, &sql).await?;
        cuts.push(whole_before(&read));
        for r in &read.rows {
            if let (Some(sid), Some(e)) = (text(r, "session_id"), text(r, "event"))
                && let Some(s) = out.get_mut(&sid)
            {
                s.successes.insert(e);
            }
        }
    }
    for cut in cuts.into_iter().flatten() {
        out.retain(|sid, _| *sid < cut);
    }
    Ok(out)
}

/// Where a read in session order was cut: only the sessions before this
/// one have all their rows. None when nothing was cut. A session read in
/// part would seem not to have used, or not to have finished, what it did.
fn whole_before(r: &openlens_query::QueryResult) -> Option<String> {
    (r.truncated || r.rows.len() >= MAX_ROWS)
        .then(|| r.rows.last().and_then(|x| text(x, "session_id")))
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_read_the_engine_cuts_keeps_whole_sessions_only() {
        use openlens_storage::{FlushPolicy, Writer};
        let dir = tempfile::tempdir().unwrap();
        let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
        let ts = chrono::Utc::now() - chrono::Duration::hours(1);
        let page = |i: usize, key: &str| openlens_event::Event {
            uuid: format!("{key}-{i}"),
            project: "p".into(),
            event: "$pageview".into(),
            distinct_id: format!("u{i}"),
            session_id: Some(format!("s{i}")),
            timestamp: ts,
            received_at: ts,
            url: None,
            path: Some(format!("/{key}")),
            feature: Some(key.into()),
            role: None,
            account: None,
            plan: None,
            environment: "production".into(),
            release: None,
            flags: None,
            properties: "{}".into(),
        };
        let all: Vec<_> = (0..4)
            .flat_map(|i| [page(i, "cart"), page(i, "pay")])
            .collect();
        w.append(&all).unwrap();
        w.flush().unwrap();
        let map = openlens_featuremap::parse(
            "features:\n  - key: cart\n    name: Cart\n    entry: { routes: ['/cart'] }\n  - key: pay\n    name: Pay\n    entry: { routes: ['/pay'] }\n",
        )
        .map
        .unwrap();
        let read = async |max_rows: usize| {
            let limits = openlens_query::Limits {
                max_rows,
                ..openlens_query::Limits::default()
            };
            let q = QueryEngine::new(dir.path(), limits);
            let f = Filters::default();
            let q = q.with_params(&f.params().unwrap());
            load(&q, "p", &map, &f).await.unwrap()
        };
        assert_eq!(read(100).await.len(), 4);
        // Five rows: two whole sessions, and half of the third.
        let cut = read(5).await;
        assert_eq!(cut.len(), 2);
        assert!(cut.values().all(|s| s.features.len() == 2), "{cut:?}");
    }
}
