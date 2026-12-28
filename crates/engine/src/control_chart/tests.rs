use super::*;

const BEFORE: usize = 12;
const AFTER: usize = 20;
const QUIET: f64 = 15.0;
const BUSY: f64 = 200.0;

/// Twelve periods at 10%, then twenty `shift` higher, quiet and busy ones
/// mixed at random.
fn series(rng: &mut Rng, shift: f64) -> Vec<Sample> {
    (0..BEFORE + AFTER)
        .map(|i| {
            let n = if rng.uniform() < 0.5 { QUIET } else { BUSY };
            let p = if i < BEFORE { 0.1 } else { 0.1 + shift };
            Sample {
                value: rng.binomial(n as u32, p) / n,
                n,
            }
        })
        .collect()
}

/// The points after the baseline outside its mean ± 3 standard
/// deviations: what tickets were judged on (D-108).
fn outside_mean_band(s: &[Sample]) -> Vec<bool> {
    let base = &s[..BEFORE];
    let mean = base.iter().map(|x| x.value).sum::<f64>() / BEFORE as f64;
    let var = base.iter().map(|x| (x.value - mean).powi(2)).sum::<f64>() / (BEFORE - 1) as f64;
    s[BEFORE..]
        .iter()
        .map(|x| (x.value - mean).abs() > 3.0 * var.sqrt())
        .collect()
}

/// #1096: in quiet periods, limits that follow the size raise far fewer
/// false alarms than one band for every period.
#[test]
fn quiet_periods_raise_fewer_false_alarms_than_one_band_for_all() {
    let mut rng = Rng::new(1);
    let (mut chart, mut band) = (0, 0);
    for _ in 0..1_000 {
        let s = series(&mut rng, 0.0);
        let Some(f) = fit(Kind::PPrime, &s[..BEFORE]) else {
            continue;
        };
        let old = outside_mean_band(&s);
        for (x, was) in s[BEFORE..].iter().zip(old).filter(|(x, _)| x.n < BUSY) {
            let (low, high) = f.limits(x, 3.0);
            chart += i32::from(x.value < low || x.value > high);
            band += i32::from(was);
        }
    }
    assert!(chart * 3 < band, "{chart} against {band}");
}

/// #1096: a lasting shift shows earlier, thanks to the run rule and to
/// the tighter limits of busy periods.
#[test]
fn a_lasting_shift_shows_earlier_than_with_one_band() {
    let mut rng = Rng::new(2);
    let (mut chart, mut band, mut charts) = (0, 0, 0);
    for _ in 0..1_000 {
        let s = series(&mut rng, 0.05);
        let Some(f) = fit(Kind::PPrime, &s[..BEFORE]) else {
            continue;
        };
        charts += 1;
        let off = f.distances(&s[BEFORE..]);
        let point = off.iter().position(|d| d.abs() > 3.0);
        let run = runs(&off, 8).first().map(|r| r.first + 7);
        let first = [point, run].into_iter().flatten().min().unwrap_or(AFTER);
        chart += first + 1;
        band += outside_mean_band(&s)
            .iter()
            .position(|x| *x)
            .unwrap_or(AFTER)
            + 1;
    }
    assert!(charts > 900, "{charts}");
    assert!(chart * 6 < band * 5, "{chart} against {band}");
}

#[test]
fn the_limits_follow_the_size_and_the_variation_between_periods() {
    let same = |v: f64| Sample { value: v, n: 400.0 };
    let calm = [same(0.10), same(0.11), same(0.10), same(0.09), same(0.10)];
    let wild = [same(0.02), same(0.20), same(0.03), same(0.18), same(0.07)];
    let (calm, wild) = (
        fit(Kind::PPrime, &calm).unwrap(),
        fit(Kind::PPrime, &wild).unwrap(),
    );
    let width = |f: &Fit, n: f64| {
        let (low, high) = f.limits(&Sample { value: 0.1, n }, 3.0);
        high - low
    };
    assert!(width(&calm, 20.0) > width(&calm, 400.0));
    assert!(width(&wild, 400.0) > 2.0 * width(&calm, 400.0));
    // Calmer than chance is still held to chance.
    assert!((calm.sigma - 1.0).abs() < 1e-12, "{calm:?}");
}

#[test]
fn without_enough_periods_or_any_variation_there_are_no_limits() {
    let s = |v: f64| Sample { value: v, n: 50.0 };
    assert!(fit(Kind::PPrime, &[s(0.1), s(0.2), s(0.1)]).is_none());
    assert!(fit(Kind::PPrime, &[s(0.0); 8]).is_none());
    assert!(fit(Kind::PPrime, &[s(1.0); 8]).is_none());
    assert!(fit(Kind::Individuals, &[s(7.0); 8]).is_none());
    assert!(fit(Kind::Individuals, &[s(7.0), s(8.0), s(7.0), s(9.0)]).is_some());
}

#[test]
fn runs_and_trends_are_found_whole_and_a_point_on_the_centre_ends_a_run() {
    let r = runs(&[1.0, 0.5, 2.0, -1.0, -0.1, -3.0, -1.0], 3);
    let stretch = |first, last, up| Stretch { first, last, up };
    assert_eq!(r, [stretch(0, 2, true), stretch(3, 6, false)]);
    assert!(runs(&[1.0, 1.0, 0.0, 1.0, 1.0], 3).is_empty());
    assert!(runs(&[1.0; 9], 0).is_empty());
    let s: Vec<Sample> = [5.0, 1.0, 2.0, 3.0, 4.0, 4.0, 3.0]
        .into_iter()
        .map(|value| Sample { value, n: 1.0 })
        .collect();
    assert_eq!(trends(&s, 4), [stretch(1, 4, true)]);
    assert!(trends(&s, 5).is_empty() && trends(&s, 0).is_empty());
}

/// #1096: every rule states what it costs, and a looser one costs more.
#[test]
fn each_rule_adds_its_false_alarms() {
    let base: Vec<Sample> = (0..12)
        .map(|i| Sample {
            value: if i % 2 == 0 { 0.08 } else { 0.12 },
            n: if i % 3 == 0 { 30.0 } else { 150.0 },
        })
        .collect();
    let watched = vec![
        Sample {
            value: 0.1,
            n: 100.0
        };
        20
    ];
    let f = fit(Kind::PPrime, &base).unwrap();
    let cost = |rules| false_alarms(&f, &base, &watched, rules);
    let usual = cost(Rules::default());
    assert!(usual.run_adds > 0.0 && usual.trend_adds.abs() < 1e-12);
    assert!((usual.any - usual.limits - usual.run_adds).abs() < 1e-9);
    let more = cost(Rules {
        trend: 4,
        ..Rules::default()
    });
    assert!(more.trend_adds > 0.0 && more.any > usual.any, "{more:?}");
    let tight = cost(Rules {
        sigmas: 2.0,
        ..Rules::default()
    });
    assert!(tight.limits > 2.0 * usual.limits, "{tight:?} {usual:?}");
    let short = cost(Rules {
        run: 5,
        ..Rules::default()
    });
    assert!(short.run_adds > usual.run_adds, "{short:?}");
    assert_eq!(cost(Rules::default()), usual, "the same at every read");
}
