//! The alerts that judged an app on limits OpenLens had chosen, stopped
//! once and for all (#1143, D-204). Each one that was on becomes a draft
//! with its former values: it sends nothing until someone accepts it.
//!
//! [`run`] is called at every start. The drafts and the channels are made
//! once per instance, project by project, so a start cut short goes on at
//! the next one and nothing is done twice. It sends no message: the
//! incidents these alerts left open are closed with the reason, and what
//! quiet hours held for them is dropped. That part is done at every start:
//! someone may have gone back to the version before for a while.

use openlens_meta::alert_rules::{JUDGED_STOPPED, NewChange};
use openlens_meta::{Meta, MetaError, Project};
use serde_json::Value;

use super::{Condition, Measure, Rule, State};
use crate::commands::alert_channels::Config;
use crate::environments::split_incident_rule;

/// Who the history names for these drafts.
pub const AUTHOR: &str = "OpenLens upgrade";
/// What the history says was done.
pub const ACTION: &str = "upgrade";
/// Written after the cause of the incidents closed.
const WHY: &str = "closed by the upgrade: this alert is now a draft rule";
/// Why, for a monitored environment: no rule can watch one.
const WHY_ENV: &str =
    "closed by the upgrade: this alert is stopped, and alert rules watch production only";
/// The project setting that says it was done.
const DONE: &str = "judged_alerts_stopped";
/// The groups of a channel's routing that lost an alert.
const MOVED: [&str; 3] = ["traffic", "failing", "regressions"];
/// Those that lost all of them.
const GONE: [&str; 2] = ["traffic", "failing"];

/// A stopped alert, as a draft.
struct Former {
    key: &'static str,
    /// What it was, for the person who decides.
    was: &'static str,
    rule: Rule,
}

/// The stopped alerts that were on. `on` reads a former switch; `target`:
/// production has an availability target; `jobs`: a job has checked in.
fn former(on: impl Fn(&str) -> bool, target: bool, jobs: bool) -> Vec<Former> {
    let above = |measure, value| Rule {
        measure,
        value: Some(value),
        ..Rule::default()
    };
    let mut out = Vec::new();
    if on("traffic") {
        out.push(Former {
            key: "was-traffic-stopped",
            was: "It spoke after 3 to 120 minutes without an event, by the usual pace at that hour. 120 is the longest wait; it watched nights and weekends too.",
            rule: Rule {
                condition: Condition::Nothing,
                window_minutes: 120,
                ..Rule::default()
            },
        });
    }
    if on("failing") {
        out.push(Former {
            key: "was-failing-requests",
            was: "It spoke from 5 people in 15 minutes, when that was also 3 times the usual number.",
            rule: Rule {
                window_minutes: 15,
                ..above(Measure::FailedRequests, 4.0)
            },
        });
        out.push(Former {
            key: "was-failing-routes",
            was: "It spoke from 10% of 20 requests in an hour, when that was also 3 times the week before. A key action ignored quiet hours: tick urgent for the same.",
            rule: Rule {
                min_sample: 20,
                ..above(Measure::Route5xx, 10.0)
            },
        });
        out.push(Former {
            key: "was-failing-hosts",
            was: "It spoke from 25% of 10 calls in 20 minutes, when that was also 3 times the week before, once it had lasted 15 minutes.",
            rule: Rule {
                window_minutes: 20,
                min_sample: 10,
                wait_minutes: 15,
                ..above(Measure::DependencyFailures, 25.0)
            },
        });
    }
    if on("regressions") {
        out.push(Former {
            key: "was-regressions",
            was: "It spoke when a release, or a flag, had half as many errors again as the one before. A rule compares a day with the same day a week before.",
            rule: Rule {
                condition: Condition::Rises,
                window_minutes: 1440,
                min_sample: 16,
                ..above(Measure::ErrorSessions, 50.0)
            },
        });
        out.push(Former {
            key: "was-slow-pages",
            was: "It spoke when a Web Vital was rated poor over 7 days, on 8 measurements. For LCP that is above 4000 ms.",
            rule: Rule {
                subject: Some("LCP".into()),
                window_minutes: super::MAX_WINDOW,
                min_sample: 8,
                ..above(Measure::WebVital, 4000.0)
            },
        });
        out.push(Former {
            key: "was-new-errors",
            was: "It spoke when 2 people met an error first seen in the last hour.",
            rule: above(Measure::NewError, 1.0),
        });
    }
    if on("budget_burn") && target {
        out.push(Former {
            key: "was-budget-burning",
            was: "It spoke when, at the last day's rate, the error budget had 2 days left. An alert still goes out when it is spent.",
            rule: Rule {
                condition: Condition::Below,
                ..above(Measure::ErrorBudget, 2.0)
            },
        });
    }
    if jobs {
        out.push(Former {
            key: "was-late-jobs",
            was: "It spoke when a job had not run for 1.5 times its usual gap. A job that declares its schedule (expectEvery) still alerts by itself.",
            rule: above(Measure::JobGap, 150.0),
        });
        out.push(Former {
            key: "was-slower-jobs",
            was: "It spoke when a run took twice its usual time.",
            rule: above(Measure::JobTime, 200.0),
        });
    }
    out
}

