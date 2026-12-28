//! Relations between features, inferred from sessions (#283): how much
//! more often two features are used together than chance (lift), which
//! one comes first, and whether using the first raises the success of the
//! second. They honour the board filters, so a role or a release gives
//! the relations of that role or release.
//!
//! They are computed from [`Counts`]: sessions per feature and per pair of
//! features, which SQL adds up over the session rollup and the events
//! (`mapdays`, #483), or which [`counts`] takes from loaded sessions.

use std::collections::{BTreeMap, HashMap, HashSet};

use openlens_featuremap::FeatureMap;
use serde::{Deserialize, Serialize};

use crate::candidates::Candidate;
use crate::mapsessions::Sessions;

/// Relations listed when no limit is asked, and in map health.
pub const MAX_RELATIONS: usize = 50;
/// The most relations listed.
pub const MAX_LIMIT: usize = 200;
/// The most pairs of features read, the most sessions together first.
pub const MAX_PAIRS: usize = 5_000;
/// Features of one session considered (the first used).
pub const MAX_PER_SESSION: usize = 20;

/// Two features seen in the same sessions.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Relation {
    /// The feature used first in most of their shared sessions.
    pub first: String,
    /// The other one.
    pub then: String,
    /// Sessions that used `first`.
    pub sessions_first: i64,
    /// Sessions that used `then`.
    pub sessions_then: i64,
    /// Sessions that used both.
    pub together: i64,
    /// How many times more often they are used together than if they were
    /// unrelated (1 = no relation); null with a solo audience (#1002,
    /// D-160): not enough people to tell.
    pub lift: Option<f64>,
    /// Of the shared sessions, the share where `first` came first.
    pub first_share: f64,
    /// Success rate of `then` in sessions where `first` came before it
    /// (None when `then` declares no success event).
    pub success_after: Option<f64>,
    /// Success rate of `then` in sessions that used it without `first`.
    pub success_without: Option<f64>,
    /// Sessions `success_after` is taken of.
    pub sessions_after: i64,
    /// Sessions `success_without` is taken of.
    pub sessions_without: i64,
    /// `success_after` less `success_without`: using `first` before goes
    /// with more success (above 0) or less. None when either is; null with
    /// a solo audience (#1002, D-160), as `interval` and `p`.
    pub difference: Option<f64>,
    /// The 95% interval of the difference.
    pub interval: Option<(f64, f64)>,
    /// How likely a difference this large is by chance alone.
    pub p: Option<f64>,
}

/// The order of the relations listed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    /// The most sessions together first.
    #[default]
    Together,
    /// The largest lift first.
    Lift,
    /// The largest difference of success first, up or down.
    Difference,
    /// The difference the least likely by chance first.
    P,
}

impl Sort {
    /// The names a caller gives.
    pub const NAMES: [&'static str; 4] = ["together", "lift", "difference", "p"];

    /// The order named `s`.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "together" => Some(Self::Together),
            "lift" => Some(Self::Lift),
            "difference" => Some(Self::Difference),
            "p" => Some(Self::P),
            _ => None,
        }
    }
}

/// Which relations the caller keeps (#1149). Nothing asked keeps them all.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Pick {
    /// Only pairs used together in this many sessions.
    #[serde(default)]
    pub min_together: Option<i64>,
    /// Only pairs whose success moves by this much, 0 to 1, up or down.
    #[serde(default)]
    pub min_difference: Option<f64>,
    /// The order.
    #[serde(default)]
    pub sort: Sort,
    /// Relations listed, 1 to [`MAX_LIMIT`] ([`MAX_RELATIONS`]).
    #[serde(default)]
    pub limit: Option<usize>,
}

impl Pick {
    /// # Errors
    /// What is wrong with the limits, in words.
    pub fn check(&self) -> Result<(), String> {
        if self.min_together.is_some_and(|n| n < 0) {
            return Err("min_together must be 0 or more".to_owned());
        }
        if self
            .min_difference
            .is_some_and(|d| !(0.0..=1.0).contains(&d))
        {
            return Err("min_difference must be between 0 and 1".to_owned());
        }
        if self.limit.is_some_and(|n| !(1..=MAX_LIMIT).contains(&n)) {
            return Err(format!("limit must be between 1 and {MAX_LIMIT}"));
        }
        Ok(())
    }

