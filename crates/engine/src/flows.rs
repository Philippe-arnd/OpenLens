//! Feature flow (#224): how sessions move between the features of the
//! feature map, as a Sankey. Each session becomes its ordered features
//! (repeats collapsed), cut at [`DEPTH`] steps, and ends in *success*
//! (it reached a success event) or *exit*. A flow that starts at a chosen
//! feature counts the successes from its first use on: one before it is not
//! where that feature led. Per step, the widest [`WIDTH`] nodes are kept
//! and the rest fold into *Other*.

use std::collections::{BTreeMap, HashMap};

use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::whole::{ASK, whole};
use crate::{Filters, Result, int, lit, source, text};

/// Most steps shown.
pub const DEPTH: usize = 5;
/// Most nodes per step before folding into *Other*.
pub const WIDTH: usize = 8;
/// Node for a session that reached a success event.
pub const SUCCESS: &str = "✓ success";
/// Node for a session that ended without one.
pub const EXIT: &str = "exit";
/// Node for the folded rest of a step.
pub const OTHER: &str = "Other";

/// One link between two steps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FlowLink {
    /// Step of `from` (0-based); `to` is at `step + 1`.
    pub step: usize,
    /// Source node.
    pub from: String,
    /// Target node.
    pub to: String,
    /// Sessions that took it.
    pub sessions: i64,
}

/// A flow: nodes per step and the links between them.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Flow {
    /// Nodes of each step with their sessions, widest first.
    pub steps: Vec<Vec<(String, i64)>>,
    /// Links, widest first within a step.
    pub links: Vec<FlowLink>,
    /// Sessions in the flow.
    pub sessions: i64,
    /// Of which reached a success event.
    pub succeeded: i64,
    /// Only part of the 30 days' sessions were read, each of them whole:
    /// one read does not return more (#1184).
    pub partial: bool,
}

/// Which sessions and where they start.
#[derive(Debug, Clone, Default)]
pub struct FlowQuery {
    /// Start at the first use of this feature (otherwise the session's
    /// first feature).
    pub from: Option<String>,
    /// Only sessions that reached a success event, from the first use of
    /// `from` on.
    pub to_success: bool,
}

/// One session: its features in order, and how many of them it had used
/// when it last succeeded (none: it never did).
pub type Session = (Vec<String>, Option<usize>);

/// Fold sessions into a [`Flow`]. Pure, so it is tested without data.
#[must_use]
pub fn fold(sessions: &[Session], q: &FlowQuery) -> Flow {
    let mut paths: Vec<Vec<String>> = Vec::new();
    let mut succeeded = 0;
    for (features, won) in sessions {
        let (start, ok) = match &q.from {
            None => (0, won.is_some()),
            Some(from) => match features.iter().position(|f| f == from) {
                Some(i) => (i, won.is_some_and(|used| used > i)),
                None => continue,
            },
        };
        if q.to_success && !ok {
            continue;
        }
        let mut path: Vec<String> = Vec::new();
        for f in &features[start..] {
            if path.last() != Some(f) {
                path.push(f.clone());
            }
        }
        if path.is_empty() {
            continue;
        }
        path.truncate(DEPTH);
        path.push(if ok { SUCCESS } else { EXIT }.to_owned());
        if ok {
            succeeded += 1;
        }
        paths.push(path);
    }
    // Keep the widest nodes per step; others become *Other* (the end nodes
    // always stay).
    let steps = paths.iter().map(Vec::len).max().unwrap_or(0);
    let mut keep: Vec<Vec<String>> = Vec::new();
    for s in 0..steps {
        let mut count: HashMap<&str, i64> = HashMap::new();
        for p in &paths {
            if let Some(n) = p.get(s) {
                *count.entry(n.as_str()).or_default() += 1;
            }
        }
        let mut v: Vec<(&str, i64)> = count.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        keep.push(
            v.iter()
                .enumerate()
                .filter(|(i, (n, _))| *i < WIDTH || *n == SUCCESS || *n == EXIT)
                .map(|(_, (n, _))| (*n).to_owned())
                .collect(),
        );
    }
    for p in &mut paths {
        for (s, n) in p.iter_mut().enumerate() {
            if !keep[s].contains(n) {
                *n = OTHER.to_owned();
            }
        }
    }
    let mut nodes: Vec<BTreeMap<String, i64>> = vec![BTreeMap::new(); steps];
    let mut links: BTreeMap<(usize, String, String), i64> = BTreeMap::new();
    for p in &paths {
        for (s, n) in p.iter().enumerate() {
            *nodes[s].entry(n.clone()).or_default() += 1;
            if let Some(next) = p.get(s + 1) {
                *links.entry((s, n.clone(), next.clone())).or_default() += 1;
            }
        }
    }
    let mut out_links: Vec<FlowLink> = links
        .into_iter()
        .map(|((step, from, to), sessions)| FlowLink {
            step,
            from,
            to,
            sessions,
        })
        .collect();
    out_links.sort_by(|a, b| a.step.cmp(&b.step).then(b.sessions.cmp(&a.sessions)));
    Flow {
        steps: nodes
            .into_iter()
            .map(|m| {
                let mut v: Vec<(String, i64)> = m.into_iter().collect();
                v.sort_by(|a, b| {
                    let end = |n: &str| n == SUCCESS || n == EXIT;
                    end(&a.0)
                        .cmp(&end(&b.0))
                        .then(b.1.cmp(&a.1))
                        .then(a.0.cmp(&b.0))
                });
                v
            })
            .collect(),
        links: out_links,
        sessions: paths.len() as i64,
        succeeded,
        partial: false,
    }
}

