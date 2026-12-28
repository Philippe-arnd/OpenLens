//! How each feature is cut, and the order of its steps (#283), measured
//! on what sessions did: candidates with their numbers (#1149, D-218), not
//! findings. They do not lower the map's score, and nothing says a feature
//! should be split or merged: the owner or their agent decides.
//!
//! - `split`: the feature's pages and events fall into two or more groups
//!   that sessions do not mix (pages used together in fewer than 10% of
//!   the smaller one's sessions). Pages used by more than 80% of its
//!   sessions (a shared entry page) are left out of the grouping. Its
//!   share is the second group's, of the feature's sessions.
//! - `merge`: two features used in the same sessions. Its share is the
//!   sessions that use both, of those that use either.
//! - `step_order`: two consecutive declared `steps`. Its share is the
//!   sessions that did the second one first, of those that did both.
//!
//! Each kind lists its [`MAX_PER_KIND`] highest, by the low end of the
//! share's 95% interval: a small sample does not come first by luck.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use openlens_featuremap::{Feature, FeatureMap};
use serde::Serialize;

use crate::maphealth::key_for;
use crate::mapsessions::Sessions;
use crate::relations::Relation;

/// Units used by more than this share of the sessions are shared entry points.
const SHARED_SHARE: f64 = 0.8;
/// Two units belong together when this share of the smaller one's
/// sessions use both.
const LINK_SHARE: f64 = 0.1;
/// Units of one feature grouped at most (the most used).
const MAX_UNITS: usize = 20;
/// Groups of one feature listed at most (the most sessions first).
const MAX_GROUPS: usize = 5;
/// Candidates listed per kind.
pub const MAX_PER_KIND: usize = 10;

/// One group of a feature's pages and events.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UnitGroup {
    /// Its pages and events, the most used first.
    pub units: Vec<String>,
    /// Sessions that used one of them.
    pub sessions: i64,
    /// Their people.
    pub users: i64,
    /// Of the feature's sessions.
    pub share: f64,
}

/// One change of the map's shape to weigh, with its numbers.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shape {
    /// `split`, `merge` or `step_order`.
    pub kind: &'static str,
    /// The feature.
    pub feature: String,
    /// The feature it would be merged with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub with: Option<String>,
    /// What `share` is, in words.
    pub measure: String,
    /// The share, 0 to 1.
    pub share: f64,
    /// Its 95% interval.
    pub interval: Option<(f64, f64)>,
    /// The sessions it is taken of.
    pub sessions: i64,
    /// The people of those sessions (a merge: of the less used feature).
    pub users: i64,
    /// A split's groups, the most sessions first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<UnitGroup>,
    /// The YAML that would make the change, to adapt.
    pub change: String,
}

/// The low end of the interval of `k` of `n`, for the order.
fn low(k: i64, n: i64) -> f64 {
    crate::stats::wilson(k, n).map_or(0.0, |(low, _)| low)
}

/// The candidates of `m` on `sessions`, and how many were left out.
#[must_use]
pub fn candidates(
    m: &FeatureMap,
    sessions: &Sessions,
    relations: &[Relation],
) -> (Vec<Shape>, usize) {
    let mut out = Vec::new();
    let mut left_out = 0;
    let mut add = |mut list: Vec<Shape>, more: usize| {
        let of = |x: &Shape| x.interval.map_or(0.0, |(low, _)| low);
        list.sort_by(|a, b| {
            of(b)
                .total_cmp(&of(a))
                .then(b.sessions.cmp(&a.sessions))
                .then_with(|| (&a.feature, &a.with).cmp(&(&b.feature, &b.with)))
        });
        left_out += more + list.len().saturating_sub(MAX_PER_KIND);
        list.truncate(MAX_PER_KIND);
        out.extend(list);
    };
    add(
        m.features
            .iter()
            .filter_map(|f| split(f, sessions))
            .collect(),
        0,
    );
    let (merges, more) = merge(m, sessions, relations);
    add(merges, more);
    add(
        m.features
            .iter()
            .flat_map(|f| step_order(f, sessions))
            .collect(),
        0,
    );
    (out, left_out)
}

