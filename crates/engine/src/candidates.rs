//! Candidates (#1147, #1149, D-217): two groups compared on one measure,
//! with both sizes, the difference, its 95% interval and its p-value. No
//! title that concludes, no next step, no score: whoever reads them, the
//! owner or their agent, decides which ones matter.
//!
//! [`pick`] keeps those the caller's limits ([`Pick`]) keep, says how many
//! were left out, and how many comparisons were made: among many, some
//! look unlikely by chance alone (D-109, D-218).

use serde::{Deserialize, Serialize};

use crate::stats;

/// Candidates listed when no limit is asked.
pub const DEFAULT_LIMIT: usize = 30;
/// The most candidates listed.
pub const MAX_LIMIT: usize = 100;
/// The most bytes of candidates listed (as JSON), under the MCP result
/// bound (50 KiB) with the rest of the answer.
pub const MAX_BYTES: usize = 32 * 1024;
/// The most candidates kept with a board, the least likely by chance
/// first: it bounds the memory of the boards kept.
pub const MAX_KEPT: usize = 2_000;

/// One group of a comparison.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Group {
    /// Who, in a few words.
    pub who: String,
    /// The measure for them.
    pub value: f64,
    /// How many of them were measured. 0: not a group, but a fixed limit
    /// (a public threshold), or a window in which nothing was measured.
    pub n: i64,
}

/// Two groups compared on one measure.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Candidate {
    /// What family of comparisons it belongs to.
    pub kind: &'static str,
    /// What it is about: a feature, a page, a role, a release…
    pub subject: String,
    /// What was measured, in words.
    pub measure: String,
    /// `share` (0 to 1), `ms`, `score`, `rating` (1 to 5) or `count`.
    pub unit: &'static str,
    /// The first group.
    pub a: Group,
    /// The group it is compared with.
    pub b: Group,
    /// The value of `a` less the value of `b`; none when nothing was
    /// measured in `b`.
    pub difference: Option<f64>,
    /// The 95% interval of the difference; none when it cannot be computed.
    pub interval: Option<(f64, f64)>,
    /// How likely a difference this large is by chance alone (two-sided);
    /// none when it cannot be computed.
    pub p: Option<f64>,
    /// Example sessions, at most three: their ids, for their replays and
    /// `session_digest`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sessions: Vec<String>,
}

impl Candidate {
    /// Two shares compared: `k` of `n` in each group. None when a group is
    /// empty: there is nothing to compare.
    #[must_use]
    pub fn shares(
        kind: &'static str,
        subject: impl Into<String>,
        measure: impl Into<String>,
        (who_a, ka, na): (&str, i64, i64),
        (who_b, kb, nb): (&str, i64, i64),
    ) -> Option<Self> {
        if na <= 0 || nb <= 0 {
            return None;
        }
        let share = |k: i64, n: i64| k.clamp(0, n) as f64 / n as f64;
        let (a, b) = (share(ka, na), share(kb, nb));
        Some(Self {
            kind,
            subject: subject.into(),
            measure: measure.into(),
            unit: "share",
            a: Group {
                who: who_a.to_owned(),
                value: a,
                n: na,
            },
            b: Group {
                who: who_b.to_owned(),
                value: b,
                n: nb,
            },
            difference: Some(a - b),
            interval: stats::difference(ka, na, kb, nb),
            p: stats::two_proportions(a, na, b, nb),
            sessions: Vec::new(),
        })
    }

    /// Two values compared without a spread to test them with: a
    /// percentile or a mean of each side. No interval and no p-value.
    #[must_use]
    pub fn values(
        kind: &'static str,
        subject: impl Into<String>,
        measure: impl Into<String>,
        unit: &'static str,
        a: Group,
        b: Group,
    ) -> Self {
        Self {
            kind,
            subject: subject.into(),
            measure: measure.into(),
            unit,
            difference: Some(a.value - b.value),
            a,
            b,
            interval: None,
            p: None,
            sessions: Vec::new(),
        }
    }

