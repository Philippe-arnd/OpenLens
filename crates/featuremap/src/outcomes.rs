//! App outcomes (#1077, D-171): what the app is for, each outcome with the
//! KPI that measures it, and the features that serve them.

use serde::{Deserialize, Serialize};

use crate::{FeatureMap, Issue, err, info, valid_key, warn};

/// Maximum app outcomes in a map (#1077, D-171): the few changes the app
/// exists to make, not a list of metrics.
pub const MAX_OUTCOMES: usize = 20;

/// The KPIs an app outcome can be measured by (#1077, D-171): the keys a
/// goal can target (the engine's goal KPIs, retired ones left out; a test
/// there keeps both lists equal), besides `success:<feature>`,
/// `feature_adoption:<feature>` and `not_great:<feature>` (#1124) for the
/// features of the map.
pub const MEASURES: &[&str] = &[
    "error_rate",
    "bounce_rate",
    "avg_secs",
    "task_completion",
    "stickiness",
    "dau",
    "mau",
    "lcp_p75",
    "inp_p75",
    "cls_p75",
    "revenue",
    "recurring_revenue",
    "paid_conversion",
    "signup_rate",
    "weekly_retention",
    "not_great",
    "churn",
    "performance",
    "active_people",
];

/// An app outcome (#1077, D-171): a change the app exists to make in its
/// users' lives or work, in their terms, and the KPI that measures it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outcome {
    /// Stable key, e.g. `daily-reflection`.
    pub key: String,
    /// In the users' terms: `People reflect on their day, most days`.
    pub name: String,
    /// The KPI that measures it, as a goal names it: one of [`MEASURES`],
    /// `success:<feature>`, `feature_adoption:<feature>` or
    /// `not_great:<feature>`.
    pub measure: String,
}

/// Features listed by name in one `info` issue, at most.
const LISTED: usize = 10;

/// The `outcomes:` section and the features' `serves` (#1077, D-171):
/// keys, names and measures; `serves` naming declared outcomes; a warning
/// for an outcome no feature serves, and one `info` issue for the features
/// that serve none (plumbing may, so it is not a warning).
pub(crate) fn validate(m: &FeatureMap, v: &mut Vec<Issue>) {
    if m.outcomes.len() > MAX_OUTCOMES {
        v.push(err(
            "outcomes",
            format!(
                "at most {MAX_OUTCOMES} outcomes: keep the few changes the app exists to make, not every metric"
            ),
        ));
    }
    let mut seen = std::collections::HashSet::new();
    for (i, o) in m.outcomes.iter().enumerate() {
        let p = format!("outcomes[{i}]");
        if !valid_key(&o.key) {
            v.push(err(
                format!("{p}.key"),
                format!(
                    "`{}` is not a valid key: use lowercase letters, digits, `-` or `_`",
                    o.key
                ),
            ));
        }
        if !seen.insert(o.key.as_str()) {
            v.push(err(
                format!("{p}.key"),
                format!("outcome `{}` is declared twice", o.key),
            ));
        }
        if o.name.trim().is_empty()
            || o.name.chars().count() > 120
            || o.name.chars().any(char::is_control)
        {
            v.push(err(
                format!("{p}.name"),
                "say it in the users' terms, 1-120 characters: `People reflect on their day, most days`",
            ));
        }
        if let Err(why) = check_measure(m, &o.measure) {
            v.push(err(format!("{p}.measure"), why));
        }
    }
    for (i, f) in m.features.iter().enumerate() {
        let mut mine = std::collections::HashSet::new();
        for (j, s) in f.serves.iter().enumerate() {
            let p = format!("features[{i}].serves[{j}]");
            if !seen.contains(s.as_str()) {
                v.push(err(
                    p,
                    format!("no outcome `{s}`: list keys of the map's `outcomes:`"),
                ));
            } else if !mine.insert(s.as_str()) {
                v.push(err(p, format!("`{s}` is listed twice")));
            }
        }
    }
    for (i, o) in m.outcomes.iter().enumerate() {
        if !m.features.iter().any(|f| f.serves.contains(&o.key)) {
            v.push(warn(
                format!("outcomes[{i}]"),
                format!(
                    "no feature serves `{}`: add it to the `serves` of the features that move it",
                    o.key
                ),
            ));
        }
    }
    if m.outcomes.is_empty() {
        return;
    }
    let none: Vec<&str> = m
        .features
        .iter()
        .filter(|f| f.serves.is_empty())
        .map(|f| f.key.as_str())
        .collect();
    if !none.is_empty() {
        let more = none.len().saturating_sub(LISTED);
        let names = none
            .iter()
            .take(LISTED)
            .copied()
            .collect::<Vec<_>>()
            .join(", ");
        v.push(info(
            "features",
            format!(
                "{} feature(s) serve no outcome: {names}{}. Fine for plumbing; otherwise add the outcome each one moves to its `serves`",
                none.len(),
                if more > 0 { format!(" and {more} more") } else { String::new() }
            ),
        ));
    }
}

/// Whether `measure` is a KPI OpenLens computes for map `m` (#1077,
/// D-171): one of [`MEASURES`], `success:<feature>` for a feature with a
/// success event, `feature_adoption:<feature>` or `not_great:<feature>`
/// (the share of *Not great* answers on its pages, #1124). Why not, in words that
/// list the valid ones. Only the key is checked: a KPI may still have no
/// value yet (revenue before any amount, for one), which readers say.
///
/// # Errors
/// Why `measure` is not one.
pub fn check_measure(m: &FeatureMap, measure: &str) -> Result<(), String> {
    if MEASURES.contains(&measure) {
        return Ok(());
    }
    let feature = |key: &str| m.features.iter().find(|f| f.key == key);
    if let Some(k) = measure.strip_prefix("success:") {
        return match feature(k) {
            Some(f) if f.success.is_some() => Ok(()),
            Some(_) => Err(format!(
                "`{k}` declares no success event, so `success:{k}` has no value: add its `success:` or pick another measure"
            )),
            None => Err(format!("there is no feature `{k}` in this map")),
        };
    }
    if let Some(k) = measure
        .strip_prefix("feature_adoption:")
        .or_else(|| measure.strip_prefix("not_great:"))
    {
        return match feature(k) {
            Some(_) => Ok(()),
            None => Err(format!("there is no feature `{k}` in this map")),
        };
    }
    if measure == "tasks_per_session" {
        return Err(
            "tasks per session is shown, not judged (D-165): measure `task_completion` instead"
                .into(),
        );
    }
    Err(format!(
        "`{measure}` is not a KPI OpenLens computes; use one of {}, `success:<feature>`, `feature_adoption:<feature>` or `not_great:<feature>`",
        MEASURES
            .iter()
            .map(|k| format!("`{k}`"))
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

impl FeatureMap {
    /// The app outcomes feature `key` serves (a former key counts), in map
    /// order (#1077, D-171).
    pub fn outcomes_of(&self, key: &str) -> Vec<&Outcome> {
        let Some(f) = self
            .current_key(key)
            .and_then(|k| self.features.iter().find(|f| f.key == k))
        else {
            return Vec::new();
        };
        self.outcomes
            .iter()
            .filter(|o| f.serves.contains(&o.key))
            .collect()
    }

    /// The app outcomes `kpi` measures, in map order (#1077, D-171).
    pub fn outcomes_measured_by(&self, kpi: &str) -> Vec<&Outcome> {
        self.outcomes.iter().filter(|o| o.measure == kpi).collect()
    }
}
