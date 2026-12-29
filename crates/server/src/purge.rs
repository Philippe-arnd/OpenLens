//! Deleting a project's files (#664 audit): the folders a project owns,
//! its removal on delete, and the sweep that catches files a late flush
//! wrote after it. Its S3 objects go with the next hourly copy (D-270).

use std::path::{Path, PathBuf};

use crate::AppState;
use crate::s3::{self, Config};

/// The folders that hold a project's files: events, rollups, replays,
/// source maps and the markers of its cold days.
fn project_dirs(st: &AppState, project: &str) -> Vec<PathBuf> {
    let mut dirs = vec![
        st.data_dir
            .join("replay")
            .join(format!("project={project}")),
        st.data_dir
            .join("sourcemaps")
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

/// The deleted projects whose S3 objects are still to be deleted, one empty
/// file each. In the `cold` tree, so that a backup keeps them.
fn deleted_dir(root: &Path) -> PathBuf {
    root.join("cold").join("deleted")
}

/// Does S3 still have to forget a deleted project of this id? Until then
/// nothing is sent there or read back for a new project of the same id.
pub(crate) fn copy_pending(root: &Path, project: &str) -> bool {
    openlens_storage::valid_project(project) && deleted_dir(root).join(project).exists()
}

/// Leave the S3 objects of `project` to the next copy ([`purge_copies`]),
/// whether S3 is set or answers now or not.
pub(crate) fn forget_copy(root: &Path, project: &str) -> Result<(), String> {
    let dir = deleted_dir(root);
    std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::write(dir.join(project), b""))
        .map_err(|e| e.to_string())?;
    openlens_storage::sync_dir(&dir).map_err(|e| e.to_string())
}

/// Delete the S3 objects of deleted projects: their events and rollups.
/// The `meta.db` snapshots and the backups there keep their own retention.
pub(crate) fn purge_copies(cfg: &Config, root: &Path) -> Result<(), String> {
    let Ok(entries) = std::fs::read_dir(deleted_dir(root)) else {
        return Ok(());
    };
    for e in entries.flatten() {
        let name = e.file_name();
        let Some(id) = name.to_str().filter(|n| openlens_storage::valid_project(n)) else {
            continue;
        };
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
        let copy = forget_copy(&st.data_dir, project);
        crate::icon::forget(st, project);
        let _guard = crate::privacy::MAINTENANCE
            .lock()
            .map_err(|_| "maintenance lock poisoned")?;
        crate::flush_for(st, project)?;
        remove_dirs(&project_dirs(st, project))?;
        crate::privacy::erased(st, project);
        st.boards.closed().project_changed(project);
        copy.map_err(|e| format!("the project is deleted, but not its S3 copy: {e}"))?;
    }
    Ok(existed)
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
    let mut ids = std::collections::BTreeSet::new();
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
