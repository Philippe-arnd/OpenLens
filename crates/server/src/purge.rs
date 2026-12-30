//! Deleting a project's files (#664 audit): the folders a project owns,
//! its removal on delete, and the sweep that catches files a late flush
//! wrote after it. Its S3 objects go with the next hourly copy (D-270).
//! Erasing what a project collected, and keeping the project, too (#1412).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use openlens_engine::commands::projects::Erased;

use crate::AppState;
use crate::s3::{self, Config};

/// The folders that hold a project's files: what it collected, and its
/// source maps.
fn project_dirs(st: &AppState, project: &str) -> Vec<PathBuf> {
    let mut dirs = collected_dirs(st, project);
    dirs.push(
        st.data_dir
            .join("sourcemaps")
            .join(format!("project={project}")),
    );
    dirs
}

/// The folders of what a project collected: events, rollups, replays and the
/// markers of its cold days.
fn collected_dirs(st: &AppState, project: &str) -> Vec<PathBuf> {
    let mut dirs = vec![
        st.data_dir
            .join("replay")
            .join(format!("project={project}")),
        st.data_dir.join("cold").join(format!("project={project}")),
    ];
    if let Ok(d) = openlens_storage::project_dir(&st.data_dir, project) {
        dirs.push(d);
    }
    if let Ok(d) = openlens_storage::rollup::rollups_dir(&st.data_dir, project) {
        dirs.push(d);
    }
    dirs
}

