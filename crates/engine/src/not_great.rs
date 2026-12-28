//! The share of *Not great* among the mood check's answers as a KPI
//! (#1124, D-187): `not_great` for the app, `not_great:<feature>` for the
//! answers on a feature's pages (D-177). Lower is better. Counts only: no
//! text is read (D-178).
//!
//! A goal reads its weekly series and its value now ([`values`]); a
//! ticket's verdict counts answers, not sessions ([`answers`]), with the
//! floor of D-179: under [`MIN_ANSWERS`] answers on a side, not judged.

use std::collections::BTreeMap;

use openlens_event::names::MOOD;
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::{Filters, Result, int, text};

/// The KPI's key for the whole app; `not_great:<feature>` per feature.
pub const KPI: &str = "not_great";
/// Answers a week needs to be a point of the series, and a side of a
/// ticket's verdict to be judged (D-179).
pub const MIN_ANSWERS: i64 = 3;
/// The days the value now reads: the board's 7 days (D-161).
pub const NOW_DAYS: i64 = 7;
/// The weeks the series covers, as the other weekly KPIs (16 weeks).
const SERIES_DAYS: i64 = 112;

/// The share of *Not great* answers, for the app (key `""`) and per
/// feature (its key).
#[derive(Debug, Clone, Default, Serialize)]
pub struct Weeks {
    /// Per key: (Monday, share) for the weeks with [`MIN_ANSWERS`]
    /// answers or more, oldest first.
    pub series: BTreeMap<String, Vec<(String, f64)>>,
    /// Per key: the value now and the answers behind it: the last
    /// [`NOW_DAYS`] days when they hold [`MIN_ANSWERS`] answers, else the
    /// last week of the series. A key without either has no value.
    pub now: BTreeMap<String, (f64, i64)>,
}

/// Whether `kpi` is this KPI, for the app or a feature.
#[must_use]
pub fn is_kpi(kpi: &str) -> bool {
    key_of(kpi).is_some()
}

/// `""` for `not_great`, the feature for `not_great:<feature>`.
fn key_of(kpi: &str) -> Option<&str> {
    if kpi == KPI {
        return Some("");
    }
    kpi.strip_prefix("not_great:").filter(|f| !f.is_empty())
}

/// The label, direction and kind of `kpi` (lower is better, a share);
/// none for another KPI.
#[must_use]
pub fn info(kpi: &str) -> Option<(String, bool, bool)> {
    let key = key_of(kpi)?;
    let label = if key.is_empty() {
        "Not great answers".to_owned()
    } else {
        format!("Not great answers on {key}")
    };
    Some((label, false, true))
}

/// A KPI's value now, and its weekly series (Monday, value), oldest
/// first.
pub type Values = (Option<f64>, Vec<(String, f64)>);

/// The value now ([`Weeks::now`]) and the weekly series of `kpi`; none
/// for another KPI.
#[must_use]
pub fn values(w: &Weeks, kpi: &str) -> Option<Values> {
    let key = key_of(kpi)?;
    let series = w.series.get(key).cloned().unwrap_or_default();
    Some((w.now.get(key).map(|x| x.0), series))
}

/// The weekly series of `kpi`; none for another KPI.
#[must_use]
pub fn series(w: &Weeks, kpi: &str) -> Option<Vec<(String, f64)>> {
    values(w, kpi).map(|(_, s)| s)
}

/// The answers behind the value now of `kpi` (0 without a value); none
/// for another KPI, whose sizes are sessions.
#[must_use]
pub fn answers(w: &Weeks, kpi: &str) -> Option<i64> {
    let key = key_of(kpi)?;
    Some(w.now.get(key).map_or(0, |x| x.1))
}

