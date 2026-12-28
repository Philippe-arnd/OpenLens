//! Control charts for small and uneven samples (#1096, D-244), as pure
//! functions: the limits of normal variation, the points outside them, the
//! runs and trends, and the false alarms those rules cost.
//!
//! A share gets a p′ chart (Laney): its limits follow each period's size,
//! and widen by the variation seen between the baseline's periods beyond
//! chance, so a busy week is not held to a line thinner than the app's own
//! ups and downs. A plain number gets an individuals chart. Both measure
//! the variation from one period to the next (the moving range), which a
//! lasting shift inside the baseline inflates less than a standard
//! deviation.
//!
//! The rules are the caller's. A point outside is a fact about a number,
//! never a word about the app (D-200).

use serde::Serialize;

use crate::sim::Rng;

/// Fewest periods with data in a baseline: three steps between periods,
/// under which their variation has no meaning.
pub const MIN_BASELINE: usize = 4;
/// The mean of the range of two standard normal values: turns a mean
/// moving range into a standard deviation.
const RANGE_OF_TWO: f64 = 1.128;
/// Charts simulated to count false alarms.
const SIMULATIONS: u32 = 2_000;

/// Which chart fits the measure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A share per period: limits that follow each period's size.
    PPrime,
    /// One number per period: the same limits for every period.
    Individuals,
}

/// One period: its value, and for a share how many units it is over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    /// The value.
    pub value: f64,
    /// The units of a share, 1 or more; not read for a number.
    pub n: f64,
}

/// The rules the caller chose.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Rules {
    /// The distance of the limits from the centre, in standard deviations.
    pub sigmas: f64,
    /// Points in a row on one side of the centre; 0: not looked for.
    pub run: usize,
    /// Points in a row that keep rising, or falling; 0: not looked for.
    pub trend: usize,
}

impl Default for Rules {
    /// The usual chart: three standard deviations, and eight points on one
    /// side.
    fn default() -> Self {
        Self {
            sigmas: 3.0,
            run: 8,
            trend: 0,
        }
    }
}

/// The normal variation learnt from a baseline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    /// The chart.
    pub kind: Kind,
    /// The centre.
    pub centre: f64,
    /// For a share, how many times wider than chance alone the periods
    /// vary (1 at least); for a number, its standard deviation.
    pub sigma: f64,
}

/// Learn the normal variation from the `baseline`; none under
/// [`MIN_BASELINE`] periods, or when nothing varied in them.
#[must_use]
pub fn fit(kind: Kind, baseline: &[Sample]) -> Option<Fit> {
    if baseline.len() < MIN_BASELINE {
        return None;
    }
    let centre = match kind {
        Kind::PPrime => {
            let n: f64 = baseline.iter().map(|s| s.n).sum();
            baseline.iter().map(|s| s.value * s.n).sum::<f64>() / n
        }
        Kind::Individuals => baseline.iter().map(|s| s.value).sum::<f64>() / baseline.len() as f64,
    };
    let chance = Fit {
        kind,
        centre,
        sigma: 1.0,
    };
    let off = chance.distances(baseline);
    let steps: f64 = off.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
    let sigma = steps / (off.len() - 1) as f64 / RANGE_OF_TWO;
    let (sigma, varied) = match kind {
        Kind::PPrime => (sigma.max(1.0), centre > 0.0 && centre < 1.0),
        Kind::Individuals => (sigma, sigma > 0.0),
    };
    (varied && centre.is_finite() && sigma.is_finite()).then_some(Fit { sigma, ..chance })
}

impl Fit {
    /// One standard deviation of a period like `s`.
    #[must_use]
    pub fn deviation(&self, s: &Sample) -> f64 {
        match self.kind {
            Kind::PPrime => (self.centre * (1.0 - self.centre) / s.n).sqrt() * self.sigma,
            Kind::Individuals => self.sigma,
        }
    }

    /// The limits of a period like `s`; a share stays between 0 and 1.
    #[must_use]
    pub fn limits(&self, s: &Sample, sigmas: f64) -> (f64, f64) {
        let d = sigmas * self.deviation(s);
        let (low, high) = (self.centre - d, self.centre + d);
        match self.kind {
            Kind::PPrime => (low.max(0.0), high.min(1.0)),
            Kind::Individuals => (low, high),
        }
    }

    /// How far each period is from the centre, in standard deviations.
    #[must_use]
    pub fn distances(&self, samples: &[Sample]) -> Vec<f64> {
        samples
            .iter()
            .map(|s| (s.value - self.centre) / self.deviation(s))
            .collect()
    }
}