fn remove_dirs(dirs: &[PathBuf]) -> Result<(), String> {
    for d in dirs {
        if d.exists() {
            std::fs::remove_dir_all(d).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// The deleted projects whose S3 objects are still to be deleted, one file
/// each: the [`s3::destination`]s that hold them, one per line, or nothing
/// when they are not known (D-347). In the `cold` tree, so that a backup keeps
/// them.
fn deleted_dir(root: &Path) -> PathBuf {
    root.join("cold").join("deleted")
}

/// Does S3 still have to forget a deleted project of this id? Until then
/// nothing is sent there or read back for a new project of the same id.
pub(crate) fn copy_pending(root: &Path, project: &str) -> bool {
    openlens_storage::valid_project(project) && deleted_dir(root).join(project).exists()
}

/// Where the files of `project` were sent, as its days say it. `None` when
/// one of them was sent and does not say where: a release before 0.19.1 did
/// it, or the copy of the day was not finished.
fn sent_to(root: &Path, project: &str) -> Option<BTreeSet<String>> {
    let trees = [
        openlens_storage::project_dir(root, project),
        openlens_storage::rollup::rollups_dir(root, project),
    ];
    let mut to = BTreeSet::new();
    for day in trees
        .into_iter()
        .flatten()
        .filter_map(|tree| std::fs::read_dir(tree).ok())
        .flat_map(|days| days.flatten().map(|day| day.path()))
    {
        let mark = std::fs::read_to_string(day.join(s3::MARK));
        let first = mark
            .as_ref()
            .ok()
            .and_then(|mark| mark.lines().next())
            .filter(|line| line.starts_with(s3::TO));
        match first {
            Some(line) => {
                to.insert(line.to_owned());
            }
            None if mark.is_ok() || day.join(s3::SENT).exists() => return None,
            None => {}
        }
    }
    Some(to)
}

/// Leave the S3 objects of `project` to the next copy ([`purge_copies`]),
/// whether S3 answers now or not. `now` is the destination that is set, if
/// any. Called before the folders of the project go: they say where its files
/// were sent.
///
/// Nothing is left to do when no destination is set and no file was ever
/// sent. The bucket that is set one day may hold a project of the same id,
/// from another server.
///
/// Returns the mark it left, for [`leave_again`].
fn leave_copy(
    root: &Path,
    project: &str,
    now: Option<&Config>,
) -> Result<Option<BTreeSet<String>>, String> {
    let cold = openlens_storage::cold_markers(root).join(format!("project={project}"));
    let sent = sent_to(root, project);
    if now.is_none() && !cold.exists() && sent.as_ref().is_some_and(BTreeSet::is_empty) {
        return Ok(None);
    }
    // What an earlier project of this id left, if it is still there.
    let file = deleted_dir(root).join(project);
    let before = std::fs::read_to_string(&file).ok();
    // Files that do not say where they went are where the copy goes now.
    let known = sent.is_some() || now.is_some();
    let to: BTreeSet<String> = match &before {
        Some(text) if text.is_empty() => BTreeSet::new(),
        _ if !known => BTreeSet::new(),
        text => {
            let before = text.iter().flat_map(|t| t.lines().map(str::to_owned));
            let sent = sent.into_iter().flatten();
            before.chain(sent).chain(now.map(s3::destination)).collect()
        }
    };
    mark_deleted(root, project, &to)?;
    Ok(Some(to))
}

/// Once the folders of `project` are gone: leave the mark of [`leave_copy`]
/// again when a copy job took it meanwhile. That job may have sent a day after
/// it, before the folders went.
fn leave_again(root: &Path, project: &str, to: Option<&BTreeSet<String>>) -> Result<(), String> {
    match to {
        Some(to) if !copy_pending(root, project) => mark_deleted(root, project, to),
        _ => Ok(()),
    }
}

/// The days of `project` on the disk are sent whole by the next copy: S3 has
/// none of their files any more.
fn send_again(root: &Path, project: &str) -> Result<(), String> {
    let trees = [
        openlens_storage::project_dir(root, project),
        openlens_storage::rollup::rollups_dir(root, project),
    ];
    for day in trees
        .into_iter()
        .flatten()
        .filter_map(|tree| std::fs::read_dir(tree).ok())
        .flat_map(|days| days.flatten().map(|day| day.path()))
    {
        match std::fs::remove_file(day.join(s3::MARK)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => {}
        }
    }
    Ok(())
}

/// The mark of a project deleted by a version before 0.21, which did not say
/// where its files were.
#[cfg(test)]
pub(crate) fn forget_copy(root: &Path, project: &str) -> Result<(), String> {
    mark_deleted(root, project, &BTreeSet::new())
}

/// Note that S3 has to forget `project`, whose files are at the destinations
/// `to`.
fn mark_deleted(root: &Path, project: &str, to: &BTreeSet<String>) -> Result<(), String> {
    let dir = deleted_dir(root);
    let text: String = to.iter().map(|line| format!("{line}\n")).collect();
    std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::write(dir.join(project), text))
        .map_err(|e| e.to_string())?;
    openlens_storage::sync_dir(&dir).map_err(|e| e.to_string())
}

/// Delete the S3 objects of deleted projects, and of those whose data were
/// erased: their events and rollups.
/// The `meta.db` snapshots and the backups there keep their own retention.
///
/// A project whose files went to another destination only loses nothing here:
/// what has its id in this bucket is of another server. The log says where
/// the copy still is. Should that destination be set again, the Storage page
/// lists the files (D-307).
pub(crate) fn purge_copies(cfg: &Config, root: &Path) -> Result<(), String> {
    let Ok(entries) = std::fs::read_dir(deleted_dir(root)) else {
        return Ok(());
    };
    for e in entries.flatten() {
        let name = e.file_name();
        let Some(id) = name.to_str().filter(|n| openlens_storage::valid_project(n)) else {
            continue;
        };
        let to = std::fs::read_to_string(e.path()).map_err(|e| e.to_string())?;
        let elsewhere: Vec<&str> = to
            .lines()
            .filter(|to| *to != s3::destination(cfg))
            .collect();
        let here = to.is_empty() || elsewhere.len() < to.lines().count();
        if !elsewhere.is_empty() {
            tracing::warn!(
                project = %id,
                ?elsewhere,
                "the S3 copy of a deleted or erased project is still at a destination that is not set any more: delete it there"
            );
        }
        if !here {
            std::fs::remove_file(e.path()).map_err(|e| e.to_string())?;
            continue;
        }
        let mut trees = vec![format!("events/project={id}/")];
        for version in s3::list_prefixes(cfg, "rollups/")? {
            trees.push(format!("{version}project={id}/"));
        }
        let mut objects = 0;
        for tree in trees {
            for (key, _) in s3::list_sized(cfg, &tree)? {
                s3::delete(cfg, &key)?;
                objects += 1;
            }
        }
        send_again(root, id)?;
        std::fs::remove_file(e.path()).map_err(|e| e.to_string())?;
        tracing::info!(project = %id, objects, "deleted a project's S3 copy");
    }
    Ok(())
}

/// Delete a project and every file of it (blocking): events, replays,
/// source maps, its icon and its metadata. Its S3 objects go with the next
/// copy. False when it did not exist.
///
/// The metadata goes first, so its key is refused from then on; then,
/// under the maintenance lock that compaction and rollups hold, buffered
/// events are flushed and the folders removed. A capture accepted just
/// before the delete and flushed after it is swept by the next
/// compaction ([`sweep_deleted_projects`]).
pub(crate) fn purge_project(st: &AppState, project: &str) -> Result<bool, String> {
    let existed = st.meta.delete_project(project).map_err(|e| e.to_string())?;
    if existed {
        // What is held in memory, such as the follow-up questions' cohorts
        // (#1131).
        st.caches.forget_project(project);
        let now = s3::configured(&st.meta, &st.data_dir);
        let copy = leave_copy(&st.data_dir, project, now.as_ref().map(|(cfg, _)| cfg));
        crate::icon::forget(st, project);
        let _guard = crate::privacy::MAINTENANCE
            .lock()
            .map_err(|_| "maintenance lock poisoned")?;
        crate::flush_for(st, project)?;
        remove_dirs(&project_dirs(st, project))?;
        crate::privacy::erased(st, project);
        st.boards.closed().project_changed(project);
        copy.and_then(|to| leave_again(&st.data_dir, project, to.as_ref()))
            .map_err(|e| format!("the project is deleted, but not its S3 copy: {e}"))?;
    }
    Ok(existed)
}

/// Erase what `project` collected and keep the project (blocking, #1412):
/// events, daily tables, recordings, people and what else came from the app,
/// on the disk, in memory and, with the next copy, on S3. What the team set up
/// stays, its source maps too, and the people who were forgotten stay
/// forgotten.
///
/// What could not go is named, and the rest goes all the same: everything
/// here can be done again. An event that comes meanwhile is either erased or
/// kept whole: none is written to the files before the end.
pub(crate) fn erase_collected(st: &AppState, project: &str) -> Erased {
    let stopped = |why: String| Erased {
        done: false,
        s3_copy_pending: false,
        left: vec![why],
    };
    // No day is on its way to S3 or back meanwhile: one that comes back would
    // bring its events with it.
    let _turn = crate::cold::turn();
    let Ok(_guard) = crate::privacy::MAINTENANCE.lock() else {
        return stopped("everything: the maintenance lock is poisoned".to_owned());
    };
    let now = s3::configured(&st.meta, &st.data_dir);
    // First, and nothing goes without it: a day that S3 still has, and that
    // nothing here names, would be taken for one of the project's.
    let copy = leave_copy(&st.data_dir, project, now.as_ref().map(|(cfg, _)| cfg));
    let to = match copy {
        Ok(to) => to,
        Err(e) => return stopped(format!("everything: the S3 copy could not be marked: {e}")),
    };
    let mut left = Vec::new();
    let mut note = |what: &str, done: Result<(), String>| {
        if let Err(e) = done {
            tracing::warn!(project, what, err = %e, "not erased");
            left.push(format!("{what}: {e}"));
        }
    };
    note(
        "events waiting to be written",
        crate::flush_for(st, project),
    );
    {
        // What comes from here on waits, and is written after.
        let held = st.flushing.lock();
        if held.is_err() {
            note(
                "events being written",
                Err("flush lock poisoned".to_owned()),
            );
        }
        // An event that was erased is not one sent twice when it comes again.
        if let Ok(mut writer) = st.writer.lock() {
            writer.forget_recent();
        }
        note(
            "people, uptime, conversations and the other lists",
            st.meta.erase_collected(project).map_err(|e| e.to_string()),
        );
        for dir in collected_dirs(st, project) {
            let what = dir.strip_prefix(&st.data_dir).unwrap_or(&dir);
            let what = what.display().to_string();
            note(&what, remove_dirs(std::slice::from_ref(&dir)));
        }
    }
    note(
        "the S3 copy",
        leave_again(&st.data_dir, project, to.as_ref()),
    );
    // Also when a part is left: what was computed before still counts what
    // went.
    st.caches.forget_project(project);
    crate::feedback_themes::forgotten(st, project);
    crate::privacy::erased(st, project);
    // When it does not work now, the next minute tries again.
    if let Err(err) = st.meta.empty_log() {
        tracing::warn!(project, %err, "the log of meta.db was not emptied");
    }
    Erased {
        done: left.is_empty(),
        s3_copy_pending: copy_pending(&st.data_dir, project),
        left,
    }
}

/// Remove the folders of projects that no longer exist (blocking; run by
/// compaction under the maintenance lock, public for tests). Each one is checked against the
/// metadata store right before it goes, so a project created meanwhile
/// keeps its files, and nothing is removed when the store cannot answer.
pub fn sweep_deleted_projects(st: &AppState) -> usize {
    let mut parents = vec![st.data_dir.join("replay"), st.data_dir.join("sourcemaps")];
    for d in [
        openlens_storage::project_dir(&st.data_dir, "x"),
        openlens_storage::rollup::rollups_dir(&st.data_dir, "x"),
    ]
    .into_iter()
    .flatten()
    {
        if let Some(p) = d.parent() {
            parents.push(p.to_path_buf());
        }
    }
    let mut ids = BTreeSet::new();
    for parent in parents {
        let Ok(entries) = std::fs::read_dir(&parent) else {
            continue;
        };
        for e in entries.flatten() {
            if let Some(id) = e
                .file_name()
                .to_str()
                .and_then(|n| n.strip_prefix("project="))
                && openlens_storage::valid_project(id)
            {
                ids.insert(id.to_owned());
            }
        }
    }
    let mut swept = 0;
    for id in ids {
        if matches!(st.meta.project(&id), Ok(None)) {
            match remove_dirs(&project_dirs(st, &id)) {
                Ok(()) => swept += 1,
                Err(err) => {
                    tracing::warn!(project = %id, %err, "removing a deleted project's files failed")
                }
            }
        }
    }
    if swept > 0 {
        tracing::info!(projects = swept, "removed files of deleted projects");
    }
    swept
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::cold::tests::store::{Store, cfg, fake_store};

    const DAY: &str = "date=2026-11-10";

    /// Two buckets with a file of `p` each.
    fn buckets() -> [(Config, Store); 2] {
        [(); 2].map(|()| {
            let (url, store) = fake_store();
            let key = format!("prod/events/project=p/{DAY}/a.parquet");
            store.lock().unwrap().insert(key, b"x".to_vec());
            (cfg(url), store)
        })
    }

    fn left(store: &Store) -> usize {
        store.lock().unwrap().len()
    }

    /// The day of `p` on the disk, with what its last copy to `to` left.
    fn sent(root: &Path, to: &Config) {
        let day = root.join("events/project=p").join(DAY);
        std::fs::create_dir_all(&day).unwrap();
        std::fs::write(day.join(s3::MARK), s3::mark(to, "a.parquet\n")).unwrap();
    }

    /// The destination was changed between the last copy and the deletion, or
    /// between the deletion and the next copy: the files of the same id in a
    /// bucket that never had this project are of another server.
    #[test]
    fn a_deleted_project_goes_from_the_buckets_that_had_it_only() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let [(old, in_old), (new, in_new)] = buckets();
        sent(root, &old);
        leave_copy(root, "p", None).unwrap();
        assert!(copy_pending(root, "p"));
        purge_copies(&new, root).unwrap();
        assert_eq!((left(&in_old), left(&in_new)), (1, 1));
        assert!(!copy_pending(root, "p"), "nothing to do in this bucket");

        // Still the same destination.
        leave_copy(root, "p", Some(&old)).unwrap();
        purge_copies(&old, root).unwrap();
        assert_eq!((left(&in_old), left(&in_new)), (0, 1));

        // The new destination was set when the project was deleted: a copy
        // may have been on its way there.
        sent(root, &old);
        leave_copy(root, "p", Some(&new)).unwrap();
        purge_copies(&new, root).unwrap();
        assert_eq!(left(&in_new), 0);
        assert!(!copy_pending(root, "p"));
    }

    /// Without a destination nor a file ever sent, a bucket that is set later
    /// has nothing of this project.
    #[test]
    fn a_project_that_was_never_sent_leaves_nothing_to_do_on_s3() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let day = root.join("events/project=p").join(DAY);
        std::fs::create_dir_all(&day).unwrap();
        leave_copy(root, "p", None).unwrap();
        assert!(!copy_pending(root, "p"));
        // Sent by a version that did not say where: any bucket may have it.
        std::fs::write(day.join(s3::MARK), "a.parquet\n").unwrap();
        leave_copy(root, "p", None).unwrap();
        let [(now, store), _] = buckets();
        purge_copies(&now, root).unwrap();
        assert_eq!(left(&store), 0);
        // Its days are on S3 only, and nothing says on which.
        std::fs::remove_dir_all(root.join("events")).unwrap();
        std::fs::create_dir_all(root.join("cold/project=p")).unwrap();
        leave_copy(root, "p", None).unwrap();
        assert!(copy_pending(root, "p"));
    }

    /// A copy that ran while the folders went may have taken the mark, then
    /// sent a day: the mark is left again. Nothing to do when it is there, or
    /// when nothing was ever sent.
    #[test]
    fn the_mark_is_left_again_when_a_copy_took_it_meanwhile() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let [(to, store), _] = buckets();
        sent(root, &to);
        let mark = leave_copy(root, "p", Some(&to)).unwrap();
        assert!(mark.is_some());
        purge_copies(&to, root).unwrap();
        assert!(!copy_pending(root, "p"));
        let late = format!("prod/events/project=p/{DAY}/b.parquet");
        store.lock().unwrap().insert(late, b"x".to_vec());
        leave_again(root, "p", mark.as_ref()).unwrap();
        purge_copies(&to, root).unwrap();
        assert_eq!(left(&store), 0);
        leave_again(root, "p", None).unwrap();
        assert!(!copy_pending(root, "p"));
    }
}