fn split(f: &Feature, sessions: &Sessions) -> Option<Shape> {
    // Unit → sessions (indexes) that used it with this feature.
    let mut by_unit: BTreeMap<&str, BTreeSet<usize>> = BTreeMap::new();
    let mut users: Vec<&str> = Vec::new();
    for s in sessions.values() {
        let Some(v) = s.features.get(&f.key) else {
            continue;
        };
        let i = users.len();
        users.push(s.user.as_str());
        for u in v.units.keys() {
            by_unit.entry(u.as_str()).or_default().insert(i);
        }
    }
    let n = users.len();
    let mut units: Vec<(&str, BTreeSet<usize>)> = by_unit
        .into_iter()
        .filter(|(_, s)| (s.len() as f64) <= SHARED_SHARE * n as f64)
        .collect();
    units.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(b.0)));
    units.truncate(MAX_UNITS);
    // Union-find over the units.
    let mut parent: Vec<usize> = (0..units.len()).collect();
    fn root(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    for i in 0..units.len() {
        for j in i + 1..units.len() {
            let both = units[i].1.intersection(&units[j].1).count();
            let small = units[i].1.len().min(units[j].1.len());
            if small > 0 && both as f64 >= LINK_SHARE * small as f64 {
                let (a, b) = (root(&mut parent, i), root(&mut parent, j));
                parent[a] = b;
            }
        }
    }
    let mut groups: BTreeMap<usize, (Vec<&str>, BTreeSet<usize>)> = BTreeMap::new();
    for (i, (u, s)) in units.iter().enumerate() {
        let g = groups.entry(root(&mut parent, i)).or_default();
        g.0.push(u);
        g.1.extend(s.iter().copied());
    }
    let mut big: Vec<(Vec<&str>, BTreeSet<usize>)> = groups.into_values().collect();
    if big.len() < 2 {
        return None;
    }
    big.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
    big.truncate(MAX_GROUPS);
    let mut change = format!(
        "# Users of `{}` follow separate paths (keep `{}` on the largest, renamed_from keeps its history)\n",
        f.key, f.key
    );
    let mut listed = Vec::new();
    let mut taken = HashSet::new();
    for (i, (us, s)) in big.iter().enumerate() {
        let routes: Vec<&str> = us.iter().copied().filter(|u| u.starts_with('/')).collect();
        let steps: Vec<&str> = us.iter().copied().filter(|u| !u.starts_with('/')).collect();
        let mut key = if i == 0 {
            f.key.clone()
        } else {
            format!(
                "{}-{}",
                f.key,
                key_for(us.first().copied().unwrap_or("part"))
            )
        };
        while !taken.insert(key.clone()) {
            key.push_str("-2");
        }
        listed.push(UnitGroup {
            units: us.iter().map(|u| (*u).to_owned()).collect(),
            sessions: s.len() as i64,
            users: s.iter().map(|i| users[*i]).collect::<HashSet<_>>().len() as i64,
            share: s.len() as f64 / n as f64,
        });
        change.push_str(&format!(
            "- key: {key}\n  name: {}\n",
            key.replace('-', " ")
        ));
        if !routes.is_empty() {
            change.push_str(&format!("  entry:\n    routes: {routes:?}\n"));
        }
        if !steps.is_empty() {
            change.push_str(&format!("  steps: {steps:?}\n"));
        }
    }
    let second = listed.get(1).map_or(0, |g| g.sessions);
    Some(Shape {
        kind: "split",
        feature: f.key.clone(),
        with: None,
        measure: "sessions of the feature that use the second group of its pages and events"
            .to_owned(),
        share: second as f64 / n as f64,
        interval: crate::stats::wilson(second, n as i64),
        sessions: n as i64,
        users: users.iter().collect::<HashSet<_>>().len() as i64,
        groups: listed,
        change,
    })
}

