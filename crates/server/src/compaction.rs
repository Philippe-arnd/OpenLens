//! The compaction pass: what rewrites the files of every project (the
//! compaction itself, erasures done again, retention).

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};

use openlens_storage::rollup;

use crate::{AppState, capacity, feedback, privacy, purge, stored_urls};

/// Compaction, erasure re-apply and retention for every project.
pub(crate) fn compact(state: &AppState) -> Result<(), String> {
    let _guard = privacy::MAINTENANCE
        .lock()
        .map_err(|_| "maintenance lock poisoned")?;
    // What the disk holds, for the recordings a day it allows (#606,
    // D-088): measured at most hourly.
    capacity::refresh(state);
    let projects = state.meta.projects().map_err(|e| e.to_string())?;
    each(projects.iter().map(|p| p.id.as_str()), |id| one(state, id));
    // Files a late flush wrote for a project deleted meanwhile.
    purge::sweep_deleted_projects(state);
    Ok(())
}

/// `work` on each of `projects`. One whose files crash it does not keep the
/// others from it, pass after pass.
fn each<'a>(projects: impl Iterator<Item = &'a str>, work: impl Fn(&str)) {
    for project in projects {
        if catch_unwind(AssertUnwindSafe(|| work(project))).is_err() {
            tracing::error!(project, "compaction crashed");
        }
    }
}

/// [`compact`] for the project `id`. The caller holds the maintenance lock.
fn one(state: &AppState, id: &str) {
    let now = chrono::Utc::now();
    stored_urls::clean(state, id);
    // Compaction, erasure and retention below rewrite files.
    state.boards.bump(id);
    let (days, done) = openlens_storage::compact_days(&state.data_dir, id, now);
    state.boards.closed().days_changed(id, days);
    if let Err(err) = done {
        tracing::warn!(project = id, %err, "compaction failed");
    }
    // People forgotten lately: rewritten out again, in case a restore or a
    // late flush brought rows back (#230), or the first time stopped before
    // their recordings.
    let recent = state
        .meta
        .forgotten_since(id, now.timestamp() - 2 * 86400)
        .unwrap_or_default();
    if !recent.is_empty() {
        let ids: HashSet<String> = recent.into_iter().collect();
        // It moves with all that is taken, also when that stops half-way.
        let before = rollup::generation();
        if let Err(err) = openlens_storage::erase(&state.data_dir, id, &ids) {
            tracing::warn!(project = id, %err, "erasure re-apply failed");
        }
        if let Err(err) = openlens_replay::erase(&state.data_dir, id, &ids) {
            tracing::warn!(project = id, %err, "erasure of recordings re-apply failed");
        }
        if rollup::generation() != before {
            privacy::erased(state, id);
        }
    }
    match openlens_storage::prune(&state.data_dir, id, now) {
        Ok(0) => {}
        Ok(n) => {
            state.boards.closed().project_changed(id);
            tracing::info!(project = id, days = n, "expired old event days");
        }
        Err(err) => tracing::warn!(project = id, %err, "event retention failed"),
    }
    // Click labels and positions go after 30 days, once rolled up (#324).
    match openlens_storage::trim_clicks(&state.data_dir, id, now) {
        Ok(0) => {}
        Ok(n) => {
            state.boards.closed().project_changed(id);
            tracing::info!(project = id, clicks = n, "trimmed old click detail");
        }
        Err(err) => tracing::warn!(project = id, %err, "click trimming failed"),
    }
    feedback::trim(state, id, now); // Texts go after 90 days (#718).
    match openlens_replay::prune(&state.data_dir, id, now) {
        Ok(0) => {}
        Ok(n) => tracing::info!(project = id, recordings = n, "expired old recordings"),
        Err(err) => tracing::warn!(project = id, %err, "replay retention failed"),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use std::cell::RefCell;

    #[test]
    fn a_project_that_crashes_does_not_stop_the_others() {
        let done = RefCell::new(Vec::new());
        super::each(["a", "b", "c"].into_iter(), |id| {
            assert!(id != "b", "a bug");
            done.borrow_mut().push(id.to_owned());
        });
        assert_eq!(done.into_inner(), ["a", "c"]);
    }

    /// An erasure that stopped before the recordings has erased the events:
    /// the page of the person is gone, so nobody can ask for it again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_recordings_of_a_forgotten_person_go_with_the_next_pass() {
        let dir = tempfile::tempdir().unwrap();
        let day = "2026-03-17".parse().unwrap();
        let (state, project) = crate::jobs_tests::server_with(dir.path(), &[day]).await;
        let now = chrono::Utc::now();
        let chunk = serde_json::value::RawValue::from_string("[]".into()).unwrap();
        for who in ["ann", "bob"] {
            openlens_replay::append(dir.path(), &project, who, who, 0, &chunk, now).unwrap();
        }
        state.meta.forget(&project, &["ann".to_owned()]).unwrap();
        let (st, id) = (state.clone(), project.clone());
        tokio::task::spawn_blocking(move || super::one(&st, &id))
            .await
            .unwrap();
        assert!(!openlens_replay::exists(dir.path(), &project, "ann"));
        assert!(openlens_replay::exists(dir.path(), &project, "bob"));
    }

    /// A day that cannot be read stops an erasure half-way: what was counted
    /// before is not shown again all the same, for some events are gone.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_erasure_that_stops_half_way_empties_what_was_computed() {
        let dir = tempfile::tempdir().unwrap();
        let days = ["2026-03-17", "2026-03-18"].map(|d| d.parse().unwrap());
        let (state, project) = crate::jobs_tests::server_with(dir.path(), &days).await;
        let damaged = openlens_storage::project_dir(dir.path(), &project)
            .unwrap()
            .join("date=2026-03-18/damaged.parquet");
        std::fs::write(damaged, "not a table").unwrap();
        state
            .caches
            .ask_briefs
            .insert(project.clone(), (1, "1 user".into()));
        let (st, id) = (state.clone(), project.clone());
        let done = tokio::task::spawn_blocking(move || {
            crate::privacy::forget_blocking(&st, &id, "u1", Vec::new())
        });
        assert!(done.await.unwrap().is_err(), "it says so");
        assert!(state.caches.ask_briefs.get(&project).is_none());
    }
}