    /// How many of the `from.1` who did `from.0` went on to `to.0`: the
    /// difference is the share lost on the way, with its interval. The
    /// second group is part of the first, so there is no p-value. None
    /// when nobody started.
    #[must_use]
    pub fn step(
        kind: &'static str,
        subject: impl Into<String>,
        measure: impl Into<String>,
        from: (&str, i64),
        to: (&str, i64),
    ) -> Option<Self> {
        let n = from.1;
        let (low, high) = stats::wilson(to.1, n)?;
        let group = |who: &str, k: i64| Group {
            who: who.to_owned(),
            value: k.clamp(0, n) as f64 / n as f64,
            n,
        };
        let mut c = Self::values(
            kind,
            subject,
            measure,
            "share",
            group(to.0, to.1),
            group(from.0, n),
        );
        c.interval = Some((low - 1.0, high - 1.0));
        Some(c)
    }

    /// The value of `a` alone: nothing was measured on the other side, so
    /// there is no difference to give.
    #[must_use]
    pub fn alone(mut self) -> Self {
        self.difference = None;
        self.untested()
    }

    /// The size of the difference, up or down; under every other when
    /// there is none.
    fn moved(&self) -> f64 {
        self.difference.map_or(-1.0, f64::abs)
    }

    /// The same numbers without their test: the two groups overlap or do
    /// not measure the same thing, so chance cannot be computed.
    #[must_use]
    pub fn untested(mut self) -> Self {
        (self.interval, self.p) = (None, None);
        self
    }

    /// `v` in the candidate's unit, as a person reads it.
    #[must_use]
    pub fn shown(&self, v: f64) -> String {
        match self.unit {
            "share" => crate::shares::words(v),
            "ms" => format!("{v:.0} ms"),
            "count" => format!("{v:.0}"),
            _ => format!("{v:.2}"),
        }
    }

    /// The comparison in one line: both groups with their sizes, the
    /// difference, its 95% interval and its p-value, when it has them.
    #[must_use]
    pub fn line(&self) -> String {
        let group = |g: &Group| {
            let n = if g.n > 0 {
                format!(" (n = {})", g.n)
            } else {
                String::new()
            };
            format!("{} {}{n}", g.who, self.shown(g.value))
        };
        let moved = |v: f64| {
            let sign = if v < 0.0 { "-" } else { "+" };
            match self.unit {
                "share" => format!("{sign}{:.1} points", v.abs() * 100.0),
                _ => format!("{sign}{}", self.shown(v.abs())),
            }
        };
        let mut out = format!("{}: {}", self.measure, group(&self.a));
        match self.difference {
            Some(d) => out.push_str(&format!("; {}; difference {}", group(&self.b), moved(d))),
            None => out.push_str(&format!("; {}: nothing measured", self.b.who)),
        }
        if let Some((low, high)) = self.interval {
            out.push_str(&format!(", 95% interval {} to {}", moved(low), moved(high)));
        }
        match self.p {
            Some(p) if p < 0.0001 => out.push_str(", p < 0.0001"),
            Some(p) => out.push_str(&format!(", p = {p:.4}")),
            None => {}
        }
        out
    }

    /// The smaller of the two groups; the only one when the other side is
    /// not a group.
    #[must_use]
    pub fn size(&self) -> i64 {
        match (self.a.n, self.b.n) {
            (a, 0) => a,
            (0, b) => b,
            (a, b) => a.min(b),
        }
    }
}

/// The candidates kept with a board, and every comparison made, counted.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Compared {
    /// At most [`MAX_KEPT`], the least likely by chance first.
    pub list: Vec<Candidate>,
    /// Every comparison made, by kind, those not kept too: the list holds
    /// the smallest p-values, and a cutoff computed from them alone would
    /// let more chance through than it says (D-109).
    pub families: Vec<Family>,
}

