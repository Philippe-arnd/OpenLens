//! The compaction pass: what rewrites the files of every project (the
//! compaction itself, erasures done again, retention).

use std::panic::{AssertUnwindSafe, catch_unwind};

use chrono::{DateTime, Utc};
use openlens_meta::{FOR_EVER, Forgotten};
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
    each(projects.iter().map(|p| p.id.as_str()), |id| {
        one(state, id, Utc::now());
    });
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

/// How long what was captured may still be on its way to the files when the
/// person is forgotten (seconds): longer than any request.
const ON_ITS_WAY: i64 = 600;

/// Everyone forgotten since they were last known to be out of the files of
/// the project `id`: rewritten out again, in case a restore, a late flush or
/// a day that could not be written brought rows back (#230), or the first
/// time stopped before their recordings.
fn erase_again(state: &AppState, id: &str, now: DateTime<Utc>) {
    let until = &state.caches.erased_until;
    let since = until.get(&id.to_owned()).map_or(0, |at| at - ON_ITS_WAY);
    let done = match state.meta.forgotten_since(id, since) {
        Ok(people) => people.is_empty() || rewritten_without(state, id, &people),
        Err(err) => {
            tracing::warn!(project = id, %err, "the people to erase again could not be read");
            false
        }
    };
    // Else the next pass starts from the same people, however long it takes.
    if done {
        until.insert(id.to_owned(), now.timestamp());
    }
}

/// Take `people` out of the files of the project `id`; false when some of
/// what they did may be left.
fn rewritten_without(state: &AppState, id: &str, people: &Forgotten) -> bool {
    // It moves with all that is taken, also when that stops half-way.
    let before = rollup::generation();
    let (root, mut done) = (&state.data_dir, true);
    let mut failed = |err: String, what: &str| {
        tracing::warn!(project = id, %err, "{what}");
        done = false;
    };
    // What waits for its day would be written after this pass (D-293).
    if let Err(err) = crate::flush_for(state, id) {
        failed(err, "some events wait: the erasure is done again");
    }
    if let Err(err) = openlens_storage::erase(root, id, people) {
        failed(err.to_string(), "erasure re-apply failed");
    }
    if let Err(err) = privacy::erase_recordings(state, id, people) {
        failed(err, "erasure of recordings re-apply failed");
    }
    // A flag saved meanwhile, or by an older version, may still list someone
    // who left. Someone who withdrew can be listed again.
    let left = people.iter().filter(|(_, until)| **until == FOR_EVER);
    let left = left.map(|(who, _)| who.clone()).collect();
    if let Err(err) = privacy::leave_flags(state, id, &left, "OpenLens (erasure)") {
        failed(err, "erasure from the flags failed");
    }
    if rollup::generation() != before {
        privacy::erased(state, id);
    }
    done
}

/// [`compact`] for the project `id`. The caller holds the maintenance lock.
fn one(state: &AppState, id: &str, now: DateTime<Utc>) {
    stored_urls::clean(state, id);
    // Compaction, erasure and retention below rewrite files.
    state.boards.bump(id);
    let (days, done) = openlens_storage::compact_days(&state.data_dir, id, now);
    state.boards.closed().days_changed(id, days);
    if let Err(err) = done {
        tracing::warn!(project = id, %err, "compaction failed");
    }
    erase_again(state, id, now);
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
    // The name of a person goes as long after they were last identified, or
    // after it was received, as events are kept (D-451).
    let limit = now - chrono::Duration::days(openlens_storage::EVENT_RETENTION_DAYS);
    if let Err(err) = state.meta.expire_person_names(id, limit) {
        tracing::warn!(project = id, %err, "names of people gone not deleted");
    }
    feedback::trim(state, id, now); // Texts go after 90 days (#718).
    match openlens_replay::prune(&state.data_dir, id, now) {
        Ok(0) => {}
        Ok(n) => tracing::info!(project = id, recordings = n, "expired old recordings"),
        Err(err) => tracing::warn!(project = id, %err, "replay retention failed"),
    }
    match drop_comments(state, id) {
        Ok(0) => {}
        Ok(n) => tracing::info!(
            project = id,
            comments = n,
            "comments gone with their recording"
        ),
        Err(err) => tracing::warn!(project = id, %err, "comments of old recordings not deleted"),
    }
}

