//! The events of an import, stored in days that may be rolled up already
//! (#1215, D-272).
//!
//! An import can fill whole days, so their daily tables go before its events
//! are stored: the boards read these days from their events at once, and a
//! rollup pass makes the tables again ([`crate::rollup_pass`]). A file comes
//! in many chunks, one right after the other. No day is rolled up between two
//! of them, and a table that was being computed when a chunk came is dropped.

use std::collections::BTreeSet;

use chrono::{DateTime, Duration, NaiveDate, Utc};
use openlens_event::Event;
use openlens_storage::{EVENT_RETENTION_DAYS, rollup};

use crate::AppState;

/// How many seconds a day waits for the next chunk of an import before it is
/// rolled up. A protection, not a setting (rule 17): the next one comes
/// within seconds. One that takes longer, on a slow link, only has the day's
/// tables made once more.
const QUIET_SECONDS: i64 = 60;

/// Store `events` and write them to Parquet. The outer error says that
/// nothing was stored; the inner one, that the events wait in the write-ahead
/// log for the next flush. Blocking.
pub(crate) fn store(
    state: &AppState,
    project: &str,
    events: &[Event],
) -> Result<Result<(), String>, String> {
    let (root, now) = (&state.data_dir, Utc::now());
    let oldest = (now - Duration::days(EVENT_RETENTION_DAYS)).date_naive();
    let mut days: BTreeSet<NaiveDate> = events.iter().map(|e| e.timestamp.date_naive()).collect();
    let write = |days: &BTreeSet<NaiveDate>| -> Result<Result<(), String>, String> {
        rollup::forget_for_import(root, project, days, now).map_err(|e| e.to_string())?;
        let mut writer = state.writer.lock().map_err(|_| "writer lock poisoned")?;
        writer.append(events).map_err(|e| e.to_string())?;
        drop(writer);
        // Another server's daily ids say as much as ours (D-295), and since
        // the days they came.
        crate::cookieless::note_seen(state, events, |e| e.timestamp);
        // Imported rows land in old partitions: write them now.
        let written = crate::flush_for(state, project);
        // Last, so a table computed from here on has these events.
        for day in days {
            let key = (project.to_owned(), *day);
            state.caches.imported.insert(key, Utc::now());
        }
        Ok(written)
    };
    // No table is written meanwhile.
    openlens_query::replacing(|| {
        // The others keep the tables they have: nothing could make them
        // again. Read here, since a day leaves for S3 under the same lock.
        days.retain(|day| *day >= oldest && !crate::cold::is_cold(root, project, *day));
        let stored = write(&days);
        // Also when it failed: some tables may be gone. A board that had read
        // which days have theirs counts nobody on the others. It is computed
        // again, and none of its numbers is kept for longer.
        state.boards.bump(project);
        let changed = days.iter().copied();
        state.boards.closed().days_changed(project, changed);
        state.query.kept().forget(project);
        stored
    })
}

/// When an import last stored events in `day`. Read before a table of the day
/// is computed and again before it is written: if it changed, the table is
/// without some of them.
pub(crate) fn last(state: &AppState, project: &str, day: NaiveDate) -> Option<DateTime<Utc>> {
    state.caches.imported.get(&(project.to_owned(), day))
}

/// Whether an import may still be sending events for `day`, or has sent some
/// that could not be written yet: a table made now would never have them.
pub(crate) fn under_way(
    state: &AppState,
    project: &str,
    day: NaiveDate,
    now: DateTime<Utc>,
) -> bool {
    // A flush may be writing them: it has taken them from the writer.
    let waiting = || {
        let Ok(_no_flush) = state.flushing.try_lock() else {
            return true;
        };
        let writer = state.writer.try_lock();
        writer.map_or(true, |w| w.holds(project, day))
    };
    last(state, project, day)
        .is_some_and(|at| now - at < Duration::seconds(QUIET_SECONDS) || waiting())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// The disk was full when an import came: its events wait in the
    /// write-ahead log, and so does its day.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_day_waits_for_the_imported_events_that_are_not_written_yet() {
        let dir = tempfile::tempdir().unwrap();
        let day: NaiveDate = "2026-03-17".parse().unwrap();
        let (state, project) = crate::jobs_tests::server_with(dir.path(), &[day]).await;
        // Another event than the one stored, or it is dropped as sent twice.
        let late = Event {
            uuid: "late".into(),
            ..crate::jobs_tests::view(&project, day)
        };
        state.writer.lock().unwrap().append(&[late]).unwrap();
        let now = Utc::now();
        let waits = || under_way(&state, &project, day, now);
        assert!(!waits(), "a few late events, and no import");
        let ended = now - Duration::seconds(QUIET_SECONDS);
        let key = (project.clone(), day);
        state.caches.imported.insert(key, ended);
        assert!(waits());
        crate::flush_now(&state).unwrap();
        assert!(!waits());
        let flushing = state.flushing.lock().unwrap();
        assert!(waits(), "a flush may have them");
        drop(flushing);
        assert!(!waits());
    }

    /// A day can leave for S3 while an import waits for its turn. Its tables
    /// stay, since nothing could make them again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_import_keeps_the_tables_of_a_day_that_turned_cold_meanwhile() {
        let dir = tempfile::tempdir().unwrap();
        let day = (Utc::now() - Duration::days(200)).date_naive();
        let (state, project) = crate::jobs_tests::server_with(dir.path(), &[day]).await;
        let table = rollup::rollups_dir(dir.path(), &project)
            .unwrap()
            .join(format!("date={day}/person_day.parquet"));
        std::fs::create_dir_all(table.parent().unwrap()).unwrap();
        std::fs::write(&table, "rolled up").unwrap();
        let cold = dir.path().join(format!("cold/project={project}"));
        let late = Event {
            uuid: "late".into(),
            ..crate::jobs_tests::view(&project, day)
        };
        let leaving = tokio::task::spawn_blocking(move || {
            openlens_query::replacing(|| {
                let import = tokio::task::spawn_blocking(move || store(&state, &project, &[late]));
                // Long enough for it to come to the lock.
                std::thread::sleep(std::time::Duration::from_millis(300));
                std::fs::create_dir_all(&cold).unwrap();
                std::fs::write(cold.join(format!("date={day}")), "").unwrap();
                import
            })
        });
        let import = leaving.await.unwrap();
        import.await.unwrap().unwrap().unwrap();
        assert!(table.is_file());
    }
}