    /// The relations of `all` it keeps, in its order and within its limit,
    /// and how many it keeps in all.
    #[must_use]
    pub fn apply(&self, mut all: Vec<Relation>) -> (Vec<Relation>, usize) {
        all.retain(|r| {
            self.min_together.is_none_or(|n| r.together >= n)
                && self
                    .min_difference
                    .is_none_or(|d| r.difference.is_some_and(|x| x.abs() >= d - 1e-9))
        });
        // Stable: `all` comes with the most sessions together first.
        let moved = |r: &Relation| r.difference.map_or(-1.0, f64::abs);
        match self.sort {
            Sort::Together => {}
            Sort::Lift => {
                all.sort_by(|a, b| b.lift.unwrap_or(-1.0).total_cmp(&a.lift.unwrap_or(-1.0)))
            }
            Sort::Difference => all.sort_by(|a, b| moved(b).total_cmp(&moved(a))),
            Sort::P => all.sort_by(|a, b| {
                a.p.unwrap_or(f64::INFINITY)
                    .total_cmp(&b.p.unwrap_or(f64::INFINITY))
            }),
        }
        let matched = all.len();
        all.truncate(self.limit.unwrap_or(MAX_RELATIONS).clamp(1, MAX_LIMIT));
        (all, matched)
    }
}

/// The sessions of two features `x` < `y` (key order) used together.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pair {
    /// Sessions that used both.
    pub both: i64,
    /// Of them, sessions where `x` was first used before `y`, or at the
    /// same time.
    pub x_first: i64,
    /// Of them, sessions where `y` was first used before `x`, or at the
    /// same time.
    pub y_first: i64,
    /// Of `x_first`, sessions where `y` succeeded.
    pub y_ok_after: i64,
    /// Of `y_first`, sessions where `x` succeeded.
    pub x_ok_after: i64,
    /// Of `both`, sessions where `x` succeeded.
    pub x_ok: i64,
    /// Of `both`, sessions where `y` succeeded.
    pub y_ok: i64,
}

/// What the relations are inferred from: of each session, its first
/// [`MAX_PER_SESSION`] declared features, when each was first used and
/// whether it succeeded.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Counts {
    /// Sessions that used a feature.
    pub sessions: i64,
    /// Declared feature → (sessions that used it, of them sessions where
    /// it succeeded).
    pub features: BTreeMap<String, (i64, i64)>,
    /// `(x, y)` in key order → their shared sessions.
    pub pairs: BTreeMap<(String, String), Pair>,
}

/// The [`Counts`] of loaded `sessions`: a feature succeeded in a session
/// when its success event fired there.
#[must_use]
pub fn counts(m: &FeatureMap, sessions: &Sessions) -> Counts {
    let success: HashMap<&str, &str> = m
        .features
        .iter()
        .filter_map(|f| Some((f.key.as_str(), f.success.as_deref()?)))
        .collect();
    let declared: HashSet<&str> = m.features.iter().map(|f| f.key.as_str()).collect();
    let mut c = Counts {
        sessions: sessions.len() as i64,
        ..Counts::default()
    };
    for s in sessions.values() {
        let mut used: Vec<(&str, f64, i64)> = s
            .features
            .iter()
            .filter(|(k, _)| declared.contains(k.as_str()))
            .map(|(k, v)| {
                let ok = success
                    .get(k.as_str())
                    .is_some_and(|e| s.successes.contains(*e));
                (k.as_str(), v.first, i64::from(ok))
            })
            .collect();
        used.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(b.0)));
        used.truncate(MAX_PER_SESSION);
        for (k, _, ok) in &used {
            let e = c.features.entry((*k).to_owned()).or_default();
            e.0 += 1;
            e.1 += ok;
        }
        for (i, a) in used.iter().enumerate() {
            for b in &used[i + 1..] {
                let (x, y) = if a.0 < b.0 { (a, b) } else { (b, a) };
                let p = c.pairs.entry((x.0.to_owned(), y.0.to_owned())).or_default();
                let (xf, yf) = (i64::from(x.1 <= y.1), i64::from(y.1 <= x.1));
                p.both += 1;
                p.x_first += xf;
                p.y_first += yf;
                p.y_ok_after += xf * y.2;
                p.x_ok_after += yf * x.2;
                p.x_ok += x.2;
                p.y_ok += y.2;
            }
        }
    }
    c
}

/// Infer the relations between the map's features from `sessions`.
#[must_use]
pub fn infer(m: &FeatureMap, sessions: &Sessions) -> Vec<Relation> {
    from_counts(m, &counts(m, sessions))
}