fn step_order(f: &Feature, sessions: &Sessions) -> Vec<Shape> {
    let mut out = Vec::new();
    for w in f.steps.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        let (mut both, mut reversed) = (0i64, 0i64);
        let mut users: HashSet<&str> = HashSet::new();
        for s in sessions.values() {
            let Some(v) = s.features.get(&f.key) else {
                continue;
            };
            if let (Some(ta), Some(tb)) = (v.units.get(a), v.units.get(b)) {
                both += 1;
                reversed += i64::from(tb < ta);
                users.insert(s.user.as_str());
            }
        }
        if reversed == 0 {
            continue;
        }
        let mut steps = f.steps.clone();
        if let (Some(i), Some(j)) = (
            steps.iter().position(|x| x == a),
            steps.iter().position(|x| x == b),
        ) {
            steps.swap(i, j);
        }
        out.push(Shape {
            kind: "step_order",
            feature: f.key.clone(),
            with: None,
            measure: format!("sessions that did both and did `{b}` before `{a}`"),
            share: reversed as f64 / both as f64,
            interval: crate::stats::wilson(reversed, both),
            sessions: both,
            users: users.len() as i64,
            groups: Vec::new(),
            change: format!(
                "# The other order (or check the app if `{a}` should come first):\n- key: {}\n  steps: {steps:?}",
                f.key
            ),
        });
    }
    out
}

