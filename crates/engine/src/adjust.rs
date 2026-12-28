//! A flag's difference with each person's earlier behaviour taken out
//! (#1100, D-245), as pure functions: CUPED (Deng, Xu, Kohavi and Walker,
//! 2013), for shares.
//!
//! People differ, and they mostly stay themselves: who failed often before
//! a flag still does with it. What each person did in the days before says
//! part of what they do now, whatever the flag. Taking that part out
//! leaves the same difference on average, with less variance. It holds
//! only when the days before knew nothing of the flag.
//!
//! It is computed from sums over people: no person leaves the query.

use crate::anytime::Estimate;
use crate::clusters::Sums;

/// One side's people in the days before (`k0` of `n0` each, 0 of 0 for
/// somebody new), summed alone and with what they do now.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Before {
    /// People seen in those days.
    pub people: f64,
    /// Σ k0.
    pub k: f64,
    /// Σ n0.
    pub n: f64,
    /// Σ k0².
    pub kk: f64,
    /// Σ k0·n0.
    pub kn: f64,
    /// Σ n0².
    pub nn: f64,
    /// Σ k·k0.
    pub k_k: f64,
    /// Σ k·n0.
    pub k_n: f64,
    /// Σ n·k0.
    pub n_k: f64,
    /// Σ n·n0.
    pub n_n: f64,
}

/// One person's `(k, n)` in the period, then before it.
pub type Pair = ((f64, f64), (f64, f64));

impl Before {
    /// The sums of `people`, each `((k, n), (k0, n0))`.
    #[must_use]
    pub fn of(people: &[Pair]) -> Self {
        people
            .iter()
            .fold(Self::default(), |s, ((k, n), (k0, n0))| Self {
                people: s.people + f64::from(u8::from(*n0 > 0.0)),
                k: s.k + k0,
                n: s.n + n0,
                kk: s.kk + k0 * k0,
                kn: s.kn + k0 * n0,
                nn: s.nn + n0 * n0,
                k_k: s.k_k + k * k0,
                k_n: s.k_n + k * n0,
                n_k: s.n_k + n * k0,
                n_n: s.n_n + n * n0,
            })
    }
}

/// How the days before explain what people do now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Adjustment {
    /// How much of an earlier excess comes back now.
    slope: f64,
    /// The usual share in the days before, both sides together.
    usual: f64,
    /// The share of the variance the days before explain, 0 to 1, less
    /// what chance alone would explain.
    pub explained: f64,
}

/// Learn the adjustment from `sides` together; none when the days before
/// say nothing.
#[must_use]
pub fn learn(sides: &[(Sums, Before)]) -> Option<Adjustment> {
    let (k, n) = sides
        .iter()
        .fold((0.0, 0.0), |(k, n), (_, b)| (k + b.k, n + b.n));
    if n <= 0.0 {
        return None;
    }
    let usual = k / n;
    let (mut now, mut before, mut both, mut people) = (0.0, 0.0, 0.0, 0.0);
    for (s, b) in sides.iter().filter(|(s, _)| s.people >= 2.0 && s.n > 0.0) {
        let p = s.k / s.n;
        // Each person's excess over the usual share: now, before, and one
        // times the other. The excesses now sum to 0 on a side.
        now += s.kk - 2.0 * p * s.kn + p * p * s.nn;
        let excess = b.k - usual * b.n;
        before += b.kk - 2.0 * usual * b.kn + usual * usual * b.nn - excess * excess / s.people;
        both += b.k_k - usual * b.k_n - p * b.n_k + p * usual * b.n_n;
        people += s.people;
    }
    if people < 3.0 || now <= 0.0 || before <= 1e-9 {
        return None;
    }
    let raw = (both * both / (now * before)).min(1.0);
    let explained = 1.0 - (1.0 - raw) * (people - 1.0) / (people - 2.0);
    (explained > 0.0).then_some(Adjustment {
        slope: both / before,
        usual,
        explained,
    })
}

impl Adjustment {
    /// `e`, the second of `sides` minus the first, with the earlier excess
    /// of each side taken out.
    #[must_use]
    pub fn apply(&self, e: &Estimate, sides: &[(Sums, Before); 2]) -> Estimate {
        let excess = |(s, b): &(Sums, Before)| (b.k - self.usual * b.n) / s.n;
        Estimate {
            difference: e.difference - self.slope * (excess(&sides[1]) - excess(&sides[0])),
            variance: e.variance * (1.0 - self.explained).max(0.01),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anytime::difference;
    use crate::clusters::spread;
    use crate::sim::Rng;

    type Person = ((f64, f64), (f64, f64));

    /// 150 people of 20 sessions before and since; with `own`, each keeps
    /// their own rate. The flag adds `gain`.
    fn side(rng: &mut Rng, own: bool, gain: f64) -> (Sums, Before) {
        let people: Vec<Person> = (0..150)
            .map(|_| {
                let rate = if own { 0.1 + 0.6 * rng.uniform() } else { 0.4 };
                let before = (rng.binomial(20, rate), 20.0);
                ((rng.binomial(20, rate + gain), 20.0), before)
            })
            .collect();
        let now: Vec<(f64, f64)> = people.iter().map(|p| p.0).collect();
        (Sums::of(&now), Before::of(&people))
    }

    fn variance(v: &[f64]) -> f64 {
        let mean = v.iter().sum::<f64>() / v.len() as f64;
        v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / v.len() as f64
    }

    /// #1100: on planted data the earlier days take variance out of a
    /// flag's estimate, and leave the difference where it is.
    #[test]
    fn the_days_before_reduce_the_variance_and_keep_the_difference() {
        let mut rng = Rng::new(1100);
        let (mut plain, mut adjusted) = (Vec::new(), Vec::new());
        for _ in 0..400 {
            let sides = [side(&mut rng, true, 0.0), side(&mut rng, true, 0.05)];
            let spread = spread(&[sides[0].0, sides[1].0]);
            let e = difference(sides[0].0.counts(), sides[1].0.counts(), spread).unwrap();
            let a = learn(&sides).unwrap().apply(&e, &sides);
            assert!(a.variance < e.variance, "{a:?} {e:?}");
            plain.push(e.difference);
            adjusted.push(a.difference);
        }
        let (before, after) = (variance(&plain), variance(&adjusted));
        assert!(after < 0.8 * before, "{after} against {before}");
        let mean = adjusted.iter().sum::<f64>() / adjusted.len() as f64;
        assert!((mean - 0.05).abs() < 0.01, "{mean}");
    }

    #[test]
    fn days_before_that_say_nothing_change_next_to_nothing() {
        let mut rng = Rng::new(8);
        let sides = [side(&mut rng, false, 0.0), side(&mut rng, false, 0.0)];
        assert!(learn(&sides).is_none_or(|a| a.explained < 0.1));
        // Nobody was there before.
        let new = |s: Sums| (s, Before::default());
        assert!(learn(&[new(sides[0].0), new(sides[1].0)]).is_none());
        assert!(learn(&[]).is_none());
    }
}