impl Compared {
    /// `list`, counted, then sorted and bounded.
    #[must_use]
    pub fn of(mut list: Vec<Candidate>) -> Self {
        let families = families(&list);
        sort_by_p(&mut list);
        list.truncate(MAX_KEPT);
        Self { list, families }
    }

    /// Adds every comparison of other kinds, `more`. A kind is made in one
    /// place: its cutoff needs all its p-values together.
    pub fn add(&mut self, more: Vec<Candidate>) {
        self.families.extend(families(&more));
        self.families.sort_by_key(|f| f.kind);
        self.list.extend(more);
    }

    /// Takes the comparisons of `kinds` out, of the list and of the count.
    pub fn leave_out(&mut self, kinds: &[&str]) {
        self.list.retain(|c| !kinds.contains(&c.kind));
        self.families.retain(|f| !kinds.contains(&f.kind));
    }
}

/// `list`, counted by kind.
fn families(list: &[Candidate]) -> Vec<Family> {
    let mut kinds: std::collections::BTreeMap<&'static str, (usize, Vec<f64>)> =
        std::collections::BTreeMap::new();
    for c in list {
        let e = kinds.entry(c.kind).or_default();
        e.0 += 1;
        e.1.extend(c.p);
    }
    kinds
        .into_iter()
        .map(|(kind, (compared, ps))| Family {
            kind,
            compared,
            tested: ps.len(),
            false_discovery_cutoff: stats::fdr_cutoff(&ps, stats::FDR),
        })
        .collect()
}

impl crate::FullBoard {
    /// The comparisons kept with the board, the least likely by chance
    /// first; with a solo audience, those between people are left out
    /// (#1002, D-160).
    #[must_use]
    pub fn comparisons(&self) -> Vec<&Candidate> {
        let solo = self.audience.is_solo();
        self.detail
            .compared
            .list
            .iter()
            .filter(|c| !(solo && crate::insights::found::PEOPLE.contains(&c.kind)))
            .collect()
    }
}

/// The order of the candidates listed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    /// The least likely by chance first.
    #[default]
    P,
    /// The largest difference first, up or down. Units differ between
    /// kinds: ask for one kind.
    Difference,
    /// The largest groups first.
    Size,
}

impl Sort {
    /// The names a caller gives.
    pub const NAMES: [&'static str; 3] = ["p", "difference", "size"];

    /// The order named `s`.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "p" => Some(Self::P),
            "difference" => Some(Self::Difference),
            "size" => Some(Self::Size),
            _ => None,
        }
    }
}

/// What the caller keeps. Nothing asked keeps everything compared.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Pick {
    /// Only this kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Only when the smaller group has this many.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_size: Option<i64>,
    /// Only when the difference, up or down, is this large, in the
    /// candidate's unit (a share: 0.1 is ten points).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_difference: Option<f64>,
    /// The order.
    #[serde(default)]
    pub sort: Sort,
    /// Candidates listed, 1 to [`MAX_LIMIT`] ([`DEFAULT_LIMIT`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

impl Pick {
    /// The limits, checked against the `kinds` the answer can hold.
    ///
    /// # Errors
    /// What is wrong, in words.
    pub fn check(&self, kinds: &[&str]) -> Result<(), String> {
        if self.kind.as_deref().is_some_and(|k| !kinds.contains(&k)) {
            return Err(format!("kind must be one of {}", kinds.join(", ")));
        }
        if self.min_size.is_some_and(|n| n < 0) {
            return Err("min_size must be 0 or more".to_owned());
        }
        if self
            .min_difference
            .is_some_and(|d| !d.is_finite() || d < 0.0)
        {
            return Err("min_difference must be 0 or more".to_owned());
        }
        if self.limit.is_some_and(|n| !(1..=MAX_LIMIT).contains(&n)) {
            return Err(format!("limit must be between 1 and {MAX_LIMIT}"));
        }
        Ok(())
    }

