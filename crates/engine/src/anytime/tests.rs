use super::*;
use crate::sim::Rng;

const ALPHA: f64 = DEFAULT_FALSE_ALARM;

fn excludes_zero(before: Counts, after: Counts) -> bool {
    let (lo, hi) = difference(before, after, 1.0)
        .unwrap()
        .range(DEFAULT_EFFECT, ALPHA);
    lo > 0.0 || hi < 0.0
}

/// `days` looks, one a day, at a growing side of `per_day` trials against
/// `before`: whether each look excludes zero, and whether the usual test
/// would call the difference significant.
fn looks(
    rng: &mut Rng,
    before: Counts,
    per_day: u32,
    days: u32,
    rate: impl Fn(u32) -> f64,
) -> Vec<(bool, bool)> {
    let (mut k, mut n) = (0.0, 0.0);
    (0..days)
        .map(|d| {
            k += rng.binomial(per_day, rate(d));
            n += f64::from(per_day);
            let after = Counts::new(k, n);
            let p = crate::stats::two_proportions(
                before.k / before.n,
                before.n as i64,
                k / n,
                n as i64,
            );
            (
                excludes_zero(before, after),
                p.is_some_and(|p| p < crate::stats::ALPHA),
            )
        })
        .collect()
}

#[test]
fn the_range_the_evidence_and_the_p_value_agree() {
    let mut rng = Rng::new(7);
    for _ in 0..500 {
        let n = 20.0 + rng.uniform() * 800.0;
        let before = Counts::new(n * rng.uniform(), n);
        let after = Counts::new(n * rng.uniform(), n);
        let e = difference(before, after, 1.0 + rng.uniform()).unwrap();
        // Unclamped, as the evidence is.
        let out = e.difference.abs() > half_width(e.variance, DEFAULT_EFFECT, ALPHA);
        assert_eq!(out, e.evidence(DEFAULT_EFFECT) > 1.0 / ALPHA, "{e:?}");
        assert_eq!(out, e.p_value(DEFAULT_EFFECT) < ALPHA, "{e:?}");
    }
}

#[test]
fn more_data_narrows_the_range_and_a_stricter_rate_or_heavy_users_widen_it() {
    let at = |n: f64, spread: f64, rate: f64| {
        let c = Counts::new(n * 0.2, n);
        let (lo, hi) = difference(c, c, spread)
            .unwrap()
            .range(DEFAULT_EFFECT, rate);
        hi - lo
    };
    assert!(at(2_000.0, 1.0, 0.05) < at(500.0, 1.0, 0.05));
    assert!(at(500.0, 1.0, 0.01) > at(500.0, 1.0, 0.05));
    assert!(at(500.0, 3.0, 0.05) > at(500.0, 1.0, 0.05));
    // Nothing seen on either side is not a proof of no difference.
    let none = difference(Counts::new(0.0, 20.0), Counts::new(0.0, 20.0), 1.0).unwrap();
    let (lo, hi) = none.range(DEFAULT_EFFECT, ALPHA);
    assert!(lo < -0.05 && hi > 0.05, "{lo} {hi}");
    assert!(difference(Counts::new(0.0, 0.0), Counts::new(1.0, 2.0), 1.0).is_none());
}

/// #1095: read every day, the range raises no more false alarms than the
/// rate asked for, where the usual test read the same way raises many
/// times more; and what it says seldom flips back.
#[test]
fn daily_looks_keep_the_accepted_false_alarm_rate() {
    let mut rng = Rng::new(1095);
    for (rate, base) in [(0.02, 1_500), (0.1, 300), (0.5, 300)] {
        let runs = 400;
        let (mut ranged, mut peeked, mut flipped) = (0, 0, 0);
        for _ in 0..runs {
            let before = Counts::new(rng.binomial(base, rate), f64::from(base));
            let seen = looks(&mut rng, before, 20, 60, |_| rate);
            ranged += i32::from(seen.iter().any(|l| l.0));
            peeked += i32::from(seen.iter().any(|l| l.1));
            flipped += i32::from(seen.windows(2).filter(|w| w[0].0 != w[1].0).count() > 1);
        }
        let share = |n: i32| f64::from(n) / f64::from(runs);
        assert!(share(ranged) < ALPHA + 0.04, "{rate}: {}", share(ranged));
        assert!(share(flipped) < ALPHA + 0.04, "{rate}: {}", share(flipped));
        assert!(peeked > 2 * ranged, "{rate}: {peeked} against {ranged}");
    }
}

/// #1095: errors going from 2% to 12% of sessions, at 200 sessions a day,
/// show within the first day.
#[test]
fn a_strong_regression_shows_within_its_first_day() {
    let mut rng = Rng::new(2);
    let runs = 300;
    let seen = (0..runs)
        .filter(|_| {
            let before = Counts::new(rng.binomial(1_400, 0.02), 1_400.0);
            looks(&mut rng, before, 200, 1, |_| 0.12)[0].0
        })
        .count();
    assert!(seen * 10 > runs * 7, "{seen} of {runs}");
}

/// #1095: a gain that disappears. The first weeks exclude zero; the later
/// ones, compared with them, fall back below.
#[test]
fn a_gain_that_disappears_shows_in_the_later_period() {
    let mut rng = Rng::new(3);
    let runs = 200;
    let (mut gained, mut fell) = (0, 0);
    for _ in 0..runs {
        let before = Counts::new(rng.binomial(1_000, 0.4), 1_000.0);
        let first = Counts::new(rng.binomial(1_000, 0.55), 1_000.0);
        let later = Counts::new(rng.binomial(1_000, 0.4), 1_000.0);
        let low = |a, b| {
            difference(a, b, 1.0)
                .unwrap()
                .range(DEFAULT_EFFECT, ALPHA)
                .0
        };
        let high = |a, b| {
            difference(a, b, 1.0)
                .unwrap()
                .range(DEFAULT_EFFECT, ALPHA)
                .1
        };
        gained += i32::from(low(before, first) > 0.0);
        fell += i32::from(high(first, later) < 0.0);
    }
    assert!(gained * 10 > runs * 8, "{gained} of {runs}");
    assert!(fell * 10 > runs * 8, "{fell} of {runs}");
}