/// Delete the comments pinned to a recording that is not there any more
/// (D-334). Returns how many.
fn drop_comments(state: &AppState, id: &str) -> Result<usize, String> {
    let counts = state.meta.replay_comment_counts(id);
    // Read before the recordings: one that starts meanwhile is not missing.
    let on = counts.map_err(|e| e.to_string())?;
    let on = on.into_iter().map(|(session, _)| session).collect();
    let gone = openlens_replay::missing(&state.data_dir, id, on).map_err(|e| e.to_string())?;
    let mut n = 0;
    for session in gone {
        let done = state.meta.delete_replay_comments(id, &session);
        n += done.map_err(|e| e.to_string())?;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use std::cell::RefCell;

    /// A day whose events are still kept, whenever the test runs.
    fn days_ago(n: i64) -> chrono::NaiveDate {
        (chrono::Utc::now() - chrono::Duration::days(n)).date_naive()
    }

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
        tokio::task::spawn_blocking(move || super::one(&st, &id, now))
            .await
            .unwrap();
        assert!(!openlens_replay::exists(dir.path(), &project, "ann"));
        assert!(openlens_replay::exists(dir.path(), &project, "bob"));
    }

    /// What the team wrote on a recording stays as long as it does (D-334).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_comments_go_with_their_recording() {
        let dir = tempfile::tempdir().unwrap();
        let (state, project) = crate::jobs_tests::server_with(dir.path(), &[]).await;
        let now = chrono::Utc::now();
        let chunk = serde_json::value::RawValue::from_string("[]".into()).unwrap();
        let record = |session: &str| {
            openlens_replay::append(dir.path(), &project, session, "u1", 0, &chunk, now).unwrap();
        };
        let comment = |session: &str| {
            let meta = &state.meta;
            meta.add_replay_comment(&project, session, 10, "7", "Ana", "Stuck here")
                .unwrap();
        };
        ["kept", "expired"].into_iter().for_each(record);
        ["kept", "expired", "expired"].into_iter().for_each(comment);
        let left = |st: &crate::AppState| st.meta.replay_comment_counts(&project).unwrap();
        let pass = |st: crate::AppState, at| {
            let id = project.clone();
            tokio::task::spawn_blocking(move || super::one(&st, &id, at))
        };
        pass(state.clone(), now).await.unwrap();
        assert_eq!(left(&state).len(), 2, "both recordings are there");
        // As the retention does with one of them.
        let folder = dir.path().join(format!("replay/project={project}/expired"));
        std::fs::remove_dir_all(folder).unwrap();
        pass(state.clone(), now).await.unwrap();
        assert_eq!(left(&state), [("kept".to_owned(), 1)]);
        let later = now + chrono::Duration::days(openlens_replay::RETENTION_DAYS + 1);
        pass(state.clone(), later).await.unwrap();
        assert!(left(&state).is_empty(), "{:?}", left(&state));
    }

    /// A flag may have been saved with someone who had left. Someone who
    /// withdrew may accept again, and be listed again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_pass_takes_those_who_left_out_of_the_flags() {
        let dir = tempfile::tempdir().unwrap();
        let day = "2026-03-17".parse().unwrap();
        let (state, project) = crate::jobs_tests::server_with(dir.path(), &[day]).await;
        let meta = &state.meta;
        meta.forget(&project, &["ann".to_owned()]).unwrap();
        meta.forget_until(&project, &["bob".to_owned()], 1).unwrap();
        let flag = r#"{"key":"f","enabled":true,"rollout":100,"users":["ann","bob"]}"#;
        meta.save_flag(&project, "f", flag).unwrap();
        let (st, id) = (state.clone(), project.clone());
        tokio::task::spawn_blocking(move || super::one(&st, &id, chrono::Utc::now()))
            .await
            .unwrap();
        let flags = openlens_engine::commands::flags::read(meta, &project).unwrap();
        assert!(flags[0].enabled);
        assert_eq!(flags[0].users, ["bob"]);
    }

    /// A day that cannot be written keeps its events in the write-ahead log
    /// (D-293), those of someone erased meanwhile too. However long it lasts,
    /// they go once the day is written.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn someone_erased_does_not_come_back_from_a_day_blocked_for_long() {
        let dir = tempfile::tempdir().unwrap();
        let (now, day) = (chrono::Utc::now(), days_ago(20));
        let (state, project) = crate::jobs_tests::server_with(dir.path(), &[]).await;
        let (st, id, root) = (state.clone(), project.clone(), dir.path().to_owned());
        let left = tokio::task::spawn_blocking(move || {
            let after = |days| now + chrono::Duration::days(days);
            // A pass with nothing to do, before all this.
            super::one(&st, &id, now);
            let folder = openlens_storage::project_dir(&root, &id).unwrap();
            std::fs::create_dir_all(&folder).unwrap();
            let blocked = folder.join(format!("date={day}"));
            std::fs::write(&blocked, "not a folder").unwrap();
            let view = crate::jobs_tests::view(&id, day);
            st.writer.lock().unwrap().append(&[view]).unwrap();
            let done = crate::privacy::forget_blocking(
                &st,
                &id,
                "u1",
                Vec::new(),
                openlens_meta::FOR_EVER,
            );
            assert!(done.is_err(), "it says that something waits");
            for days in [1, 3, 30] {
                super::one(&st, &id, after(days));
            }
            std::fs::remove_file(&blocked).unwrap();
            crate::flush_now(&st).unwrap();
            assert_eq!(openlens_storage::count_rows(&root, &id).unwrap(), 1);
            super::one(&st, &id, after(31));
            openlens_storage::count_rows(&root, &id).unwrap()
        });
        assert_eq!(left.await.unwrap(), 0);
        // From then on, a pass has nobody to look for.
        let until = state.caches.erased_until.get(&project).unwrap();
        assert!(
            state
                .meta
                .forgotten_since(&project, until)
                .unwrap()
                .is_empty()
        );
    }

    /// The first pass of a process does not know what was put back while it
    /// was stopped: it looks for everyone ever forgotten.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_backup_put_back_does_not_bring_someone_erased_long_ago() {
        let dir = tempfile::tempdir().unwrap();
        let day = days_ago(20);
        let (state, project) = crate::jobs_tests::server_with(dir.path(), &[day]).await;
        state.meta.forget(&project, &["u1".to_owned()]).unwrap();
        let (st, id) = (state.clone(), project.clone());
        let later = chrono::Utc::now() + chrono::Duration::days(90);
        tokio::task::spawn_blocking(move || super::one(&st, &id, later))
            .await
            .unwrap();
        assert_eq!(
            openlens_storage::count_rows(dir.path(), &project).unwrap(),
            0
        );
    }

    /// What someone did since they accepted again is not theirs to lose.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_pass_keeps_what_came_after_a_withdrawal() {
        let dir = tempfile::tempdir().unwrap();
        let days = [20, 18].map(days_ago);
        let (state, project) = crate::jobs_tests::server_with(dir.path(), &days).await;
        let moment = days_ago(19).and_hms_opt(0, 0, 0).unwrap().and_utc();
        let now = chrono::Utc::now();
        let chunk = serde_json::value::RawValue::from_string("[]".into()).unwrap();
        openlens_replay::append(dir.path(), &project, "s", "u1", 0, &chunk, now).unwrap();
        state
            .meta
            .forget_until(&project, &["u1".to_owned()], moment.timestamp_micros())
            .unwrap();
        let (st, id) = (state.clone(), project.clone());
        // Someone else's erasure looks for everyone forgotten too.
        tokio::task::spawn_blocking(move || {
            super::one(&st, &id, now);
            crate::privacy::forget_blocking(&st, &id, "u2", Vec::new(), openlens_meta::FOR_EVER)
                .unwrap();
        })
        .await
        .unwrap();
        assert_eq!(
            openlens_storage::count_rows(dir.path(), &project).unwrap(),
            1
        );
        assert!(openlens_replay::exists(dir.path(), &project, "s"));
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
            crate::privacy::forget_blocking(&st, &id, "u1", Vec::new(), openlens_meta::FOR_EVER)
        });
        assert!(done.await.unwrap().is_err(), "it says so");
        assert!(state.caches.ask_briefs.get(&project).is_none());
    }
}