    /// Does it keep `c`?
    #[must_use]
    pub fn keeps(&self, c: &Candidate) -> bool {
        self.kind.as_deref().is_none_or(|k| k == c.kind)
            && self.min_size.is_none_or(|n| c.size() >= n)
            // A hair of tolerance: 0.6 - 0.5 is a little under 0.1.
            && self
                .min_difference
                .is_none_or(|d| c.difference.is_some_and(|x| x.abs() >= d - 1e-9))
    }
}

/// One kind of comparison: a family of tests.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Family {
    /// The kind.
    pub kind: &'static str,
    /// Comparisons made.
    pub compared: usize,
    /// Those with a p-value.
    pub tested: usize,
    /// The false discovery cutoff (D-109): of the comparisons with a p at
    /// or under it, about 5% are chance. None when none is. Information:
    /// nothing is hidden by it.
    pub false_discovery_cutoff: Option<f64>,
}

/// What [`pick`] returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Listed {
    /// The limits applied.
    pub filters: Pick,
    /// Comparisons made, before any limit.
    pub compared: usize,
    /// Those the limits keep.
    pub matched: usize,
    /// Of `matched`, those not listed: raise `limit` or narrow.
    pub left_out: usize,
    /// Comparisons made that the board did not keep (more than
    /// [`MAX_KEPT`]): not in `matched`.
    #[serde(skip_serializing_if = "is_zero")]
    pub not_kept: usize,
    /// The comparisons per kind.
    pub families: Vec<Family>,
    /// The candidates.
    pub candidates: Vec<Candidate>,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// The candidates of `all` that `f` keeps, in its order and within the
/// bounds, and how many there were.
#[must_use]
pub fn pick(all: Compared, f: &Pick) -> Listed {
    let compared: usize = all.families.iter().map(|f| f.compared).sum();
    let not_kept = compared.saturating_sub(all.list.len());
    let mut list: Vec<Candidate> = all.list.into_iter().filter(|c| f.keeps(c)).collect();
    sort_by_p(&mut list);
    // Stable: ties keep the order of the p-values.
    match f.sort {
        Sort::P => {}
        Sort::Difference => {
            list.sort_by(|x, y| y.moved().total_cmp(&x.moved()));
        }
        Sort::Size => list.sort_by_key(|c| std::cmp::Reverse(c.size())),
    }
    let matched = list.len();
    let limit = f.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let mut candidates = Vec::new();
    let mut bytes = 0usize;
    for c in list {
        let size = serde_json::to_string(&c).map_or(0, |s| s.len()) + 1;
        if candidates.len() >= limit || bytes + size > MAX_BYTES {
            break;
        }
        bytes += size;
        candidates.push(c);
    }
    Listed {
        filters: f.clone(),
        compared,
        matched,
        left_out: matched - candidates.len(),
        not_kept,
        families: all.families,
        candidates,
    }
}

