//! Random draws with a fixed seed: the false alarms a control chart costs
//! are simulated (#1096, D-244), and the tests of the statistics too. The
//! same seed gives the same answer; never for a secret or a token.

/// A small generator (SplitMix64).
#[derive(Debug, Clone)]
pub(crate) struct Rng(u64);

impl Rng {
    /// A generator started from `seed`.
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn draw(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Between 0 (included) and 1 (excluded).
    pub(crate) fn uniform(&mut self) -> f64 {
        (self.draw() >> 11) as f64 / (1_u64 << 53) as f64
    }

    /// A standard normal draw (Box and Muller).
    pub(crate) fn normal(&mut self) -> f64 {
        let r = (-2.0 * (1.0 - self.uniform()).ln()).sqrt();
        r * (std::f64::consts::TAU * self.uniform()).cos()
    }

    /// How many of `n` trials of chance `p` succeed: counted from the
    /// distribution when few are expected, else the nearest normal draw.
    pub(crate) fn binomial(&mut self, n: u32, p: f64) -> f64 {
        let trials = f64::from(n);
        if n == 0 || p.is_nan() || p <= 0.0 {
            return 0.0;
        }
        if p >= 1.0 {
            return trials;
        }
        if p > 0.5 {
            return trials - self.binomial(n, 1.0 - p);
        }
        let var = trials * p * (1.0 - p);
        if var > 25.0 {
            let x = trials * p + var.sqrt() * self.normal();
            return x.round().clamp(0.0, trials);
        }
        // Walk the distribution from 0 until it holds the draw.
        let odds = p / (1.0 - p);
        let mut at = (1.0 - p).powf(trials);
        let mut left = self.uniform();
        let mut k = 0.0;
        while left > at && k < trials {
            left -= at;
            at *= odds * (trials - k) / (k + 1.0);
            k += 1.0;
        }
        k
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binomial_draws_have_the_mean_and_spread_they_should() {
        let mut rng = Rng::new(11);
        for (n, p) in [(15, 0.1), (200, 0.02), (400, 0.5), (60, 0.9)] {
            let draws: Vec<f64> = (0..4_000).map(|_| rng.binomial(n, p)).collect();
            let mean = draws.iter().sum::<f64>() / draws.len() as f64;
            let var = draws.iter().map(|d| (d - mean).powi(2)).sum::<f64>() / draws.len() as f64;
            let (m, v) = (f64::from(n) * p, f64::from(n) * p * (1.0 - p));
            assert!((mean - m).abs() < 0.1 * v.sqrt(), "{n} {p}: mean {mean}");
            assert!((var / v - 1.0).abs() < 0.15, "{n} {p}: variance {var}");
        }
        assert!(rng.binomial(0, 0.5).abs() < 1e-12);
        assert!((rng.binomial(5, 1.0) - 5.0).abs() < 1e-12);
    }
}
