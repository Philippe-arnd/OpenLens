//! Candidates (#1147, #1149, D-217): two groups compared on one measure,
//! with both sizes, the difference, its 95% interval and its p-value. No
//! title that concludes, no next step, no score: whoever reads them, the
//! owner or their agent, decides which ones matter.

use serde::Serialize;

use crate::stats;

/// One group of a comparison.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Group {
    /// Who, in a few words.
    pub who: String,
    /// The measure for them.
    pub value: f64,
    /// How many of them were measured.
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
    /// `share` (0 to 1), `ms`, `rating` (1 to 5) or `count`.
    pub unit: &'static str,
    /// The first group.
    pub a: Group,
    /// The group it is compared with.
    pub b: Group,
    /// The value of `a` less the value of `b`.
    pub difference: f64,
    /// The 95% interval of the difference; none when it cannot be computed.
    pub interval: Option<(f64, f64)>,
    /// How likely a difference this large is by chance alone (two-sided);
    /// none when it cannot be computed.
    pub p: Option<f64>,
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
            difference: a - b,
            interval: stats::difference(ka, na, kb, nb),
            p: stats::two_proportions_from(1, a, na, b, nb),
        })
    }

    /// The smaller of the two groups.
    #[must_use]
    pub fn size(&self) -> i64 {
        self.a.n.min(self.b.n)
    }
}

/// The least likely by chance first, those without a p-value last; ties go
/// to the larger difference, then by subject.
pub fn sort_by_p(list: &mut [Candidate]) {
    list.sort_by(|x, y| {
        x.p.unwrap_or(f64::INFINITY)
            .total_cmp(&y.p.unwrap_or(f64::INFINITY))
            .then_with(|| y.difference.abs().total_cmp(&x.difference.abs()))
            .then_with(|| x.subject.cmp(&y.subject))
    });
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn two_shares_give_the_difference_its_interval_and_its_p_value() {
        let c = Candidate::shares("k", "s", "m", ("a", 40, 100), ("b", 10, 100)).unwrap();
        assert!((c.difference - 0.3).abs() < 1e-9, "{c:?}");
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
}