/// The least likely by chance first, those without a p-value last; ties go
/// to the larger difference, then by subject.
pub fn sort_by_p(list: &mut [Candidate]) {
    list.sort_by(|x, y| {
        x.p.unwrap_or(f64::INFINITY)
            .total_cmp(&y.p.unwrap_or(f64::INFINITY))
            .then_with(|| y.moved().total_cmp(&x.moved()))
            .then_with(|| x.subject.cmp(&y.subject))
    });
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_line_gives_both_groups_and_the_uncertainty() {
        let c = Candidate::shares("k", "s", "stayed", ("with", 45, 50), ("without", 10, 50));
        let line = c.unwrap().line();
        assert!(
            line.starts_with(
                "stayed: with 90% (n = 50); without 20% (n = 50); difference +70.0 points, 95% interval +"
            ),
            "{line}"
        );
        assert!(line.ends_with("p < 0.0001"), "{line}");
        let side = |value: f64, n: i64| Group {
            who: "p75".to_owned(),
            value,
            n,
        };
        let c = Candidate::values(
            "vital",
            "LCP",
            "p75",
            "ms",
            side(3000.0, 9),
            side(4000.0, 0),
        );
        assert_eq!(
            c.line(),
            "p75: p75 3000 ms (n = 9); p75 4000 ms; difference -1000 ms"
        );
        assert_eq!(
            c.alone().line(),
            "p75: p75 3000 ms (n = 9); p75: nothing measured"
        );
    }

    #[test]
    fn two_shares_give_the_difference_its_interval_and_its_p_value() {
        let c = Candidate::shares("k", "s", "m", ("a", 40, 100), ("b", 10, 100)).unwrap();
        assert!((c.difference.unwrap() - 0.3).abs() < 1e-9, "{c:?}");
        let (lo, hi) = c.interval.unwrap();
        assert!(lo > 0.15 && lo < 0.3 && hi > 0.3 && hi < 0.45, "{c:?}");
        assert!(c.p.unwrap() < 0.001, "{c:?}");
        // Few people: still compared, with a wide interval.
        let few = Candidate::shares("k", "s", "m", ("a", 2, 3), ("b", 1, 3)).unwrap();
        let (lo, hi) = few.interval.unwrap();
        assert!(lo < 0.0 && hi > 0.5, "{few:?}");
        assert!(few.p.unwrap() > 0.3, "{few:?}");
        assert_eq!(few.size(), 3);
        // An empty group: nothing to compare. No variance: no p-value.
        assert!(Candidate::shares("k", "s", "m", ("a", 0, 0), ("b", 1, 3)).is_none());
        let none = Candidate::shares("k", "z", "m", ("a", 0, 5), ("b", 0, 5)).unwrap();
        assert_eq!(none.p, None);
        let mut list = vec![none, few, c];
        sort_by_p(&mut list);
        let subjects: Vec<f64> = list.iter().map(|c| c.a.value).collect();
        assert!((subjects[0] - 0.4).abs() < 1e-9 && subjects[2] == 0.0);
    }

    #[test]
    fn a_step_gives_the_share_lost_and_a_fixed_limit_is_not_a_group() {
        let c = Candidate::step("s", "x", "m", ("start", 20), ("end", 8)).unwrap();
        assert!((c.difference.unwrap() + 0.6).abs() < 1e-9, "{c:?}");
        let (low, high) = c.interval.unwrap();
        assert!(low < -0.6 && high > -0.6 && c.p.is_none(), "{c:?}");
        assert!(Candidate::step("s", "x", "m", ("start", 0), ("end", 0)).is_none());
        let group = |who: &str, value: f64, n: i64| Group {
            who: who.into(),
            value,
            n,
        };
        let v = Candidate::values(
            "v",
            "LCP",
            "p75",
            "ms",
            group("now", 4_500.0, 40),
            group("the limit", 4_000.0, 0),
        );
        assert_eq!((v.size(), v.difference), (40, Some(500.0)));
    }

    #[test]
    fn the_caller_filters_and_a_cut_answer_says_how_many_it_left_out() {
        let all: Vec<Candidate> = (0..200)
            .map(|i| {
                let (kind, k) = if i % 2 == 0 { ("a", 50) } else { ("b", 12) };
                Candidate::shares(
                    kind,
                    format!("s{i}"),
                    "m",
                    ("x", k, 100),
                    ("y", 10, 100 + i),
                )
                .unwrap()
            })
            .collect();
        let got = pick(Compared::of(all.clone()), &Pick::default());
        assert_eq!((got.compared, got.matched), (200, 200));
        assert_eq!(got.candidates.len(), DEFAULT_LIMIT);
        assert_eq!(got.left_out, 200 - DEFAULT_LIMIT);
        assert_eq!(got.families.len(), 2);
        assert!(
            got.families
                .iter()
                .all(|f| f.compared == 100 && f.tested == 100)
        );
        assert!(got.families[0].false_discovery_cutoff.is_some());
        let size = serde_json::to_string(&got.candidates).unwrap().len();
        assert!(size <= MAX_BYTES + DEFAULT_LIMIT, "{size}");
        // A kind and a difference: the others are counted, not listed.
        let f = Pick {
            kind: Some("a".into()),
            min_difference: Some(0.3),
            limit: Some(MAX_LIMIT),
            ..Pick::default()
        };
        let got = pick(Compared::of(all.clone()), &f);
        assert_eq!((got.compared, got.matched), (200, 100));
        assert!(got.candidates.iter().all(|c| c.kind == "a"));
        assert_eq!(got.candidates.len() + got.left_out, got.matched);
        // The size, and the order.
        let f = Pick {
            min_size: Some(100),
            sort: Sort::Size,
            ..Pick::default()
        };
        assert_eq!(pick(Compared::of(all), &f).matched, 200);
    }

    /// A board that makes more comparisons than it keeps still tells how
    /// many were made, and its cutoff is the one of all of them.
    #[test]
    fn the_cutoff_is_that_of_every_comparison_made_not_of_those_kept() {
        let made = 3 * MAX_KEPT;
        // p-values spread evenly, as chance gives them, but for a few.
        let one = |kind: &'static str, p: f64| Candidate {
            p: Some(p),
            ..Candidate::shares(kind, "s", "m", ("x", 1, 2), ("y", 1, 2)).unwrap()
        };
        let mut all: Vec<Candidate> = (1..=made)
            .map(|i| one("a", i as f64 / made as f64))
            .collect();
        all.extend((0..10).map(|_| one("a", 1e-9)));
        let ps: Vec<f64> = all.iter().filter_map(|c| c.p).collect();
        let cutoff = stats::fdr_cutoff(&ps, stats::FDR);

        let mut kept = Compared::of(all);
        assert_eq!(kept.list.len(), MAX_KEPT);
        let low: Vec<f64> = kept.list.iter().filter_map(|c| c.p).collect();
        assert_ne!(stats::fdr_cutoff(&low, stats::FDR), cutoff);
        let got = pick(kept.clone(), &Pick::default());
        assert_eq!(got.families[0].false_discovery_cutoff, cutoff);
        assert_eq!((got.compared, got.matched), (made + 10, MAX_KEPT));
        assert_eq!(got.not_kept, made + 10 - MAX_KEPT);

        // Other kinds added after are counted apart, and one left out is
        // not counted at all.
        kept.add(vec![one("c", 0.5), one("b", 1e-9), one("c", 0.6)]);
        let kinds: Vec<_> = kept.families.iter().map(|f| (f.kind, f.compared)).collect();
        assert_eq!(kinds, [("a", made + 10), ("b", 1), ("c", 2)]);
        assert_eq!(kept.families[0].false_discovery_cutoff, cutoff);
        kept.leave_out(&["a"]);
        let got = pick(kept, &Pick::default());
        assert_eq!((got.compared, got.matched, got.not_kept), (3, 3, 0));
    }

    #[test]
    fn limits_out_of_bounds_are_refused() {
        let kinds = ["a"];
        let bad = [
            Pick {
                kind: Some("z".into()),
                ..Pick::default()
            },
            Pick {
                min_size: Some(-1),
                ..Pick::default()
            },
            Pick {
                min_difference: Some(f64::NAN),
                ..Pick::default()
            },
            Pick {
                limit: Some(MAX_LIMIT + 1),
                ..Pick::default()
            },
        ];
        assert!(bad.iter().all(|p| p.check(&kinds).is_err()));
        assert!(Pick::default().check(&kinds).is_ok());
        assert!(Sort::NAMES.iter().all(|s| Sort::parse(s).is_some()));
    }
}