/// The pairs of features used together, the highest shares first, and how
/// many more there are.
fn merge(m: &FeatureMap, sessions: &Sessions, relations: &[Relation]) -> (Vec<Shape>, usize) {
    let defs: HashMap<&str, &Feature> = m.features.iter().map(|f| (f.key.as_str(), f)).collect();
    let either = |r: &Relation| r.sessions_first + r.sessions_then - r.together;
    let mut pairs: Vec<(&Relation, &Feature, &Feature)> = relations
        .iter()
        .filter(|r| r.together > 0 && either(r) > 0)
        .filter_map(|r| Some((r, *defs.get(r.first.as_str())?, *defs.get(r.then.as_str())?)))
        .collect();
    pairs.sort_by(|(x, ..), (y, ..)| {
        low(y.together, either(y))
            .total_cmp(&low(x.together, either(x)))
            .then(y.together.cmp(&x.together))
    });
    let more = pairs.len().saturating_sub(MAX_PER_KIND);
    pairs.truncate(MAX_PER_KIND);
    let users_of = |key: &str| {
        sessions
            .values()
            .filter(|s| s.features.contains_key(key))
            .map(|s| s.user.as_str())
            .collect::<HashSet<_>>()
            .len() as i64
    };
    let out = pairs
        .into_iter()
        .map(|(r, a, b)| {
            let routes: Vec<&str> = a
                .entry
                .routes
                .iter()
                .chain(&b.entry.routes)
                .map(String::as_str)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let mut renamed: Vec<&str> = a.renamed_from.iter().map(String::as_str).collect();
            renamed.push(b.key.as_str());
            Shape {
                kind: "merge",
                feature: b.key.clone(),
                with: Some(a.key.clone()),
                measure: "sessions that use either and use both".to_owned(),
                share: r.together as f64 / either(r) as f64,
                interval: crate::stats::wilson(r.together, either(r)),
                sessions: either(r),
                users: users_of(&a.key).min(users_of(&b.key)),
                groups: Vec::new(),
                change: format!(
                    "# Merge `{}` into `{}` and delete the `{}` entry:\n- key: {}\n  entry:\n    routes: {routes:?}\n  renamed_from: {renamed:?}",
                    b.key, a.key, b.key, a.key
                ),
            }
        })
        .collect();
    (out, more)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::mapsessions::{Session, Visit};

    fn visit(t: f64, units: &[(&str, f64)]) -> Visit {
        Visit {
            first: t,
            units: units.iter().map(|(u, t)| ((*u).to_owned(), *t)).collect(),
        }
    }

    fn map() -> FeatureMap {
        openlens_featuremap::parse(
            "features:
  - key: billing
    name: Billing
    entry: {routes: ['/billing/*']}
  - key: cart
    name: Cart
    steps: [cart_opened, item_added]
    entry: {routes: ['/cart']}
  - key: checkout
    name: Checkout
    entry: {routes: ['/checkout']}
",
        )
        .map
        .unwrap()
    }

    /// 60 sessions: billing splits into invoices vs cards behind a shared
    /// landing page; cart and checkout always go together; cart's steps
    /// happen in the other order.
    fn sessions() -> Sessions {
        let mut out = Sessions::new();
        for i in 0..60 {
            let mut s = Session {
                user: format!("u{i}"),
                ..Session::default()
            };
            let side = if i % 2 == 0 {
                "/billing/invoices"
            } else {
                "/billing/cards"
            };
            s.features.insert(
                "billing".into(),
                visit(1.0, &[("/billing", 1.0), (side, 2.0)]),
            );
            s.features.insert(
                "cart".into(),
                visit(3.0, &[("item_added", 3.0), ("cart_opened", 4.0)]),
            );
            s.features.insert("checkout".into(), visit(5.0, &[]));
            out.insert(format!("s{i}"), s);
        }
        out
    }

    #[test]
    fn planted_shapes_are_given_with_their_numbers_and_the_change() {
        let m = map();
        let s = sessions();
        let rel = crate::relations::infer(&m, &s);
        let (all, _) = candidates(&m, &s, &rel);
        let one = |kind: &str, feature: &str| {
            all.iter()
                .find(|x| x.kind == kind && x.feature == feature)
                .unwrap()
        };
        // The former findings: 20 users, a quarter of the sessions in each
        // group, 90% of co-use, most sessions in the other order.
        let big = one("split", "billing");
        assert!(big.users >= 20 && big.groups.len() == 2, "{big:?}");
        assert!(big.groups.iter().all(|g| g.share >= 0.25 && g.users >= 20));
        assert!(
            big.change.contains("/billing/invoices") && big.change.contains("/billing/cards"),
            "{big:?}"
        );
        // The shared landing page is not a reason to keep them together.
        assert!(!big.change.contains("\"/billing\""), "{big:?}");
        let both = all
            .iter()
            .find(|x| x.kind == "merge" && x.with.as_deref() == Some("cart"))
            .unwrap();
        assert_eq!(both.feature, "checkout");
        assert!(both.share >= 0.9 && both.users >= 20, "{both:?}");
        let order = one("step_order", "cart");
        assert!(order.share > 0.5 && order.sessions >= 20, "{order:?}");
        assert!(order.change.contains("[\"item_added\", \"cart_opened\"]"));
        assert!(all.iter().all(|x| x.interval.is_some()));
    }

    #[test]
    fn mixed_use_has_nothing_to_split_and_a_small_sample_says_its_size() {
        let m = map();
        let mut s = sessions();
        // Everyone does both billing pages, in the declared step order.
        for v in s.values_mut() {
            v.features.insert(
                "billing".into(),
                visit(1.0, &[("/billing/invoices", 1.0), ("/billing/cards", 2.0)]),
            );
            v.features.insert(
                "cart".into(),
                visit(3.0, &[("cart_opened", 3.0), ("item_added", 4.0)]),
            );
        }
        let rel = crate::relations::infer(&m, &s);
        let (all, _) = candidates(&m, &s, &rel);
        assert!(all.iter().all(|x| x.kind == "merge"), "{all:?}");
        // Ten sessions are not hidden: their size and a wide interval say
        // how little they mean.
        let few: Sessions = sessions().into_iter().take(10).collect();
        let rel = crate::relations::infer(&m, &few);
        let (all, _) = candidates(&m, &few, &rel);
        let order = all.iter().find(|x| x.kind == "step_order").unwrap();
        assert_eq!((order.sessions, order.users), (10, 10));
        assert!(order.interval.unwrap().0 < 0.75, "{order:?}");
    }
}
