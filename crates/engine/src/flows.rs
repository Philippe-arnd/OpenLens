//! Feature flow (#224): how sessions move between the features of the
//! feature map, as a Sankey. Each session becomes its ordered features
//! (repeats collapsed), cut at [`DEPTH`] steps, and ends in *success*
//! (it reached a success event) or *exit*. A flow that starts at a chosen
//! feature counts the successes from its first use on: one before it is not
//! where that feature led. Per step, the widest [`WIDTH`] nodes are kept
//! and the rest fold into *Other*. A session with more features than that
//! ends in *goes on*: it did not stop there (#1440).
//!
//! [`Flow::paths`] counts how the sessions start, over their whole path.

use std::collections::{BTreeMap, HashMap, HashSet};

use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::accounts::MIN_USERS;
use crate::keylist::among;
use crate::whole::{ASK, whole};
use crate::{Filters, PagePeriod, Result, int, source, text};

/// Most steps shown.
pub const DEPTH: usize = 5;
/// Most nodes per step before folding into *Other*.
pub const WIDTH: usize = 8;
/// Node for a session that reached a success event.
pub const SUCCESS: &str = "✓ success";
/// Node for a session that ended without one.
pub const EXIT: &str = "exit";
/// Node for a session with more than [`DEPTH`] features, and no success.
pub const GOES_ON: &str = "goes on";
/// Lengths of the starts counted in [`Flow::paths`], in features.
const STARTS: [usize; 2] = [2, 3];
/// Starts given, at most.
pub const PATHS: usize = 10;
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

/// How sessions start: their first features, in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Start {
    /// 2 or 3 features.
    pub features: Vec<String>,
    /// Sessions that start with them, those that went on included: a longer
    /// start never has more of them than the shorter one it begins with.
    pub sessions: i64,
    /// The people of these sessions. With anonymous users, those of an
    /// average day.
    pub people: i64,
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
    /// Only part of the period's sessions were read, each of them whole:
    /// one read does not return more (#1184).
    pub partial: bool,
    /// The most taken starts of these sessions, 2 or 3 features long, the
    /// most sessions first; the shorter first when equal.
    pub paths: Vec<Start>,
    /// Starts left out because fewer than 3 people took them.
    pub paths_left_out: usize,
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

/// The features of `session` in the flow `q` asks, repeats collapsed, and
/// whether it succeeded; none when it is not in that flow.
fn path_of((features, won): &Session, q: &FlowQuery) -> Option<(Vec<String>, bool)> {
    let (start, ok) = match &q.from {
        None => (0, won.is_some()),
        Some(from) => {
            let i = features.iter().position(|f| f == from)?;
            (i, won.is_some_and(|used| used > i))
        }
    };
    if q.to_success && !ok {
        return None;
    }
    let mut path = features[start..].to_vec();
    path.dedup();
    (!path.is_empty()).then_some((path, ok))
}

/// The starts of `sessions` in the flow `q` asks, and how many are left out.
/// `who`: the person of each session; `people`: how many a number of them is.
fn starts(
    sessions: &[Session],
    who: &[String],
    q: &FlowQuery,
    people: impl Fn(i64) -> i64,
) -> (Vec<Start>, usize) {
    let mut taken: HashMap<Vec<String>, (i64, HashSet<&str>)> = HashMap::new();
    for (session, person) in sessions.iter().zip(who) {
        let Some((path, _)) = path_of(session, q) else {
            continue;
        };
        for start in STARTS.iter().filter_map(|n| path.get(..*n)) {
            let (n, by) = taken.entry(start.to_vec()).or_default();
            *n += 1;
            by.insert(person);
        }
    }
    let all = taken.len();
    let mut out: Vec<Start> = taken
        .into_iter()
        .map(|(features, (sessions, by))| Start {
            features,
            sessions,
            people: people(by.len() as i64),
        })
        .filter(|s| s.people >= MIN_USERS)
        .collect();
    let left_out = all - out.len();
    out.sort_by(|a, b| {
        (b.sessions.cmp(&a.sessions))
            .then(a.features.len().cmp(&b.features.len()))
            .then(a.features.cmp(&b.features))
    });
    out.truncate(PATHS);
    (out, left_out)
}

/// Fold sessions into a [`Flow`]. Pure, so it is tested without data.
#[must_use]
pub fn fold(sessions: &[Session], q: &FlowQuery) -> Flow {
    let mut paths: Vec<Vec<String>> = Vec::new();
    let mut succeeded = 0;
    for session in sessions {
        let Some((mut path, ok)) = path_of(session, q) else {
            continue;
        };
        let end = match (ok, path.len() > DEPTH) {
            (true, _) => SUCCESS,
            (false, true) => GOES_ON,
            (false, false) => EXIT,
        };
        path.truncate(DEPTH);
        path.push(end.to_owned());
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
                .filter(|(i, (n, _))| *i < WIDTH || is_end(n))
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
                    is_end(&a.0)
                        .cmp(&is_end(&b.0))
                        .then(b.1.cmp(&a.1))
                        .then(a.0.cmp(&b.0))
                });
                v
            })
            .collect(),
        links: out_links,
        sessions: paths.len() as i64,
        succeeded,
        ..Flow::default()
    }
}