/// Whether incidents of this rule came from a stopped alert. `declared`:
/// the jobs that declared their schedule, whose missed runs stay a fact.
fn stopped(rule: &str, declared: &[String]) -> bool {
    let check = split_incident_rule(rule).map_or(rule, |(_, c)| c);
    if let Some((slug, kind)) = check.strip_prefix("job:").and_then(|r| r.rsplit_once(':')) {
        return kind == "slower" || (kind == "missed" && !declared.iter().any(|d| d == slug));
    }
    matches!(check, "traffic" | "failing" | "budget_burn")
        || ["insight:", "error:", "key:", "route:", "dep:"]
            .iter()
            .any(|p| check.starts_with(p))
}

/// Stop the former alerts of every project: close and drop what they left,
/// then make the drafts, once. Returns how many drafts were made.
///
/// # Errors
/// The store: what is left is done at the next call.
pub fn run(meta: &Meta, now: i64) -> Result<usize, MetaError> {
    let projects = meta.projects()?;
    for p in &projects {
        clean(meta, &p.id, now)?;
    }
    if meta.setting(JUDGED_STOPPED)?.is_some_and(|v| !v.is_empty()) {
        return Ok(0);
    }
    let mut made = 0;
    for p in projects {
        if meta.project_setting(&p.id, DONE)?.is_none() {
            made += project(meta, &p, now)?;
            meta.set_project_setting(&p.id, DONE, &now.to_string())?;
        }
    }
    channels(meta)?;
    meta.set_setting(JUDGED_STOPPED, &now.to_string())?;
    Ok(made)
}

/// A message quiet hours hold: title, text, rule, whether it says an end.
pub(crate) type Held = (String, String, String, bool);

/// The jobs that declared their schedule: missing it is a fact.
fn declared(meta: &Meta, project: &str) -> Result<Vec<String>, MetaError> {
    Ok(meta
        .jobs(project)?
        .into_iter()
        .filter(|j| j.expect_every.is_some())
        .map(|j| j.slug)
        .collect())
}

/// `held` without what a stopped alert left there.
pub(crate) fn still_sent(
    meta: &Meta,
    project: &str,
    mut held: Vec<Held>,
) -> Result<Vec<Held>, MetaError> {
    let declared = declared(meta, project)?;
    held.retain(|(_, _, rule, _)| !stopped(rule, &declared));
    Ok(held)
}

/// Close what the stopped alerts left open in a project, and drop what
/// quiet hours held for them. Without a message.
fn clean(meta: &Meta, project: &str, now: i64) -> Result<(), MetaError> {
    let declared = declared(meta, project)?;
    for (rule, _, open) in meta.incidents_by_rule(project, "")? {
        if open && stopped(&rule, &declared) {
            let why = if split_incident_rule(&rule).is_some() {
                WHY_ENV
            } else {
                WHY
            };
            meta.close_rule_incidents(project, &rule, now, why)?;
        }
    }
    let Some(json) = meta.project_setting(project, "alert_queue")? else {
        return Ok(());
    };
    let held: Vec<Held> = serde_json::from_str(&json).unwrap_or_default();
    let before = held.len();
    let held = still_sent(meta, project, held)?;
    if held.len() < before {
        let left = if held.is_empty() {
            String::new()
        } else {
            serde_json::to_string(&held).unwrap_or_default()
        };
        meta.set_project_setting(project, "alert_queue", &left)?;
    }
    Ok(())
}

