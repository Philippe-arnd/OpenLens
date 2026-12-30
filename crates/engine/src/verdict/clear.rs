//! Which way each measure is better, and which changes are clear (#1366,
//! D-397): a definition and an interval, no limit of ours.
//!
//! A change is **clear** when the interval of its difference leaves out
//! zero. Neither its size, nor the sample, nor the age of the release is a
//! condition: the interval already says how little is known. The counts say
//! how many measures moved clearly, never what the release is worth.

use std::collections::HashSet;

use super::Check;

/// A clear change for the better.
pub const BETTER: &str = "better";
/// A clear change for the worse.
pub const WORSE: &str = "worse";

/// How many measures of a comparison changed clearly, each counted once.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Clearly better.
    pub better: usize,
    /// Clearly worse.
    pub worse: usize,
    /// The interval holds zero: no clear change.
    pub unclear: usize,
    /// No interval: a percentile, a mean or a rate per day, or nothing
    /// before.
    pub without_range: usize,
}

impl Check {
    /// This check, for a measure that is better when it is higher (or when
    /// it is lower): it says whether its change is clear.
    #[must_use]
    pub(crate) fn toward(mut self, higher_is_better: bool) -> Self {
        self.higher_is_better = Some(higher_is_better);
        self.clear = match self.interval {
            Some((low, _)) if low > 0.0 => Some(higher_is_better),
            Some((_, high)) if high < 0.0 => Some(!higher_is_better),
            _ => None,
        }
        .map(|better| if better { BETTER } else { WORSE });
        self
    }

    /// What it measures: the same words for a goal or a guardrail and for
    /// the measure it is set on.
    fn measure(&self) -> (&str, &str) {
        match (self.kind, self.key.as_str()) {
            ("goal" | "guardrail", "lcp_p75") => ("vital", "LCP"),
            ("goal" | "guardrail", "inp_p75") => ("vital", "INP"),
            ("goal" | "guardrail", "cls_p75") => ("vital", "CLS"),
            ("goal" | "guardrail", key) => key
                .strip_prefix("success:")
                .map_or(("kpi", key), |feature| ("feature", feature)),
            (kind, key) => (kind, key),
        }
    }

    /// Whether it compares a value: a new error group is listed, and a
    /// changed feature without a rate has only a note.
    fn compares(&self) -> bool {
        self.kind != "errors" && (self.kind != "feature" || self.n.is_some())
    }
}

/// `checks` without the goals and the guardrails set on a measure that is
/// already there: each measure once, in the same order.
#[must_use]
pub fn each_once(checks: &[Check]) -> Vec<&Check> {
    let mut seen = HashSet::new();
    let all = checks.iter();
    all.filter(|c| !c.compares() || seen.insert(c.measure()))
        .collect()
}

/// Count `checks`. A goal or a guardrail on a measure already there is not
/// counted again. A clear change of a measure without a better side, such as
/// the use of a feature that is retiring, is in none of the counts.
#[must_use]
pub fn counts(checks: &[Check]) -> Counts {
    let mut out = Counts::default();
    for c in each_once(checks).into_iter().filter(|c| c.compares()) {
        match (c.clear, c.interval) {
            (Some(BETTER), _) => out.better += 1,
            (Some(_), _) => out.worse += 1,
            (None, None) => out.without_range += 1,
            (None, Some((low, high))) if low <= 0.0 && high >= 0.0 => out.unclear += 1,
            (None, Some(_)) => {}
        }
    }
    out
}
