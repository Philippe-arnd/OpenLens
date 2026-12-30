//! The state of an environment now: one rule for the status page and for
//! the list of the environments (#1411), so that both say the same.

use chrono::{DateTime, Utc};
use openlens_meta::announcements::IncidentRef;
use openlens_meta::{Check, Meta};
use serde::Serialize;

use super::{DAYS, Error, STALE_SECS, rank, storage};
use crate::environments::{Rules, split_incident_rule};
use crate::maintenance::{PRODUCTION, Window, running_at};

/// An environment under an open incident: its state, and since when.
pub(super) type Open<'a> = (&'a str, &'static str, i64);

/// The component an incident rule is about, and whether the rule takes it
/// down (`down`, the probe) or only degrades it (`failing`, no longer
/// raised: #1143). Missing traffic says nothing about a component (#1151,
/// D-196). The store reads the same rules: `Meta::outage_refs`.
pub(super) fn incident_component(rule: &str) -> Option<(&str, &'static str)> {
    match split_incident_rule(rule) {
        Some((env, "down")) => Some((env, "down")),
        Some(_) => None,
        None => match rule {
            "down" => Some((PRODUCTION, "down")),
            "failing" => Some((PRODUCTION, "degraded")),
            _ => None,
        },
    }
}

/// The incidents of `refs` that are still open.
pub(super) fn open(refs: &[IncidentRef]) -> Vec<Open<'_>> {
    refs.iter()
        .filter(|i| i.ended_at.is_none())
        .filter_map(|i| incident_component(&i.rule).map(|(env, state)| (env, state, i.started_at)))
        .collect()
}

/// The state of `env` at `t`, and since when: maintenance, then what the
/// open incidents say, then whether it was checked lately (`raw`).
pub(super) fn state_of(
    env: &str,
    open: &[Open<'_>],
    windows: &[Window],
    raw: &[Check],
    t: i64,
) -> (&'static str, Option<i64>) {
    if let Some(w) = running_at(windows, env, t) {
        ("maintenance", Some(w.starts_at))
    } else if let Some(&(_, s, at)) = open
        .iter()
        .filter(|(e, _, _)| *e == env)
        .max_by_key(|(_, s, _)| rank(s))
    {
        (s, Some(at))
    } else if raw.iter().any(|c| c.0 >= t - STALE_SECS) {
        ("operational", None)
    } else {
        ("unknown", None)
    }
}

/// An environment and its state now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EnvironmentState {
    /// Its name.
    pub environment: String,
    /// `operational`, `degraded`, `down`, `maintenance`, or `not_checked`:
    /// nothing checks it, or not lately.
    pub state: &'static str,
    /// Since when, when known (Unix seconds).
    pub since: Option<i64>,
    /// Its last check of the last 24 hours (Unix seconds).
    pub last_check: Option<i64>,
}

/// The state of production, of the environments `rules` has checked, and of
/// the others in `seen`, as of `now`.
///
/// # Errors
/// When the store cannot be read.
pub fn environment_states(
    meta: &Meta,
    project: &str,
    rules: &Rules,
    seen: &[String],
    now: DateTime<Utc>,
) -> Result<Vec<EnvironmentState>, Error> {
    let t = now.timestamp();
    let refs = meta
        .outage_refs(project, t - DAYS * 86_400)
        .map_err(storage)?;
    let open = open(&refs);
    let windows = meta
        .maintenance_windows(project, t - 86_400, t + 1)
        .map_err(storage)?;
    let checked: Vec<&str> = std::iter::once(PRODUCTION)
        .chain(rules.monitors.iter().map(|m| m.env.as_str()))
        .collect();
    let mut out = Vec::new();
    for env in &checked {
        let raw = meta.checks_in(project, env, t - 86_400).map_err(storage)?;
        let (state, since) = state_of(env, &open, &windows, &raw, t);
        out.push(EnvironmentState {
            environment: (*env).to_owned(),
            state: if state == "unknown" {
                "not_checked"
            } else {
                state
            },
            since,
            last_check: raw.iter().map(|c| c.0).max(),
        });
    }
    for env in seen {
        if !out.iter().any(|e| e.environment == *env) {
            out.push(EnvironmentState {
                environment: env.clone(),
                state: "not_checked",
                since: None,
                last_check: None,
            });
        }
    }
    Ok(out)
}
