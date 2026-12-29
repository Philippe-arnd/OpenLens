//! Follow-up questions (#1131, D-186): the people each targeted survey
//! asks. A pass every 10 minutes reads the cohort of every survey that has
//! a target and is switched on ([`openlens_engine::cohorts`]) and keeps
//! the members **in memory only** (`Caches::cohorts`), for 30 minutes, so
//! a stalled pass shows the survey to nobody. `/flags` offers a targeted
//! survey to its members alone ([`asks`]). Erasing a person removes them
//! from every cohort at once ([`forgotten`]); deleting the project drops
//! its cohorts.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use openlens_engine::cohorts::{self, Size};
use openlens_flags::survey::Survey;

use crate::AppState;

/// Each targeted survey of a project that is on, and its members.
pub(crate) type Cohorts = Arc<HashMap<String, HashSet<String>>>;

/// Run [`pass`] every 10 minutes, the first a minute after start.
pub(crate) fn spawn(state: AppState) {
    tokio::spawn(async move {
        let first = tokio::time::Instant::now() + Duration::from_secs(60);
        let mut t = tokio::time::interval_at(first, Duration::from_secs(600));
        t.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            t.tick().await;
            crate::rounds::caught("cohorts", pass(&state)).await;
        }
    });
}

/// One pass over every project.
pub(crate) async fn pass(state: &AppState) {
    let Ok(projects) = state.meta.projects() else {
        return;
    };
    for p in projects {
        refresh(state, &p.id).await;
    }
}

/// Read again the members of `project`'s targeted surveys that are on;
/// a cohort that cannot be read is left empty, so nobody is asked.
pub(crate) async fn refresh(state: &AppState, project: &str) {
    let surveys = crate::surveys::load(state, project).await;
    let on: Vec<&Survey> = surveys
        .iter()
        .filter(|s| s.enabled && s.target.is_some())
        .collect();
    if on.is_empty() {
        state.caches.cohorts.remove(&project.to_owned());
        return;
    }
    let map = crate::load_map(state, project).await;
    let map = map.as_ref().map(|(m, v)| (m, *v));
    let now = chrono::Utc::now();
    let mut out = HashMap::new();
    for s in on {
        let Some(t) = &s.target else {
            continue;
        };
        match cohorts::members(state, project, map, &s.key, t, now).await {
            Ok(m) => {
                out.insert(s.key.clone(), m.ids);
            }
            Err(e) => {
                tracing::warn!(project, survey = %s.key, %e, "a follow-up question's cohort could not be read");
            }
        }
    }
    state
        .caches
        .cohorts
        .insert(project.to_owned(), Arc::new(out));
}

/// Whether the survey `key` of `project` asks `id` now: a member of its
/// cohort at the last pass, and not erased since.
pub(crate) fn asks(state: &AppState, project: &str, key: &str, id: &str) -> bool {
    state
        .caches
        .cohorts
        .get(&project.to_owned())
        .is_some_and(|c| c.get(key).is_some_and(|m| m.contains(id)))
        && !state.meta.is_forgotten(project, id).unwrap_or(true)
}

/// A person erased: out of every cohort of `project` at once.
pub(crate) fn forgotten(state: &AppState, project: &str, ids: &HashSet<String>) {
    state.caches.cohorts.update(project.to_owned(), |old| {
        let kept = old.map(|c| {
            let mut c = (*c).clone();
            for members in c.values_mut() {
                members.retain(|m| !ids.contains(m));
            }
            Arc::new(c)
        });
        (kept, ())
    });
}

/// How many people each targeted survey of `project` would ask now, and
/// why nobody can be when the map lacks what it needs (the Surveys page).
pub(crate) async fn sizes(
    state: &AppState,
    project: &str,
    surveys: &[Survey],
) -> BTreeMap<String, Size> {
    let mut out = BTreeMap::new();
    if !surveys.iter().any(|s| s.target.is_some()) {
        return out;
    }
    let map = crate::load_map(state, project).await;
    let map = map.as_ref().map(|(m, v)| (m, *v));
    let now = chrono::Utc::now();
    for s in surveys {
        if let Some(t) = &s.target
            && let Ok(m) = cohorts::members(state, project, map, &s.key, t, now).await
        {
            out.insert(s.key.clone(), m.size());
        }
    }
    out
}
