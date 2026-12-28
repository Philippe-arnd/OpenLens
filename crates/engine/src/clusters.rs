//! Several sessions of one person are not independent trials (#1095,
//! D-243): somebody whose browser fails fails every day. The spread says
//! how much more a share varies than independent trials would, measured
//! between people (the *design effect* of survey sampling), so one heavy
//! user cannot pass for a crowd. It is computed from sums: no person
//! leaves the query.

use serde::Serialize;

use crate::anytime::Counts;

/// One side of a comparison, summed over its people: with `k` of `n` per
/// person.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Sums {
    /// People.
    pub people: f64,
    /// Σ k.
    pub k: f64,
    /// Σ n.
    pub n: f64,
    /// Σ k².
    pub kk: f64,
    /// Σ k·n.
    pub kn: f64,
    /// Σ n².
    pub nn: f64,
}

impl Sums {
    /// The counts, whoever they come from.
    #[must_use]
    pub fn counts(&self) -> Counts {
        Counts::new(self.k, self.n)
    }

    /// The sums of `people`, each `(k, n)`.
    #[must_use]
    pub fn of(people: &[(f64, f64)]) -> Self {
        people.iter().fold(Self::default(), |s, (k, n)| Self {
            people: s.people + 1.0,
            k: s.k + k,
            n: s.n + n,
            kk: s.kk + k * k,
            kn: s.kn + k * n,
            nn: s.nn + n * n,
        })
    }
}

/// How many times more the shares of `sides` vary than independent trials
/// would: 1 at least. Measured on the sides with 2 people or more; 1 when
/// there is none (one person's sessions are then taken as independent).
/// When nothing varies on any side, a person counts once.
#[must_use]
pub fn spread(sides: &[Sums]) -> f64 {
    let (mut between, mut trials, mut n, mut people) = (0.0, 0.0, 0.0, 0.0);
    for s in sides.iter().filter(|s| s.people >= 2.0 && s.n > 0.0) {
        let p = s.k / s.n;
        let squares = (s.kk - 2.0 * p * s.kn + p * p * s.nn).max(0.0);
        between += squares * s.people / (s.people - 1.0);
        trials += s.n * p * (1.0 - p);
        n += s.n;
        people += s.people;
    }
    if people < 2.0 {
        return 1.0;
    }
    if trials <= 0.0 {
        return (n / people).max(1.0);
    }
    (between / trials).max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::Rng;

    #[test]
    fn independent_sessions_have_no_spread_and_repeated_ones_do() {
        let mut rng = Rng::new(5);
        let mut side = |own: bool| {
            let people: Vec<(f64, f64)> = (0..400)
                .map(|_| {
                    // Each person's own rate, or the same for everyone.
                    let p = match own {
                        true if rng.uniform() < 0.2 => 0.9,
                        true => 0.0,
                        false => 0.18,
                    };
                    (rng.binomial(10, p), 10.0)
                })
                .collect();
            Sums::of(&people)
        };
        let (alike, apart) = (side(false), side(true));
        assert!(spread(&[alike]) < 1.5, "{}", spread(&[alike]));
        assert!(spread(&[apart]) > 4.0, "{}", spread(&[apart]));
        // One person: nothing to compare, and nothing breaks.
        assert!((spread(&[Sums::of(&[(3.0, 9.0)])]) - 1.0).abs() < 1e-12);
        // Nobody failed: ten people are ten, not a hundred sessions.
        assert!((spread(&[Sums::of(&[(0.0, 10.0); 10])]) - 10.0).abs() < 1e-9);
        assert!((spread(&[]) - 1.0).abs() < 1e-12);
    }

    /// Heavy users on both sides, nothing changed: counting their sessions
    /// as independent raises false alarms that the spread takes away.
    #[test]
    fn heavy_users_raise_no_false_alarm_once_the_spread_counts() {
        use crate::anytime::{DEFAULT_EFFECT, DEFAULT_FALSE_ALARM, difference};
        let mut rng = Rng::new(6);
        let mut side = || {
            let people: Vec<(f64, f64)> = (0..40)
                .map(|_| {
                    let p = if rng.uniform() < 0.3 { 0.8 } else { 0.05 };
                    (rng.binomial(30, p), 30.0)
                })
                .collect();
            Sums::of(&people)
        };
        let (mut naive, mut fair) = (0, 0);
        let runs = 300;
        for _ in 0..runs {
            let (a, b) = (side(), side());
            let out = |spread: f64| {
                let e = difference(a.counts(), b.counts(), spread).unwrap();
                i32::from(e.p_value(DEFAULT_EFFECT) < DEFAULT_FALSE_ALARM)
            };
            naive += out(1.0);
            fair += out(spread(&[a, b]));
        }
        assert!(naive > 3 * fair.max(1), "{naive} against {fair}");
        assert!(fair * 100 < runs * 8, "{fair} of {runs}");
    }
}
