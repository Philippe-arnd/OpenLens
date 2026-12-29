//! Variant readouts of experiments and flags. Moved out of lib.rs as is (#307).

use super::*;

/// One arm of a flag's experiment (#252).
#[derive(Debug, Clone, Serialize)]
pub struct VariantRow {
    /// Variant key.
    pub variant: String,
    /// Everyone who got it, logged in or not: an experiment can target
    /// visitors (#1170, D-195).
    pub all_visitors: i64,
    /// Share of them reaching a success event (any feature use without
    /// success events) since they got it.
    pub value_rate: f64,
    /// Share of their sessions with an error, since they got it.
    pub error_rate: f64,
    /// Visitors who reached value.
    pub reached: i64,
    /// Their sessions since they got it.
    pub sessions: i64,
    /// The arm the others are compared with (#279): `control` when there
    /// is one, else the flag's first variant.
    pub baseline: bool,
    /// The value rate against the baseline's (none for the baseline).
    pub value: Option<ArmDifference>,
    /// The error rate (per session) against the baseline's.
    pub error: Option<ArmDifference>,
}

impl VariantRow {
    /// Its sessions with an error.
    fn failed(&self) -> i64 {
        (self.error_rate * self.sessions as f64).round() as i64
    }
}

/// An arm's rate against the baseline's: numbers, whatever the sample, and
/// no word on them (D-253).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ArmDifference {
    /// The arm's rate less the baseline's (0.02 is 2 points).
    pub difference: f64,
    /// The 95% interval of the difference.
    pub interval: (f64, f64),
    /// Two-proportion p-value, for this arm alone; none when both rates are
    /// 0 or 1.
    pub p: Option<f64>,
}

impl ArmDifference {
    /// `k` of `n` against `base_k` of `base_n`; none with nobody on a side.
    #[must_use]
    pub fn of(k: i64, n: i64, base_k: i64, base_n: i64) -> Option<Self> {
        let interval = stats::difference(k, n, base_k, base_n)?;
        let (a, b) = (k as f64 / n as f64, base_k as f64 / base_n as f64);
        Some(Self {
            difference: a - b,
            interval,
            p: stats::two_proportions(a, n, b, base_n),
        })
    }
}

/// Compare every arm with the baseline (`control`, else the first of
/// `order`, else the first row).
pub fn compare_variants(rows: &mut [VariantRow], order: &[String]) {
    let base = rows
        .iter()
        .position(|r| r.variant == "control")
        .or_else(|| {
            order
                .iter()
                .find_map(|k| rows.iter().position(|r| &r.variant == k))
        })
        .or(if rows.is_empty() { None } else { Some(0) });
    let Some(b) = base else { return };
    let (bv, bu, be, bs) = (
        rows[b].reached,
        rows[b].all_visitors,
        rows[b].failed(),
        rows[b].sessions,
    );
    for (i, r) in rows.iter_mut().enumerate() {
        r.baseline = i == b;
        if i != b {
            r.value = ArmDifference::of(r.reached, r.all_visitors, bv, bu);
            r.error = ArmDifference::of(r.failed(), r.sessions, be, bs);
        }
    }
}