/// Whether the node `n` is where sessions end, and not a feature.
fn is_end(n: &str) -> bool {
    [SUCCESS, EXIT, GOES_ON].contains(&n)
}

/// The flow of `period` (sessions with at least one feature; past what one
/// read returns, part of them, whole: [`Flow::partial`]).
///
/// # Errors
/// A failed query, or a filter that is not acceptable.
pub async fn flows(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    (f, period): (&Filters, &PagePeriod),
    fq: &FlowQuery,
) -> Result<Flow> {
    let q = &q.with_params(&f.params()?);
    let src = source(map);
    let w = period.clause(f)?;
    let successes: Vec<String> = map
        .map(|m| {
            m.features
                .iter()
                .filter_map(|x| x.success.clone())
                .collect()
        })
        .unwrap_or_default();
    let ok = among("event", successes.iter().map(String::as_str))?;
    let sql = format!(
        "SELECT session_id, on_day(distinct_id, timestamp) AS person, feature, \
                CASE WHEN {ok} THEN 1 ELSE 0 END AS ok FROM {src} \
         WHERE {w} AND session_id IS NOT NULL AND (feature IS NOT NULL OR {ok}) \
         ORDER BY session_id, timestamp LIMIT {ASK}"
    );
    let (rows, partial) = whole(q.sql(project, &sql).await?, "session_id");
    let daily = q.daily(project).await?;
    let mut sessions: Vec<Session> = Vec::new();
    let mut who: Vec<String> = Vec::new();
    let mut current: Option<String> = None;
    for r in &rows {
        let sid = text(r, "session_id");
        if sid != current {
            sessions.push((Vec::new(), None));
            who.push(text(r, "person").unwrap_or_default());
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
    let mean = |n| period.span().mean(daily, n);
    let (paths, paths_left_out) = starts(&sessions, &who, fq, mean);
    Ok(Flow {
        partial,
        paths,
        paths_left_out,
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

    /// A session with more features than the flow has steps did not stop at
    /// the last one shown (#1440).
    #[test]
    fn a_session_cut_at_the_last_step_goes_on() {
        let five = ["a", "b", "c", "d", "e"];
        let seven = ["a", "b", "c", "d", "e", "f", "g"];
        let f = fold(&[s(&five, false), s(&seven, false)], &FlowQuery::default());
        let mut ends = f.steps[DEPTH].clone();
        ends.sort();
        assert_eq!(ends, [(EXIT.to_owned(), 1), (GOES_ON.to_owned(), 1)]);
        // One that succeeded further on reached its success all the same.
        let f = fold(&[s(&seven, true)], &FlowQuery::default());
        assert_eq!(f.steps[DEPTH], [(SUCCESS.to_owned(), 1)]);
    }

    #[test]
    fn a_longer_start_never_has_more_sessions_than_a_shorter_one() {
        let data = [
            s(&["a", "a", "b", "c", "d"], false),
            s(&["a", "b", "c"], true),
            s(&["a", "b", "c"], false),
            s(&["a", "b"], false),
            s(&["b", "a"], false),
            s(&["a"], false),
        ];
        let who = ["u1", "u2", "u3", "u3", "u4", "u5"].map(str::to_owned);
        let (paths, left_out) = starts(&data, &who, &FlowQuery::default(), |n| n);
        let start = |features: &[&str], sessions, people| Start {
            features: features.iter().map(|f| (*f).to_owned()).collect(),
            sessions,
            people,
        };
        // One person went from b to a: left out, and said to be.
        assert_eq!(left_out, 1);
        assert_eq!(
            paths,
            [start(&["a", "b"], 4, 3), start(&["a", "b", "c"], 3, 3)]
        );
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
            let f = Filters::default();
            let period = f.period(&q, "p", 30).await.unwrap();
            let f = flows(&q, "p", Some(&map), (&f, &period), &asked).await;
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
            let period = f.period(&q, "p", 30).await.unwrap();
            let flow = flows(&q, "p", None, (&f, &period), &FlowQuery::default())
                .await
                .unwrap();
            assert_eq!((flow.sessions, flow.partial), (sessions, partial));
            // Every session read went on from the cart to the payment.
            assert_eq!(flow.steps[1], vec![("pay".to_owned(), sessions)]);
        }
    }
}
