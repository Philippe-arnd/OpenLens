//! The hourly pass over the goals and objectives (#272), and the last
//! values it leaves for the board and the digest.

use openlens_meta::Meta;
use serde_json::json;

use super::store::{self, OBJECTIVES, edit, read, stored};
use super::{Error, Evaluated};
use crate::commands::in_flight;
use crate::goals::{self, Objective};

/// A guardrail as the hourly pass checks it (#272).
pub struct GuardCheck {
    /// Incident rule: `guardrail:<goal>:<kpi>`.
    pub rule: String,
    /// Worse than its limit now.
    pub breached: bool,
    /// What the incident says.
    pub text: String,
}

/// The incident rule of a goal's guardrail.
fn guard_rule(goal: &str, kpi: &str) -> String {
    format!("guardrail:{goal}:{kpi}")
}

/// The incident rules of every guardrail of the project's goals.
///
/// # Errors
/// The goals cannot be read.
pub(crate) fn guard_rules(meta: &Meta, project: &str) -> Result<Vec<String>, Error> {
    Ok(stored(meta, project)?
        .iter()
        .flat_map(|g| g.guardrails.iter().map(|gr| guard_rule(&g.id, &gr.kpi)))
        .collect())
}

/// Every guardrail with a value now, for incidents that open when it is
/// breached and close when it recovers. One check per incident: a goal
/// stored with two limits on a KPI breaches it past either.
#[must_use]
pub fn guard_checks(ev: &Evaluated) -> Vec<GuardCheck> {
    let mut out: Vec<GuardCheck> = Vec::new();
    for r in &ev.rows {
        for (gr, row) in r.goal.guardrails.iter().zip(&r.guards) {
            let Some(cur) = row.current else { continue };
            let (now, limit) = beside(cur, gr.limit, row.share);
            let check = GuardCheck {
                rule: guard_rule(&r.goal.id, &gr.kpi),
                breached: row.breached,
                text: format!(
                    "While pursuing \"{}\", {} is {now} (limit {limit})",
                    r.label, row.label
                ),
            };
            match out.iter().position(|c| c.rule == check.rule) {
                None => out.push(check),
                Some(i) if check.breached && !out[i].breached => out[i] = check,
                Some(_) => {}
            }
        }
    }
    out
}

/// `o` at the end of its period: its key results with their last values.
fn archived(o: &Objective, ev: &Evaluated, today: &str) -> goals::Archived {
    let results: Vec<(String, String, Option<f64>, f64, bool)> = ev
        .rows
        .iter()
        .filter(|r| o.goals.contains(&r.goal.id))
        .map(|r| {
            let reached = r.current.is_some_and(|c| {
                if r.goal.up {
                    c >= r.goal.target
                } else {
                    c <= r.goal.target
                }
            });
            (
                r.goal.id.clone(),
                r.label.clone(),
                r.current,
                r.goal.target,
                reached,
            )
        })
        .collect();
    goals::Archived {
        at: today.to_owned(),
        achieved: !results.is_empty() && results.iter().all(|x| x.4),
        results,
    }
}

/// The rest of the hourly pass (#272): objectives past their period are
/// archived with the final values, and a snapshot feeds the board banner
/// and the digest. Nothing is done without the weekly values: an archived
/// objective is final, and would be kept as missed.
pub fn close_periods(meta: &Meta, project: &str, ev: &Evaluated) {
    if ev.unread.is_some() {
        return;
    }
    let today = chrono::Utc::now()
        .date_naive()
        .format("%Y-%m-%d")
        .to_string();
    if store::ended(meta, project, &today) {
        let _ = edit(meta, project, OBJECTIVES, |all: &mut Vec<Objective>| {
            for o in all
                .iter_mut()
                .filter(|o| o.archived.is_none() && o.end < today)
            {
                o.archived = Some(archived(o, ev, &today));
            }
            Ok(())
        });
    }
    let missed: Vec<String> = ev
        .objectives
        .iter()
        .filter(|o| o.objective.archived.is_none() && o.objective.end >= today && o.bad)
        .map(|o| format!("{} ({})", o.objective.title, o.status))
        .collect();
    let snapshot: Vec<(String, String)> = ev
        .rows
        .iter()
        .map(|r| {
            (
                format!(
                    "{}: {} now, target {} by {}",
                    r.label,
                    r.current
                        .map_or_else(|| "—".into(), |c| beside(c, r.goal.target, r.share).0),
                    beside(r.goal.target, r.goal.target, r.share).1,
                    r.goal.deadline
                ),
                r.status.clone(),
            )
        })
        .collect();
    // The numbers behind the lines, for the board's In flight card
    // (#617): each goal's value and status, and the first suggested
    // target, as the Goals page shows them.
    let rows: Vec<MeasuredGoal> = ev
        .rows
        .iter()
        .map(|r| (r.goal.id.clone(), r.current, r.status.clone()))
        .collect();
    let suggestion = ev.choices.first().map(|c| in_flight::Suggestion {
        kpi: c.kpi.clone(),
        label: c.label.clone(),
        share: c.share,
        current: c.current,
        target: c.suggested,
    });
    if let Ok(j) = serde_json::to_string(&json!({
        "day": today, "missed": missed, "goals": snapshot, "rows": rows,
        "suggestion": suggestion,
    })) {
        let _ = meta.set_project_setting(project, "goals_snapshot", &j);
    }
}

