//! What S3 holds of the days: whose it is, and what was rewritten (D-307).
//!
//! The objects of a project deleted before 0.19.1 are still there, and a new
//! project whose name gives the same id finds them under its own. A file of
//! events is named after the moment it was written (UUID v7): one written
//! before its project was created belongs to another one. No reader gets it,
//! and only an admin has it deleted.

use std::collections::BTreeSet;
use std::path::Path;

use chrono::{DateTime, NaiveDate, Utc};
use openlens_meta::Meta;

use super::{cold_days, locked, marker, read_marker, rel, remove_if_there, turn, write_marker};
use crate::s3::{self, Config};

/// Since when what is written under the id `project` is its own; `None` when
/// there is no such project. A creation date in the future is the mistake of
/// a clock, and says nothing.
pub(super) fn created(meta: &Meta, project: &str) -> Result<Option<DateTime<Utc>>, String> {
    let at = meta.project_created(project).map_err(|e| e.to_string())?;
    Ok(at.map(|at| {
        if at > Utc::now() {
            DateTime::UNIX_EPOCH
        } else {
            at
        }
    }))
}

/// Whether the file `name` was written since `created`. A name that does not
/// say when it was written is not one of another project.
pub(super) fn is_own(name: &str, created: DateTime<Utc>) -> bool {
    openlens_storage::written_at(name)
        .is_none_or(|at| at.timestamp_millis() >= created.timestamp_millis())
}

/// `(file name, size)` of what S3 holds of a day of `project`, but for what
/// a deleted project of the same id left there.
pub(super) fn objects(
    cfg: &Config,
    meta: &Meta,
    project: &str,
    day: NaiveDate,
) -> Result<Vec<(String, u64)>, String> {
    let created = created(meta, project)?.ok_or_else(|| format!("no project {project}"))?;
    let mut all = s3::objects(cfg, &rel(project, day))?;
    all.retain(|(name, _)| is_own(name, created));
    Ok(all)
}

/// Take the files of deleted projects out of the markers. A version before
/// 0.20 wrote one for every day it found on S3. Whole days go with their
/// marker: a project created later does not find them.
pub(super) fn drop_foreign_markers(root: &Path, meta: &Meta) -> Result<(), String> {
    for (project, day) in cold_days(root) {
        if crate::purge::copy_pending(root, &project) {
            continue;
        }
        let created = created(meta, &project)?;
        let foreign = |name: &String| created.is_none_or(|since| !is_own(name, since));
        let look = || read_marker(root, &project, day);
        if look()?.is_none_or(|m| created.is_some() && !m.names.iter().any(foreign)) {
            continue;
        }
        let _turn = turn();
        locked(root, &project, || {
            let Some(mut m) = look()? else {
                return Ok::<(), String>(());
            };
            m.names.retain(|name| !foreign(name));
            tracing::info!(%project, %day, "S3 files of a deleted project left out");
            if m.names.is_empty() {
                remove_if_there(&marker(root, &project, day))
            } else {
                write_marker(root, &project, day, &m.names, m.settled)
            }
        })?;
    }
    Ok(())
}

/// In the folder of a cold day on S3, the names of the files that its rewrites
/// deleted. A marker that names one of them, on a disk put back from a
/// backup, is out of date. Without this list, a day whose events were all
/// erased looks as if S3 had lost it.
const REWRITTEN: &str = ".rewritten";

fn rewritten_key(project: &str, day: NaiveDate) -> String {
    format!("{}/{REWRITTEN}", rel(project, day))
}

/// The files that the rewrites of a cold day deleted, since 0.20.
pub(super) fn rewritten(
    cfg: &Config,
    project: &str,
    day: NaiveDate,
) -> Result<BTreeSet<String>, String> {
    let text = s3::get_if_there(cfg, &rewritten_key(project, day))?.unwrap_or_default();
    Ok(s3::names_in(&String::from_utf8_lossy(&text)))
}

/// Add `names` to [`rewritten`], before they are deleted.
pub(super) fn note_rewritten(
    cfg: &Config,
    project: &str,
    day: NaiveDate,
    names: &[&str],
) -> Result<(), String> {
    let mut all = rewritten(cfg, project, day)?;
    all.extend(names.iter().map(|n| (*n).to_owned()));
    let text: String = all.iter().map(|n| format!("{n}\n")).collect();
    s3::put(cfg, &rewritten_key(project, day), text.as_bytes())
}
