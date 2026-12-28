//! Comparisons that may be read at any time (#1095, D-243), as pure
//! functions.
//!
//! A usual 95% interval holds for one look at a sample whose size was
//! fixed before. Read every hour, it ends up excluding the truth far more
//! often than 5% of the time. The range here holds at every look at once:
//! over all the looks somebody takes, the chance that it ever excludes the
//! true difference stays about the rate the caller accepted. The price is
//! a wider range.
//!
//! The method is the normal mixture of sequential analysis (Robbins 1970;
//! the *always valid* p-values of Johari, Pekelis and Walsh): the evidence
//! against "no difference" is a likelihood ratio, averaged over the
//! differences around the size the caller cares about. It rests on the
//! normal approximation, so each share's variance is taken after four
//! made-up trials, two of them successes (Agresti and Coull), which keeps
//! the range wide while there is next to no data.
//!
//! It says what the data allow, never whether that is good (D-200).

use serde::Serialize;

/// The size of change a comparison is tuned for when the caller names
/// none: 5 points. The range holds whatever this size; it is narrowest for
/// true differences of about this size.
pub const DEFAULT_EFFECT: f64 = 0.05;
/// The accepted rate of false alarms when the caller names none: that of a
/// 95% interval.
pub const DEFAULT_FALSE_ALARM: f64 = 0.05;

/// `k` out of `n`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Counts {
    /// How many had it.
    pub k: f64,
    /// Out of how many.
    pub n: f64,
}

impl Counts {
    /// `k` of `n`, kept within bounds.
    #[must_use]
    pub fn new(k: f64, n: f64) -> Self {
        let n = if n.is_finite() { n.max(0.0) } else { 0.0 };
        let k = if k.is_finite() { k.clamp(0.0, n) } else { 0.0 };
        Self { k, n }
    }

    /// The share; none out of nothing.
    #[must_use]
    pub fn rate(self) -> Option<f64> {
        (self.n > 0.0).then_some(self.k / self.n)
    }

    /// The variance of the share, after four made-up trials.
    fn variance(self) -> f64 {
        let p = (self.k + 2.0) / (self.n + 4.0);
        p * (1.0 - p) / self.n
    }
}

/// A difference between two shares and its variance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Estimate {
    /// The second share minus the first.
    pub difference: f64,
    /// The variance of that difference.
    pub variance: f64,
}

/// `after` minus `before`; none while a side is empty. `spread` is how
/// much more the shares vary than independent trials would (1: not at
/// all), from [`crate::clusters::spread`].
#[must_use]
pub fn difference(before: Counts, after: Counts, spread: f64) -> Option<Estimate> {
    let (a, b) = (before.rate()?, after.rate()?);
    let spread = if spread.is_finite() {
        spread.max(1.0)
    } else {
        1.0
    };
    Some(Estimate {
        difference: b - a,
        variance: (before.variance() + after.variance()) * spread,
    })
}

/// Half the width of the always-valid range of an estimate of variance
/// `variance`.
#[must_use]
pub fn half_width(variance: f64, effect: f64, false_alarm: f64) -> f64 {
    let t = effect * effect;
    let grown = variance + t;
    (variance * grown / t * (2.0 * (1.0 / false_alarm).ln() + (grown / variance).ln())).sqrt()
}

impl Estimate {
    /// The range that holds the true difference at every look, but for a
    /// share `false_alarm` of the comparisons.
    #[must_use]
    pub fn range(&self, effect: f64, false_alarm: f64) -> (f64, f64) {
        let h = half_width(self.variance, effect, false_alarm);
        (
            (self.difference - h).max(-1.0),
            (self.difference + h).min(1.0),
        )
    }

    /// The evidence against "no difference" so far: how many times better
    /// the data fit a difference of about `effect` than none. It passes
    /// `1 / false_alarm` exactly when the range excludes zero.
    #[must_use]
    pub fn evidence(&self, effect: f64) -> f64 {
        let t = effect * effect;
        let grown = self.variance + t;
        let ln = 0.5 * (self.variance / grown).ln()
            + self.difference * self.difference * t / (2.0 * self.variance * grown);
        // Past this, the exact figure says nothing more.
        ln.exp().min(1e12)
    }

    /// The always-valid p-value: under the accepted rate at some look, the
    /// range excluded zero at that look.
    #[must_use]
    pub fn p_value(&self, effect: f64) -> f64 {
        (1.0 / self.evidence(effect)).min(1.0)
    }
}

#[cfg(test)]
mod tests;