/// The last hourly snapshot as stored; null before the first pass.
pub(super) fn last_pass(meta: &Meta, project: &str) -> Result<serde_json::Value, Error> {
    let json = meta
        .project_setting(project, "goals_snapshot")
        .map_err(|e| Error::Storage(e.to_string()))?;
    json.filter(|j| !j.is_empty())
        .map_or(Ok(serde_json::Value::Null), |j| {
            serde_json::from_str(&j)
                .map_err(|e| Error::Storage(format!("the goals' last values cannot be read: {e}")))
        })
}

/// Whether the hourly pass has nothing left to do today: no goal nor
/// objective to follow, none in the last snapshot either, and a target
/// already suggested today.
#[must_use]
pub fn nothing_to_follow(meta: &Meta, project: &str) -> bool {
    let (Ok(goals), Ok(planned), Ok(last)) = (
        stored(meta, project),
        read::<Objective>(meta, project, OBJECTIVES),
        last_pass(meta, project),
    ) else {
        return false;
    };
    let none = |key: &str| last[key].as_array().is_some_and(Vec::is_empty);
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    goals.is_empty()
        && planned.iter().all(|o| o.archived.is_some())
        && none("goals")
        && none("missed")
        && last["suggestion"].is_object()
        && last["day"].as_str() == Some(today.as_str())
}

/// What a snapshot says: (objectives with a missed key result, goal lines
/// with status).
pub type Snapshot = (Vec<String>, Vec<(String, String)>);

/// The last hourly snapshot; empty before the first pass.
///
/// # Errors
/// It cannot be read: that is not a project without goals.
pub fn snapshot(meta: &Meta, project: &str) -> Result<Snapshot, Error> {
    let v = last_pass(meta, project)?;
    Ok((
        serde_json::from_value(v["missed"].clone()).unwrap_or_default(),
        serde_json::from_value(v["goals"].clone()).unwrap_or_default(),
    ))
}

/// A goal as the hourly pass measured it: (goal id, value, status).
pub type MeasuredGoal = (String, Option<f64>, String);

/// The goals as measured, and the first suggested target.
pub type Measured = (Vec<MeasuredGoal>, Option<in_flight::Suggestion>);

/// The last hourly snapshot's numbers (#617). Empty before the first pass
/// that stored them.
///
/// # Errors
/// It cannot be read: that is not a pass still to come.
pub fn measured(meta: &Meta, project: &str) -> Result<Measured, Error> {
    let v = last_pass(meta, project)?;
    Ok((
        serde_json::from_value(v["rows"].clone()).unwrap_or_default(),
        serde_json::from_value(v["suggestion"].clone()).ok(),
    ))
}

/// A KPI's `now` and its limit (a target, a guardrail) as people read them.
fn beside(now: f64, limit: f64, share: bool) -> (String, String) {
    if share {
        (
            crate::shares::beside(now, limit),
            crate::shares::limit(limit),
        )
    } else {
        (fmt(now, false), fmt(limit, false))
    }
}

fn fmt(v: f64, share: bool) -> String {
    if share {
        crate::shares::words(v)
    } else if v.abs() >= 100.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.2}")
    }
}