/// Periods in a row, by their positions, both included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stretch {
    /// The first.
    pub first: usize,
    /// The last.
    pub last: usize,
    /// Above the centre, or rising.
    pub up: bool,
}

/// The stretches of `least` steps or more that keep the same sign: `signs`
/// holds 1, −1 or 0 (which ends a stretch) per position.
fn stretches(signs: impl Iterator<Item = i8>, least: usize) -> Vec<Stretch> {
    let mut out: Vec<Stretch> = Vec::new();
    let (mut start, mut side) = (0, 0);
    // A last 0 closes the stretch under way.
    for (i, s) in signs.chain(std::iter::once(0)).enumerate() {
        if s == side {
            continue;
        }
        if side != 0 && i - start >= least {
            out.push(Stretch {
                first: start,
                last: i - 1,
                up: side > 0,
            });
        }
        (start, side) = (i, s);
    }
    out
}

fn sign(v: f64) -> i8 {
    if v > 0.0 {
        1
    } else if v < 0.0 {
        -1
    } else {
        0
    }
}

/// The runs of `least` points or more on one side of the centre, from
/// their distances to it; none looked for when `least` is 0.
#[must_use]
pub fn runs(distances: &[f64], least: usize) -> Vec<Stretch> {
    if least == 0 {
        return Vec::new();
    }
    stretches(distances.iter().map(|d| sign(*d)), least)
}

/// The trends: `least` points or more that keep rising, or falling; none
/// looked for when `least` is under 2.
#[must_use]
pub fn trends(samples: &[Sample], least: usize) -> Vec<Stretch> {
    if least < 2 {
        return Vec::new();
    }
    let steps = samples.windows(2).map(|w| sign(w[1].value - w[0].value));
    // `n` steps the same way join `n + 1` points.
    stretches(steps, least - 1)
        .into_iter()
        .map(|s| Stretch {
            last: s.last + 1,
            ..s
        })
        .collect()
}

/// The chance that a chart like this one shows something although nothing
/// changed, rule by rule: simulated on a steady app with the same sizes,
/// the same variation and the same baseline.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct FalseAlarms {
    /// A point outside the limits.
    pub limits: f64,
    /// What looking for runs adds.
    pub run_adds: f64,
    /// What looking for trends adds, after the runs.
    pub trend_adds: f64,
    /// Any of the rules.
    pub any: f64,
}

/// Count the false alarms of `rules` over the `watched` periods, after a
/// baseline of the sizes given. The same input gives the same answer.
#[must_use]
pub fn false_alarms(
    fit: &Fit,
    baseline: &[Sample],
    watched: &[Sample],
    rules: Rules,
) -> FalseAlarms {
    let mut rng = Rng::new(1096);
    let mut draw = |s: &Sample| {
        let value = match fit.kind {
            Kind::Individuals => fit.centre + fit.sigma * rng.normal(),
            Kind::PPrime => {
                // Beyond chance, the true share itself moves.
                let beyond = fit.centre * (1.0 - fit.centre) / s.n * (fit.sigma.powi(2) - 1.0);
                let p = fit.centre + beyond.max(0.0).sqrt() * rng.normal();
                rng.binomial(s.n as u32, p.clamp(0.0, 1.0)) / s.n
            }
        };
        Sample { value, n: s.n }
    };
    let (mut limits, mut with_runs, mut any) = (0_u32, 0_u32, 0_u32);
    for _ in 0..SIMULATIONS {
        let before: Vec<Sample> = baseline.iter().map(&mut draw).collect();
        let after: Vec<Sample> = watched.iter().map(&mut draw).collect();
        let Some(learnt) = self::fit(fit.kind, &before) else {
            continue;
        };
        let off = learnt.distances(&after);
        let outside = off.iter().any(|d| d.abs() > rules.sigmas);
        let ran = outside || !runs(&off, rules.run).is_empty();
        limits += u32::from(outside);
        with_runs += u32::from(ran);
        any += u32::from(ran || !trends(&after, rules.trend).is_empty());
    }
    let share = |n: u32| f64::from(n) / f64::from(SIMULATIONS);
    FalseAlarms {
        limits: share(limits),
        run_adds: share(with_runs - limits),
        trend_adds: share(any - with_runs),
        any: share(any),
    }
}

#[cfg(test)]
mod tests;
