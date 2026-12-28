//! How a ticket's change can be measured, and how long it takes (#1100,
//! D-245): written in the drafted ticket, from the evidence budget. A
//! change that no test can see says so: that is an answer too.

use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;

use crate::evidence::budget::{self, Way, points};
use crate::evidence::{Measure, Scope};
use crate::{Filters, anytime};

/// The share behind a ticket's `metric`, and the feature it is about; none
/// for a metric that is no share of sessions, tasks or answers.
pub(super) fn share_of(metric: &str) -> Option<(Measure, Option<&str>)> {
    match metric {
        "error_rate" => Some((Measure::Errors, None)),
        // `tasks_per_session` tickets read completion (D-165).
        "task_completion" | "tasks_per_session" => Some((Measure::TaskCompletion, None)),
        crate::not_great::KPI => Some((Measure::NotGreat, None)),
        m => m
            .strip_prefix("success:")
            .map(|f| (Measure::TaskCompletion, Some(f)))
            .or_else(|| {
                m.strip_prefix("not_great:")
                    .map(|f| (Measure::NotGreat, Some(f)))
            }),
    }
}

/// The section for the way `w` (pure): its method and its time.
fn says(w: Option<&Way>, r: &budget::Request) -> String {
    let size = points(r.effect);
    let method = w.map_or("release", |w| w.method);
    match w.and_then(|w| w.days_needed) {
        Some(n) => format!(
            "- **Method:** `{method}`, read with `evidence_compare` at any time.\n- **Time:** about {n} days at the traffic of the last 28, for the {size} aimed for.\n"
        ),
        None => format!(
            "- **Method:** not measurable by a test. The {size} aimed for would not show within a year at the traffic of the last 28 days{}. Read sessions and what users say instead (`session_digest`, `feedback`).\n- **Time:** none: do not wait for a number.\n",
            w.and_then(|w| w.detectable)
                .map(|d| format!(
                    "; the smallest change {} days show is {}",
                    r.days,
                    points(d)
                ))
                .unwrap_or_default()
        ),
    }
}

/// The section of a ticket on a metric, behind a flag or not, that should
/// move from its value now to its target, when it has them.
pub(super) async fn section(
    q: &QueryEngine,
    project: &str,
    map: &Option<(FeatureMap, i64)>,
    f: &Filters,
    (metric, flag): (Option<&str>, bool),
    moved: Option<(f64, f64)>,
) -> String {
    let mut out = "\n## How it can be measured\n\n".to_owned();
    let Some((measure, feature)) = metric.and_then(share_of) else {
        out.push_str(match metric {
            Some(_) => {
                "- **Method:** not measurable by a test: this metric is one number per period, not a share. Read it with `evidence_chart`, whose limits say what is normal, when it charts it.\n- **Time:** one more point per whole period after the release.\n"
            }
            None => {
                "- **Method:** not measurable by a test: this ticket has no metric.\n- **Time:** none.\n"
            }
        });
        return out;
    };
    let r = budget::Request {
        effect: moved
            .map(|(now, target)| (target - now).abs())
            .filter(|s| *s > 0.0)
            .unwrap_or(anytime::DEFAULT_EFFECT)
            .clamp(0.001, 1.0),
        days: budget::DEFAULT_DAYS,
        false_alarm: anytime::DEFAULT_FALSE_ALARM,
        power: budget::DEFAULT_POWER,
        rollout: 0.5,
    };
    let scope = Scope {
        q,
        project,
        map: map.as_ref().map(|(m, _)| m),
        f,
        measure,
        feature,
    };
    out.push_str(&match budget::read(&scope, &r).await {
        Ok(b) => {
            let method = if flag { "flag" } else { "release" };
            says(b.ways.iter().find(|w| w.method == method), &r)
        }
        Err(_) => "- **Method:** not known: the traffic behind this metric could not be read. Ask `evidence_budget`.\n- **Time:** not known.\n".to_owned(),
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ticket_names_its_method_and_its_time_or_says_there_is_no_test() {
        let r = budget::Request {
            effect: 0.02,
            days: 28,
            false_alarm: 0.05,
            power: 0.8,
            rollout: 0.5,
        };
        let way = |days_needed| Way {
            method: "release",
            what: "",
            measure: Some("errors"),
            detectable: Some(0.12),
            days_needed,
        };
        let text = says(Some(&way(Some(9))), &r);
        assert!(
            text.contains("`release`") && text.contains("about 9 days"),
            "{text}"
        );
        let text = says(Some(&way(None)), &r);
        assert!(
            text.contains("not measurable by a test") && text.contains("12.0 points"),
            "{text}"
        );
        assert_eq!(
            share_of("success:search"),
            Some((Measure::TaskCompletion, Some("search")))
        );
        assert_eq!(share_of("dau"), None);
    }
}