/// The flow of the last 30 days (sessions with at least one feature; past
/// what one read returns, part of them, whole: [`Flow::partial`]).
pub async fn flows(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    fq: &FlowQuery,
) -> Result<Flow> {
    let q = &q.with_params(&f.params()?);
    let src = source(map);
    let w = f.clause(30)?;
    let successes: Vec<String> = map
        .map(|m| {
            m.features
                .iter()
                .filter_map(|x| x.success.clone())
                .collect()
        })
        .unwrap_or_default();
    let ok = if successes.is_empty() {
        "FALSE".to_owned()
    } else {
        format!(
            "event IN ({})",
            successes
                .iter()
                .map(|s| lit(s))
                .collect::<Result<Vec<_>>>()?
                .join(", ")
        )
    };
    let sql = format!(
        "SELECT session_id, feature, CASE WHEN {ok} THEN 1 ELSE 0 END AS ok FROM {src} \
         WHERE {w} AND session_id IS NOT NULL AND (feature IS NOT NULL OR {ok}) \
         ORDER BY session_id, timestamp LIMIT {ASK}"
    );
    let (rows, partial) = whole(q.sql(project, &sql).await?, "session_id");
    let mut sessions: Vec<Session> = Vec::new();
    let mut current: Option<String> = None;
    for r in &rows {
        let sid = text(r, "session_id");
        if sid != current {
            sessions.push((Vec::new(), None));
            current = sid;
        }
        let Some(last) = sessions.last_mut() else {
            continue;
        };
        if let Some(feat) = text(r, "feature") {
            last.0.push(feat);
        }
        if int(r, "ok") == 1 {
            last.1 = Some(last.0.len());
        }
    }
    Ok(Flow {
        partial,
        ..fold(&sessions, fq)
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// A session that succeeded at its last feature, or never.
    fn s(f: &[&str], ok: bool) -> Session {
        let features = f.iter().map(|x| (*x).to_owned()).collect();
        (features, ok.then_some(f.len()))
    }

    #[test]
    fn folds_repeats_ends_and_starts() {
        let data = vec![
            s(&["search", "search", "cart", "pay"], true),
            s(&["search", "cart"], false),
            s(&["home", "search"], false),
            s(&[], true),
        ];
        let f = fold(&data, &FlowQuery::default());
        assert_eq!((f.sessions, f.succeeded), (3, 1));
        assert_eq!(f.steps[0], vec![("search".into(), 2), ("home".into(), 1)]);
        assert!(f.links.contains(&FlowLink {
            step: 2,
            from: "pay".into(),
            to: SUCCESS.into(),
            sessions: 1
        }));
        assert!(f.links.contains(&FlowLink {
            step: 1,
            from: "cart".into(),
            to: EXIT.into(),
            sessions: 1
        }));
        let after = fold(
            &data,
            &FlowQuery {
                from: Some("cart".into()),
                to_success: false,
            },
        );
        assert_eq!(after.sessions, 2);
        assert_eq!(after.steps[0], vec![("cart".into(), 2)]);
        let won = fold(
            &data,
            &FlowQuery {
                from: None,
                to_success: true,
            },
        );
        assert_eq!((won.sessions, won.succeeded), (1, 1));
    }

    #[test]
    fn folds_narrow_nodes_into_other_and_cuts_depth() {
        let mut data = Vec::new();
        for i in 0..12 {
            let k = format!("f{i}");
            for _ in 0..(12 - i) {
                data.push((
                    vec![
                        k.clone(),
                        "a".into(),
                        "b".into(),
                        "c".into(),
                        "d".into(),
                        "e".into(),
                        "g".into(),
                    ],
                    None,
                ));
            }
        }
        let f = fold(&data, &FlowQuery::default());
        assert_eq!(f.steps[0].len(), WIDTH + 1, "8 kept + Other");
        assert!(f.steps[0].iter().any(|(n, _)| n == OTHER));
        assert_eq!(f.steps.len(), DEPTH + 1, "5 steps + the end");
    }

    /// What a session did before the feature the flow starts at is not
    /// where that feature led it.
    #[tokio::test]
    async fn a_success_before_the_start_is_not_one_of_the_flow() {
        use crate::whole::tests::{engine, event};
        let map = "features:\n  - key: join\n    name: Join\n    success: joined\n  \
                   - key: export\n    name: Export\n    success: exported\n";
        let map = openlens_featuremap::parse(map).map.unwrap();
        let session = |user: &str, steps: &[(&str, &str)]| {
            (0..)
                .zip(steps)
                .map(|(i, (name, feature))| {
                    let mut e = event(user, user, name);
                    e.uuid = format!("{user}-{i}");
                    e.feature = Some((*feature).to_owned());
                    e.timestamp += chrono::Duration::seconds(i);
                    e
                })
                .collect::<Vec<_>>()
        };
        let mut all = session("ann", &[("joined", "join"), ("$click", "export")]);
        all.extend(session(
            "bob",
            &[("joined", "join"), ("exported", "export")],
        ));
        let (_dir, q) = engine(&all, 100);
        let read = async |from: Option<&str>, to_success| {
            let from = from.map(str::to_owned);
            let asked = FlowQuery { from, to_success };
            let f = flows(&q, "p", Some(&map), &Filters::default(), &asked).await;
            f.map(|f| (f.sessions, f.succeeded)).unwrap()
        };
        assert_eq!(read(None, false).await, (2, 2));
        assert_eq!(read(Some("export"), false).await, (2, 1));
        assert_eq!(read(Some("export"), true).await, (1, 1));
    }

    /// Past the engine's rows, the last session read is not shown as one
    /// that stopped half-way (#1184).
    #[tokio::test]
    async fn a_cut_read_leaves_out_the_session_read_in_part_and_says_so() {
        use crate::whole::tests::{engine, event};
        let all: Vec<_> = (0..4)
            .flat_map(|i| {
                [("cart", 0), ("pay", 1)].map(|(key, after)| {
                    let mut e = event(&format!("u{i}"), &format!("s{i}"), key);
                    e.feature = Some(key.into());
                    e.timestamp += chrono::Duration::seconds(after);
                    e
                })
            })
            .collect();
        for (max_rows, sessions, partial) in [(100, 4, false), (5, 2, true)] {
            let (_dir, q) = engine(&all, max_rows);
            let f = Filters::default();
            let flow = flows(&q, "p", None, &f, &FlowQuery::default())
                .await
                .unwrap();
            assert_eq!((flow.sessions, flow.partial), (sessions, partial));
            // Every session read went on from the cart to the payment.
            assert_eq!(flow.steps[1], vec![("pay".to_owned(), sessions)]);
        }
    }
}
