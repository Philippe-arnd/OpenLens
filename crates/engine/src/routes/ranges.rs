//! The 95% range of a route's p95 (#1386), read from its histogram.
//!
//! The rank of a quantile among `n` requests moves by chance as a binomial
//! number does: the range goes from the bucket that holds the lower rank to
//! the bucket that holds the higher one. It needs no idea of how the
//! durations are spread. Its ends are bucket bounds, so it is never finer
//! than the histogram.
//!
//! The requests of one person are not independent of each other: a slow
//! network or a large account slows all of theirs. The true range is a
//! little wider than this one.

use serde::Serialize;

use super::{BOUNDS_MS, RouteStat};

/// Where the true p95 lies at 95%, in ms.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct P95Range {
    /// It is over this.
    pub low_ms: f64,
    /// And at most this. None: no upper bound is known, because the
    /// requests are too few or the time is past the last bound of the
    /// histogram.
    pub high_ms: Option<f64>,
}

impl P95Range {
    /// Whether the two ranges have no time in common.
    #[must_use]
    pub fn apart_from(&self, other: &Self) -> bool {
        let below = |a: &Self, b: &Self| a.high_ms.is_some_and(|high| high <= b.low_ms);
        below(self, other) || below(other, self)
    }
}

impl RouteStat {
    /// The 95% range of [`Self::p95`]; none without a request in the
    /// histogram.
    #[must_use]
    pub fn p95_range(&self) -> Option<P95Range> {
        const Q: f64 = 0.95;
        let total = self
            .buckets
            .iter()
            .fold(0_i64, |sum, n| sum.saturating_add((*n).max(0)));
        if total == 0 {
            return None;
        }
        let n = total as f64;
        let margin = 1.96 * (n * Q * (1.0 - Q)).sqrt();
        let lower = (n * Q - margin).floor();
        let upper = (n * Q + margin).ceil() + 1.0;
        Some(P95Range {
            // Under the first rank there is no request: nothing is known.
            low_ms: if lower < 1.0 {
                0.0
            } else {
                bucket_of(&self.buckets, lower)
                    .checked_sub(1)
                    .and_then(|i| BOUNDS_MS.get(i))
                    .copied()
                    .unwrap_or(0.0)
            },
            // Past the last request too.
            high_ms: if upper > n {
                None
            } else {
                BOUNDS_MS.get(bucket_of(&self.buckets, upper)).copied()
            },
        })
    }
}

/// The index of the bucket that holds the request of `rank` (from 1).
fn bucket_of(buckets: &[i64], rank: f64) -> usize {
    let mut seen = 0_i64;
    for (i, n) in buckets.iter().enumerate() {
        seen = seen.saturating_add((*n).max(0));
        if seen as f64 >= rank {
            return i;
        }
    }
    buckets.len()
}

#[cfg(test)]
mod tests {
    use super::super::{BUCKETS, changes};
    use super::*;

    /// `n` requests: 90% in the first bucket, the slowest tenth in `slow`.
    fn route(n: i64, slow: usize) -> RouteStat {
        let mut buckets = vec![0; BUCKETS];
        buckets[0] = n - n / 10;
        buckets[slow] = n / 10;
        RouteStat {
            method: "GET".into(),
            route: "/api/entries".into(),
            requests: n,
            max_ms: 60_000,
            buckets,
            ..RouteStat::default()
        }
    }

    fn clear(now: &RouteStat, before: &RouteStat) -> bool {
        let all = changes(std::slice::from_ref(now), std::slice::from_ref(before));
        all.values().next().is_some_and(|c| c.p95_clear)
    }

    #[test]
    fn few_requests_never_make_a_clear_change() {
        let (now, before) = (route(20, 9), route(20, 5));
        assert!(now.p95() > before.p95(), "the numbers alone differ");
        let few = now.p95_range().unwrap();
        assert!(few.high_ms.is_none(), "nothing bounds it above");
        assert!(few.low_ms < now.p95());
        assert!(!clear(&now, &before));
    }

    #[test]
    fn a_move_of_two_buckets_over_many_requests_is_clear_both_ways() {
        let (slow, fast) = (route(10_000, 9), route(10_000, 7));
        assert!(clear(&slow, &fast) && clear(&fast, &slow));
        assert!(!clear(&slow, &slow));
        let r = slow.p95_range().unwrap();
        assert!(r.low_ms < slow.p95() && r.high_ms.is_some_and(|h| h >= slow.p95()));
    }

    #[test]
    fn past_the_last_bound_the_range_says_over_and_makes_up_no_end() {
        let open = route(10_000, BUCKETS - 1).p95_range().unwrap();
        assert_eq!(open.high_ms, None);
        assert_eq!(Some(&open.low_ms), BOUNDS_MS.last());
        // Two that are both past it cannot be told apart.
        let a = route(10_000, BUCKETS - 1);
        assert!(!clear(&a, &a));
        assert!(clear(&a, &route(10_000, 7)));
    }

    #[test]
    fn no_request_gives_no_range() {
        assert_eq!(route(0, 5).p95_range(), None);
        assert_eq!(RouteStat::default().p95_range(), None);
    }
}