/// Every relation between the map's features from `c`, the most sessions
/// together first.
#[must_use]
pub fn from_counts(m: &FeatureMap, c: &Counts) -> Vec<Relation> {
    let success: HashSet<&str> = m
        .features
        .iter()
        .filter(|f| f.success.is_some())
        .map(|f| f.key.as_str())
        .collect();
    let of = |k: &str| c.features.get(k).copied().unwrap_or((0, 0));
    let total = c.sessions as f64;
    let mut out: Vec<Relation> = c
        .pairs
        .iter()
        .filter(|(_, p)| p.both > 0)
        .map(|((x, y), p)| {
            let ((nx, x_ok), (ny, y_ok)) = (of(x.as_str()), of(y.as_str()));
            // Orient: `first` is the one that comes first in most shared
            // sessions. Then `then`'s success after `first`, and without it.
            let (first, then, nf, nt, first_n, after, after_ok, without, without_ok) =
                if p.x_first * 2 >= p.both {
                    let w = (ny - p.both, y_ok - p.y_ok);
                    (x, y, nx, ny, p.x_first, p.x_first, p.y_ok_after, w.0, w.1)
                } else {
                    let w = (nx - p.both, x_ok - p.x_ok);
                    let first_n = p.both - p.x_first;
                    (y, x, ny, nx, first_n, p.y_first, p.x_ok_after, w.0, w.1)
                };
            let mut r = Relation {
                first: first.clone(),
                then: then.clone(),
                sessions_first: nf,
                sessions_then: nt,
                together: p.both,
                lift: Some(if nx > 0 && ny > 0 {
                    p.both as f64 * total / (nx as f64 * ny as f64)
                } else {
                    0.0
                }),
                first_share: first_n as f64 / p.both as f64,
                ..Relation::default()
            };
            if success.contains(then.as_str()) {
                value(&mut r, (after, after_ok), (without, without_ok));
            }
            r
        })
        .collect();
    out.sort_by(|a, b| {
        b.together
            .cmp(&a.together)
            .then(a.first.cmp(&b.first))
            .then(a.then.cmp(&b.then))
    });
    out
}

/// The success of `then` in the sessions where `first` came before it
/// (`after`: sessions, successes), against the sessions that used it
/// without `first` (`without`), with their difference.
fn value(r: &mut Relation, after: (i64, i64), without: (i64, i64)) {
    let rate = |(n, ok): (i64, i64)| (n > 0).then_some(ok as f64 / n.max(1) as f64);
    (r.sessions_after, r.sessions_without) = (after.0, without.0);
    r.success_after = rate(after);
    r.success_without = rate(without);
    if let Some(c) = Candidate::shares(
        "relation",
        "",
        "",
        ("", after.1, after.0),
        ("", without.1, without.0),
    ) {
        r.difference = Some(c.difference);
        r.interval = c.interval;
        r.p = c.p;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relation(first: &str, together: i64, lift: f64, difference: Option<f64>) -> Relation {
        Relation {
            first: first.into(),
            then: "pay".into(),
            together,
            lift: Some(lift),
            difference,
            ..Relation::default()
        }
    }

    #[test]
    fn the_caller_filters_the_relations_and_the_rest_is_counted() {
        let all = vec![
            relation("a", 40, 1.1, Some(0.02)),
            relation("b", 25, 3.0, Some(-0.4)),
            relation("c", 2, 9.0, None),
        ];
        let first = |p: &Pick| {
            let (list, n) = p.apply(all.clone());
            (list.iter().map(|r| r.first.clone()).collect::<Vec<_>>(), n)
        };
        assert_eq!(first(&Pick::default()).1, 3, "nothing is hidden");
        // The former floor of 20 sessions, as a filter.
        let former = Pick {
            min_together: Some(20),
            ..Pick::default()
        };
        assert_eq!(first(&former).0, ["a", "b"]);
        let by = |sort: Sort| Pick {
            sort,
            limit: Some(1),
            ..Pick::default()
        };
        assert_eq!(first(&by(Sort::Lift)), (vec!["c".to_owned()], 3));
        assert_eq!(first(&by(Sort::Difference)).0, ["b"]);
        let bad = Pick {
            limit: Some(MAX_LIMIT + 1),
            ..Pick::default()
        };
        assert!(bad.check().is_err() && Pick::default().check().is_ok());
        assert!(Sort::NAMES.iter().all(|s| Sort::parse(s).is_some()));
    }
}