/// The drafts of one project.
fn project(meta: &Meta, p: &Project, now: i64) -> Result<usize, MetaError> {
    let jobs = meta.jobs(&p.id)?;
    // A switch never touched was on.
    let settings: Value = meta
        .project_setting(&p.id, "alerts")?
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default();
    let on = |name: &str| settings.get(name).and_then(Value::as_bool).unwrap_or(true);
    let target = match crate::slo::read_target(meta, &p.id, crate::maintenance::PRODUCTION) {
        Ok(t) => t.is_some(),
        // The upgrade runs once: the alert that was on is not lost without
        // a word. A draft watches nothing until somebody accepts it.
        Err(MetaError::Invalid(_)) => true,
        Err(e) => return Err(e),
    };
    let mut made = 0;
    for f in former(on, target, !jobs.is_empty()) {
        let Ok(json) = serde_json::to_string(&f.rule) else {
            continue;
        };
        // Refused when the key is taken: a start cut short made it.
        let new = meta.change_alert_rule(
            &p.id,
            f.key,
            &NewChange {
                at: now,
                author: AUTHOR,
                action: ACTION,
                reason: &format!("This alert was on before the upgrade. {}", f.was),
                before: None,
                after: Some(&json),
            },
        )?;
        made += usize::from(new);
    }
    Ok(made)
}

/// A channel limited to a group that lost an alert takes the project's
/// rules too, so that a draft someone accepts reaches who the alert
/// reached.
fn channels(meta: &Meta) -> Result<(), MetaError> {
    for mut c in meta.all_alert_channels()? {
        let mut cfg = Config::parse(&c.config);
        let rules = &mut cfg.routing.rules;
        let had = |r: &String| MOVED.contains(&r.as_str());
        if !rules.iter().any(had) {
            continue;
        }
        rules.retain(|r| !GONE.contains(&r.as_str()));
        rules.push("rules".into());
        cfg.routing = cfg.routing.normalized();
        c.config = cfg.to_json();
        meta.update_alert_channel(&c)?;
    }
    Ok(())
}

/// The drafts of the upgrade nobody has decided on: neither accepted,
/// changed nor dismissed.
#[must_use]
pub fn to_review(meta: &Meta, project: &str) -> usize {
    // The owner wants no rule: nobody asks again (D-203).
    if crate::commands::rules::declined(meta, project).is_some() {
        return 0;
    }
    let drafts: Vec<String> = meta
        .alert_rules(project)
        .unwrap_or_default()
        .into_iter()
        .filter(|r| Rule::parse(&r.json).is_some_and(|x| x.state == State::Draft))
        .map(|r| r.key)
        .collect();
    if drafts.is_empty() {
        return 0;
    }
    meta.alert_rules_last_change(project)
        .unwrap_or_default()
        .iter()
        .filter(|c| c.action == ACTION && drafts.contains(&c.key))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_former_alert_is_a_complete_rule_that_someone_can_accept() {
        let all = former(|_| true, true, true);
        assert_eq!(all.len(), 10);
        for f in all {
            assert_eq!(f.rule.state, State::Draft, "{}", f.key);
            assert_eq!(super::super::check_key(f.key), Ok(()));
            let active = Rule {
                state: State::Active,
                ..f.rule
            };
            assert_eq!(active.validate(), Ok(()), "{}", f.key);
            let reason = format!("This alert was on before the upgrade. {}", f.was);
            assert!(reason.chars().count() <= crate::commands::rules::MAX_REASON);
        }
        assert!(former(|_| false, true, false).is_empty());
    }

    #[test]
    fn facts_are_not_stopped() {
        let declared = vec!["nightly".to_owned()];
        for fact in [
            "down",
            "env:staging:down",
            "cert",
            "cert_expired",
            "budget_spent",
            "env:staging:budget_spent",
            "guardrail:g1",
            "job:nightly:missed",
            "job:export:failed",
            "rule:silence",
        ] {
            assert!(!stopped(fact, &declared), "{fact}");
        }
        for judged in [
            "traffic",
            "failing",
            "insight:slow_pages:LCP",
            "key:POST /api/login",
            "route:GET /a",
            "dep:api.pay.example",
            "budget_burn",
            "env:staging:budget_burn",
            "job:export:missed",
            "job:nightly:slower",
        ] {
            assert!(stopped(judged, &declared), "{judged}");
        }
    }
}
