//! The short words and the number of a proposal (D-383): the question that a
//! person answers with yes, the amount of work, and the value expected of a
//! measure by a day.

use openlens_featuremap::FeatureMap;

use super::*;
use crate::goals::{KPIS, RETIRED, kpi_info};

/// The longest title, in characters.
const TITLE: usize = 80;
/// The longest amount of work, in characters.
const WORK: usize = 40;

/// The value that an agent expects of a measure. It is beside its
/// prediction, not in it: that one gives a direction, and is scored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expected {
    /// A KPI key, as a goal names it (`error_rate`, `success:<feature>`).
    pub metric: String,
    /// In its units: a share as 0 to 1.
    pub value: f64,
    /// The day it is expected by (YYYY-MM-DD).
    pub by: String,
}

/// The words `s` that a field `what` is given, on one line; none when they
/// are empty.
fn line(what: &str, s: Option<&str>, max: usize) -> Result<Option<String>, Error> {
    let Some(s) = s.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if s.contains(['\n', '\r']) {
        return Err(Error::Invalid(format!("{what}: one line.")));
    }
    let said = crate::findings::text(what, s, max).map_err(Error::Invalid)?;
    Ok(Some(said).filter(|s| !s.is_empty()))
}

/// The title of a proposal.
pub(super) fn title(s: Option<&str>) -> Result<Option<String>, Error> {
    line("title", s, TITLE)
}

/// Its amount of work.
pub(super) fn work(s: Option<&str>) -> Result<Option<String>, Error> {
    line("work", s, WORK)
}

/// Whether OpenLens can measure `metric` in a project with this map.
fn measured(metric: &str, map: Option<&FeatureMap>) -> bool {
    let of_feature = ["success:", "feature_adoption:", "not_great:"]
        .iter()
        .find_map(|family| metric.strip_prefix(family));
    match of_feature {
        Some(f) => map.is_some_and(|m| m.current_key(f).is_some()),
        None => KPIS.iter().any(|k| k.0 == metric) && !RETIRED.contains(&metric),
    }
}

/// What is expected, checked.
pub(super) fn expected(
    e: Option<Expected>,
    map: Option<&FeatureMap>,
    today: NaiveDate,
) -> Result<Option<Expected>, Error> {
    let Some(e) = e else { return Ok(None) };
    let bad = |field: &str, why: &str| Err(Error::Invalid(format!("expected.{field}: {why}")));
    let metric = e.metric.trim();
    if !measured(metric, map) {
        return bad(
            "metric",
            "a KPI of `goals` (error_rate, task_completion…), or success:<feature> with a feature of the map.",
        );
    }
    let share = kpi_info(metric).2;
    if !e.value.is_finite() || !(0.0..=if share { 1.0 } else { 1e12 }).contains(&e.value) {
        return bad(
            "value",
            "a positive number, in the units of the metric (a share as 0 to 1).",
        );
    }
    match NaiveDate::parse_from_str(e.by.trim(), "%Y-%m-%d") {
        Ok(by) if by > today => Ok(Some(Expected {
            metric: metric.to_owned(),
            value: e.value,
            by: ymd(by),
        })),
        _ => bad("by", "a day after today (YYYY-MM-DD)."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused<T: std::fmt::Debug>(r: Result<T, Error>, field: &str) {
        assert!(
            matches!(&r, Err(Error::Invalid(m)) if m.starts_with(field)),
            "{field}: {r:?}"
        );
    }

    #[test]
    fn a_title_and_an_amount_of_work_are_one_short_line() {
        let ok = title(Some(" Ask for the address in the form? ")).unwrap();
        assert_eq!(ok.as_deref(), Some("Ask for the address in the form?"));
        assert_eq!(title(Some("  ")).unwrap(), None);
        assert_eq!(work(None).unwrap(), None);
        assert!(title(Some(&"é".repeat(TITLE))).is_ok());
        refused(title(Some(&"é".repeat(TITLE + 1))), "title");
        refused(title(Some("Two\nlines")), "title");
        refused(work(Some(&"x".repeat(WORK + 1))), "work");
    }

    #[test]
    fn what_is_expected_can_be_measured_later() {
        let map = openlens_featuremap::parse(
            "version: 1\nfeatures:\n  - key: search\n    name: Search\n    entry: { routes: ['/search'] }\n",
        )
        .map;
        let today = NaiveDate::from_ymd_opt(2026, 12, 30).unwrap();
        let of = |metric: &str, value: f64, by: &str| {
            let e = Expected {
                metric: metric.into(),
                value,
                by: by.into(),
            };
            expected(Some(e), map.as_ref(), today)
        };
        assert!(of("success:search", 0.6, "2027-01-15").unwrap().is_some());
        assert!(of("lcp_p75", 1800.0, "2026-12-31").is_ok());
        assert_eq!(expected(None, None, today).unwrap(), None);
        for metric in ["success:nope", "clicks", "tasks_per_session", ""] {
            refused(of(metric, 0.6, "2027-01-15"), "expected.metric");
        }
        for value in [1.5, -0.1, f64::NAN] {
            refused(of("error_rate", value, "2027-01-15"), "expected.value");
        }
        for by in ["2026-12-30", "2026-01-01", "soon"] {
            refused(of("error_rate", 0.1, by), "expected.by");
        }
    }

    /// A proposal without the new fields is written as before, so the mark
    /// that somebody read before the update still holds (D-325).
    #[test]
    fn a_proposal_without_them_is_written_as_before() {
        let ticket = serde_json::json!({"fp": "f1", "kind": "finding", "subject": "1",
            "title": "Checkouts", "metric": null, "baseline": null, "baseline_n": 0,
            "target": null, "up": false, "created": "2026-12-01"});
        let stored = serde_json::json!({"day": "2026-12-01", "note": "Shorten the form",
            "draft": {"ticket": ticket, "markdown": "## Problem"},
            "recommendation": "Shorten it."});
        let p: Proposal = serde_json::from_value(stored).unwrap();
        let v = serde_json::to_value(&p).unwrap();
        for k in ["title", "work", "expected"] {
            assert!(v.get(k).is_none(), "{k}: {v}");
        }
        let finding = Finding {
            kind: noted::KIND.into(),
            subject: "1".into(),
            title: "Checkouts".into(),
            evidence: Vec::new(),
            links: Vec::new(),
            priority: None,
            written: None,
            app_outcomes: Vec::new(),
            numbers: Vec::new(),
        };
        let before = seen::mark(&finding, Some(&p));
        let asked = Proposal {
            title: Some("Shorten the form?".into()),
            ..p.clone()
        };
        assert_ne!(seen::mark(&finding, Some(&asked)), before);
        let longer = Proposal {
            work: Some("two days".into()),
            ..p
        };
        assert_ne!(seen::mark(&finding, Some(&longer)), before);
    }
}
