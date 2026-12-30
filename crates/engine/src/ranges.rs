//! How sure a rate is (#1097, D-240): the 95% range of a share, the range
//! of a change between two shares, and the cautious figures a list is
//! ranked on.
//!
//! A range is information. It filters nothing and judges nothing (D-200):
//! a rate of 2 out of 2 is shown as 100%, with a range that starts at 34%.
//!
//! - A share's range is the Wilson score interval ([`stats::wilson`]), one
//!   formula at every size, always within 0 and 1.
//! - A change's range is Newcombe's hybrid of the two shares' intervals.
//! - A list ordered by a share is ordered on the range's careful end: a
//!   small group is pulled back in proportion to how little is known of
//!   it, so 2 of 2 never comes before 80 of 100. The share stays as
//!   measured beside it.
//!
//! Both intervals take the counted things as independent. Sessions of one
//! person are not quite, so a range on sessions is a little too narrow
//! (docs/kpis.md).

use serde::{Deserialize, Serialize};

use crate::stats;

/// A 95% range, on the scale of the figure it belongs to (0 to 1 for a
/// share, −1 to 1 for a change between two shares).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Range {
    /// The low end.
    pub low: f64,
    /// The high end.
    pub high: f64,
}

impl Range {
    /// The range of the share `k` out of `n`; none when nothing was
    /// counted. `k` is held within 0 and `n`.
    #[must_use]
    pub fn of(k: i64, n: i64) -> Option<Self> {
        stats::wilson(k, n).map(|(low, high)| Self::rounded(low, high))
    }

    /// Four decimals, rounded outwards: a range is not known better than
    /// that, and the figure stays inside it.
    fn rounded(low: f64, high: f64) -> Self {
        Self {
            low: (low * 1e4).floor() / 1e4,
            high: (high * 1e4).ceil() / 1e4,
        }
    }

    /// [`Self::of`] from the share itself and what it is out of, for a
    /// share a query already divided.
    #[must_use]
    pub fn of_share(share: f64, n: i64) -> Option<Self> {
        if !share.is_finite() {
            return None;
        }
        Self::of((share * n as f64).round() as i64, n)
    }
}

/// The range of the change from the share `before` to the share `after`
/// (each a count and what it is out of), as a difference: +0.1 is ten
/// points up. None when either side counted nothing.
#[must_use]
pub fn change(before: (i64, i64), after: (i64, i64)) -> Option<Range> {
    let side = |(k, n): (i64, i64)| {
        let (low, high) = stats::wilson(k, n)?;
        Some((k.clamp(0, n) as f64 / n as f64, low, high))
    };
    let ((b, b_low, b_high), (a, a_low, a_high)) = (side(before)?, side(after)?);
    let d = a - b;
    Some(Range::rounded(
        (d - (a - a_low).hypot(b_high - b)).clamp(-1.0, 1.0),
        (d + (a_high - a).hypot(b - b_low)).clamp(-1.0, 1.0),
    ))
}

/// What a list of shares is ordered on, highest first: the low end of the
/// range, 0 when nothing was counted.
#[must_use]
pub fn at_least(k: i64, n: i64) -> f64 {
    stats::wilson(k, n).map_or(0.0, |(low, _)| low)
}

/// What a list of shares is ordered on, lowest first: the high end of the
/// range, 1 when nothing was counted.
#[must_use]
pub fn at_most(k: i64, n: i64) -> f64 {
    stats::wilson(k, n).map_or(1.0, |(_, high)| high)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The range holds the share, and narrows as the group grows.
    #[test]
    fn a_range_holds_its_share_and_narrows_with_more_people() {
        let mut width = f64::INFINITY;
        for n in [5, 50, 500, 5_000] {
            let r = Range::of(n * 3 / 5, n).unwrap();
            assert!(r.low < 0.6 && 0.6 < r.high, "{r:?}");
            assert!(r.high - r.low < width);
            width = r.high - r.low;
        }
        assert!(Range::of(0, 0).is_none());
    }

    /// The issue's own case: 2 of 2 ranks below 80 of 100, whatever the
    /// other groups do, and 0 of 2 is not a crisis next to 20 of 100.
    #[test]
    fn a_tiny_group_never_leads_a_ranking() {
        assert!(at_least(2, 2) < at_least(80, 100));
        assert!(at_most(0, 2) > at_most(20, 100));
        // At the same size, the better share still leads.
        assert!(at_least(90, 100) > at_least(80, 100));
        // Nothing counted comes last in both orders.
        assert!(at_least(0, 0) <= at_least(0, 5) && at_most(0, 0) >= at_most(5, 5));
    }

    /// A change's range holds the change, has its sign turned when the
    /// sides are swapped, and holds zero when a few people moved.
    #[test]
    fn a_change_has_a_range_too() {
        let r = change((80, 100), (40, 100)).unwrap();
        assert!(r.low < -0.4 && -0.4 < r.high && r.high < 0.0, "{r:?}");
        let back = change((40, 100), (80, 100)).unwrap();
        assert!((r.low + back.high).abs() < 1e-9 && (r.high + back.low).abs() < 1e-9);
        let few = change((2, 3), (1, 3)).unwrap();
        assert!(few.low < 0.0 && few.high > 0.0, "{few:?}");
        assert!(change((0, 0), (1, 3)).is_none());
        // Everybody of a team of 3 left: a smaller sure fall than the
        // large account that lost half of its active users.
        let small = change((3, 3), (0, 3)).unwrap();
        assert!(small.high > r.high, "{small:?} {r:?}");
    }
}
