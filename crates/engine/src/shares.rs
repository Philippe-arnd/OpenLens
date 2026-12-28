//! How a share is written for a person: one rule for every page, email,
//! ticket and sentence (docs/kpis.md, *Rounding*). One decimal under 10%
//! and above 99%, none in between, and never "0%" or "100%" for a share
//! that is neither. API fields keep the unrounded number, and availability
//! has its own decimals.

/// Two shares closer than this are the same one: what a division leaves.
const SAME: f64 = 1e-9;

/// The share `r` (0 to 1) in words: `3.1%`, `38%`, `99.4%`; `0%` and
/// `100%` only when it is exactly that.
#[must_use]
pub fn words(r: f64) -> String {
    if !r.is_finite() {
        return "—".to_owned();
    }
    if r < -SAME {
        return format!("−{}", words(-r));
    }
    let x = r * 100.0;
    if x <= SAME {
        "0%".to_owned()
    } else if (x - 100.0).abs() <= SAME {
        "100%".to_owned()
    } else if x < 0.1 - SAME {
        "<0.1%".to_owned()
    } else if x > 99.0 && x < 100.0 {
        if x < 99.95 {
            format!("{x:.1}%")
        } else {
            ">99.9%".to_owned()
        }
    } else if x < 9.95 {
        format!("{x:.1}%")
    } else {
        format!("{x:.0}%")
    }
}

/// A limit somebody chose (a target, a goal, an alert rule), as they wrote
/// it: `80%`, `99.5%`.
#[must_use]
pub fn limit(r: f64) -> String {
    let s = format!("{:.3}", r * 100.0);
    format!("{}%", s.trim_end_matches('0').trim_end_matches('.'))
}

/// The share `r` written beside the limit `bar`: [`words`], with more
/// decimals when rounding would make a missed limit look met.
#[must_use]
pub fn beside(r: f64, bar: f64) -> String {
    let said = words(r);
    if (r - bar).abs() <= SAME || (said != words(bar) && said != limit(bar)) {
        return said;
    }
    (1..=3)
        .map(|d| {
            (
                format!("{:.d$}%", r * 100.0),
                format!("{:.d$}%", bar * 100.0),
            )
        })
        .find(|(a, b)| a != b)
        .map_or(said, |(a, _)| a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_share_has_a_decimal_only_near_its_ends() {
        for (r, said) in [
            (0.0, "0%"),
            (0.0004, "<0.1%"),
            (0.001, "0.1%"),
            (0.031, "3.1%"),
            (0.05, "5.0%"),
            (0.0994, "9.9%"),
            (0.0997, "10%"),
            (0.1, "10%"),
            (0.384, "38%"),
            (0.99, "99%"),
            (0.9942, "99.4%"),
            (0.9996, ">99.9%"),
            (1.0, "100%"),
            (1.2, "120%"),
            (-0.031, "−3.1%"),
            (f64::NAN, "—"),
        ] {
            assert_eq!(words(r), said, "{r}");
        }
        // 0% and 100% are said of nothing else, whatever the sample.
        for n in [3_i64, 1000, 100_000, 10_000_000] {
            assert_ne!(words(1.0 / n as f64), "0%", "1 of {n}");
            assert_ne!(words((n - 1) as f64 / n as f64), "100%", "all but 1 of {n}");
            assert_eq!(words(n as f64 / n as f64), "100%");
        }
    }

    #[test]
    fn a_limit_reads_as_it_was_written_and_a_miss_never_looks_met() {
        assert_eq!(limit(0.8), "80%");
        assert_eq!(limit(0.995), "99.5%");
        assert_eq!(limit(0.05), "5%");
        assert_eq!(beside(0.6, 0.8), "60%");
        assert_eq!(beside(0.8, 0.8), "80%");
        assert_eq!(beside(0.796, 0.8), "79.6%");
        assert_eq!(beside(0.0503, 0.05), "5.03%");
    }
}