/// The arms of a flag with variants, last 30 days, from `$variants`. A
/// person counts from their first event with the variant: what they did
/// before owes nothing to it (D-280).
pub async fn variant_readout(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    flag: &str,
    order: &[String],
) -> Result<Vec<VariantRow>> {
    let q = &q.with_params(&f.params()?);
    if flag.is_empty()
        || !flag
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    {
        return Err(EngineError::InvalidFilter("flag key"));
    }
    let src = source(map);
    let w = f.clause(30)?;
    let successes: Vec<String> = map
        .map(|m| {
            m.features
                .iter()
                .filter_map(|x| x.success.clone())
                .collect()
        })
        .unwrap_or_default();
    let ok = if successes.is_empty() {
        "e.feature IS NOT NULL".to_owned()
    } else {
        crate::keylist::among("e.event", successes.iter().map(String::as_str))?
    };
    let sql = format!(
        "WITH v AS (SELECT distinct_id, min(variant) AS variant, min(timestamp) AS since FROM \
           (SELECT on_day(distinct_id, timestamp) AS distinct_id, timestamp, regexp_match(properties, '\"\\$variants\":\"(?:[^\"]*,)?{flag}=([a-z0-9_-]+)')[1] AS variant FROM {src} WHERE {w} AND {NOT_SERVER}) \
           WHERE variant IS NOT NULL GROUP BY distinct_id), \
         e AS (SELECT on_day(distinct_id, timestamp) AS distinct_id, session_id, event, feature, timestamp FROM {src} WHERE {w}) \
         SELECT v.variant, count(DISTINCT v.distinct_id) AS visitors, \
                count(DISTINCT CASE WHEN {ok} THEN e.distinct_id END) AS reached, \
                count(DISTINCT e.session_id) AS sessions, \
                count(DISTINCT CASE WHEN e.event = '$error' THEN e.session_id END) AS err \
         FROM v JOIN e ON v.distinct_id = e.distinct_id AND e.timestamp >= v.since \
         GROUP BY v.variant ORDER BY v.variant"
    );
    let mut rows: Vec<VariantRow> = q
        .sql(project, &sql)
        .await?
        .rows
        .iter()
        .filter_map(|r| {
            let all_visitors = int(r, "visitors");
            let sessions = int(r, "sessions");
            Some(VariantRow {
                variant: text(r, "variant")?,
                all_visitors,
                value_rate: int(r, "reached") as f64 / all_visitors.max(1) as f64,
                error_rate: int(r, "err") as f64 / sessions.max(1) as f64,
                reached: int(r, "reached"),
                sessions,
                baseline: false,
                value: None,
                error: None,
            })
        })
        .collect();
    compare_variants(&mut rows, order);
    // The rates and their ranges are of people counted once a day; what is
    // shown is the average of the days (D-322).
    let daily = q.daily(project).await?.of_all();
    for r in &mut rows {
        for n in [&mut r.all_visitors, &mut r.reached] {
            *n = Span::days(30).mean(daily, *n);
        }
    }
    Ok(rows)
}

#[cfg(test)]
mod variant_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn row(variant: &str, all_visitors: i64, reached: i64, sessions: i64, err: i64) -> VariantRow {
        VariantRow {
            variant: variant.into(),
            all_visitors,
            value_rate: reached as f64 / all_visitors as f64,
            error_rate: err as f64 / sessions as f64,
            reached,
            sessions,
            baseline: false,
            value: None,
            error: None,
        }
    }

    #[test]
    fn arms_are_compared_with_control_in_numbers_whatever_the_sample() {
        let mut rows = vec![
            row("long", 400, 120, 800, 40),
            row("control", 400, 80, 800, 40),
            row("short", 20, 15, 30, 1),
        ];
        compare_variants(
            &mut rows,
            &["long".into(), "control".into(), "short".into()],
        );
        assert!(rows[1].baseline && !rows[0].baseline);
        let long = rows[0].value.unwrap();
        assert!((long.difference - 0.1).abs() < 1e-9, "30% less 20%");
        assert!(long.interval.0 > 0.0, "400 each: the interval leaves out 0");
        let same = rows[0].error.unwrap();
        assert!(same.difference.abs() < 1e-9 && same.interval.0 < 0.0);
        assert!(same.p > long.p, "the same error rate");
        // 20 visitors are compared too, with a wider interval.
        let short = rows[2].value.unwrap();
        let width = |a: ArmDifference| a.interval.1 - a.interval.0;
        assert!(short.p.is_some() && width(short) > width(long));
        assert_eq!(rows[1].value, None, "the baseline is compared with nothing");
        // No control: the flag's first variant.
        let mut rows = vec![row("a", 100, 10, 100, 1), row("b", 100, 10, 100, 1)];
        compare_variants(&mut rows, &["b".into(), "a".into()]);
        assert!(rows[1].baseline);
        assert!(rows[0].value.is_some() && rows[1].value.is_none());
    }
}