/// Fold the answers per (week, feature) and per feature over the last
/// [`NOW_DAYS`] days into [`Weeks`] (pure): every answer counts for the
/// app, and for its feature when its page has one.
#[must_use]
pub fn fold(
    weekly: &[(String, Option<String>, i64, i64)],
    recent: &[(Option<String>, i64, i64)],
) -> Weeks {
    // (bad, answers) per key and week, then per key over the last days.
    let mut per: BTreeMap<String, BTreeMap<String, (i64, i64)>> = BTreeMap::new();
    for (wk, feature, bad, n) in weekly {
        for key in std::iter::once("").chain(feature.as_deref()) {
            let e = per
                .entry(key.to_owned())
                .or_default()
                .entry(wk.clone())
                .or_default();
            e.0 += bad;
            e.1 += n;
        }
    }
    let mut last: BTreeMap<String, (i64, i64)> = BTreeMap::new();
    for (feature, bad, n) in recent {
        for key in std::iter::once("").chain(feature.as_deref()) {
            let e = last.entry(key.to_owned()).or_default();
            e.0 += bad;
            e.1 += n;
        }
    }
    let share = |(bad, n): (i64, i64)| bad as f64 / n as f64;
    let mut out = Weeks::default();
    for (key, weeks) in per {
        let full: Vec<(String, (i64, i64))> = weeks
            .into_iter()
            .filter(|(_, (_, n))| *n >= MIN_ANSWERS)
            .collect();
        if let Some((_, c)) = full.last() {
            out.now.insert(key.clone(), (share(*c), c.1));
        }
        if !full.is_empty() {
            let points = full.into_iter().map(|(wk, c)| (wk, share(c))).collect();
            out.series.insert(key, points);
        }
    }
    for (key, c) in last {
        if c.1 >= MIN_ANSWERS {
            out.now.insert(key, (share(c), c.1));
        }
    }
    out
}

/// Read [`Weeks`]: two queries, the answers per week and feature over 16
/// weeks, and per feature over the last [`NOW_DAYS`] days.
///
/// # Errors
/// When the events cannot be read.
pub async fn weeks(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
) -> Result<Weeks> {
    let q = q.with_params(&f.params()?);
    let src = crate::source(map);
    let (w, w_now, day) = (f.clause(SERIES_DAYS)?, f.clause(NOW_DAYS)?, f.day()?);
    let level = crate::mood_score::level();
    let wk =
        format!("substr(CAST(date_trunc('week', CAST({day} AS TIMESTAMP)) AS VARCHAR), 1, 10)");
    let counts = "sum(CASE WHEN level = 1 THEN 1 ELSE 0 END) AS bad, count(level) AS n";
    let weekly = format!(
        "SELECT wk, feature, {counts} FROM (SELECT {wk} AS wk, feature, {level} AS level \
         FROM {src} WHERE {w} AND event = '{MOOD}') m WHERE level IS NOT NULL GROUP BY 1, 2 LIMIT 100000"
    );
    let now = format!(
        "SELECT feature, {counts} FROM (SELECT feature, {level} AS level \
         FROM {src} WHERE {w_now} AND event = '{MOOD}') m WHERE level IS NOT NULL GROUP BY 1 LIMIT 100000"
    );
    let (a, b) = futures::try_join!(q.sql(project, &weekly), q.sql(project, &now))?;
    let weekly: Vec<(String, Option<String>, i64, i64)> = a
        .rows
        .iter()
        .filter_map(|r| {
            Some((
                text(r, "wk")?,
                text(r, "feature"),
                int(r, "bad"),
                int(r, "n"),
            ))
        })
        .collect();
    let now: Vec<(Option<String>, i64, i64)> = b
        .rows
        .iter()
        .map(|r| (text(r, "feature"), int(r, "bad"), int(r, "n")))
        .collect();
    Ok(fold(&weekly, &now))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_week_counts_from_three_answers_and_every_answer_counts_for_the_app() {
        let wk = |d: &str| d.to_owned();
        let export = Some("export".to_owned());
        let w = fold(
            &[
                (wk("2026-11-30"), export.clone(), 1, 2),
                (wk("2026-11-30"), None, 0, 2),
                (wk("2026-12-07"), export.clone(), 3, 4),
            ],
            &[(export.clone(), 1, 2), (None, 0, 1)],
        );
        // The app: 1 of 4, then 3 of 4; export's first week has 2 answers.
        assert_eq!(
            w.series[""],
            vec![(wk("2026-11-30"), 0.25), (wk("2026-12-07"), 0.75)]
        );
        assert_eq!(w.series["export"], vec![(wk("2026-12-07"), 0.75)]);
        // Now: 3 answers for the app; 2 on export, under the floor, so its
        // last full week stands, with that week's answers.
        assert_eq!(values(&w, "not_great").unwrap().0, Some(1.0 / 3.0));
        assert_eq!(answers(&w, "not_great"), Some(3));
        assert_eq!(values(&w, "not_great:export").unwrap().0, Some(0.75));
        assert_eq!(answers(&w, "not_great:export"), Some(4));
        assert_eq!(answers(&w, "not_great:share"), Some(0));
        assert_eq!(answers(&w, "error_rate"), None);
        assert_eq!(
            info("not_great:export"),
            Some(("Not great answers on export".to_owned(), false, true))
        );
        assert!(!is_kpi("not_great:") && is_kpi("not_great"));
    }
}
