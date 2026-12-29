//! What S3 holds that no project here reads (D-307): the copy of a project
//! deleted before 0.19.1. It may also be all that is left of a server that
//! was lost, or belong to another one that uses the same bucket and prefix.
//! Nothing here can tell them apart, so only an admin has it deleted.

use std::collections::BTreeSet;
use std::path::Path;

use chrono::NaiveDate;
use openlens_engine::commands::storage::Leftover;
use openlens_meta::Meta;

use super::bucket::{created, is_own};
use super::{day_of, turn};
use crate::s3::{self, Config, Object};

/// The ids that S3 has a folder for.
fn projects(cfg: &Config) -> Result<BTreeSet<String>, String> {
    let mut trees = s3::list_prefixes(cfg, "rollups/")?;
    trees.push("events/".to_owned());
    let mut out = BTreeSet::new();
    for tree in trees {
        for folder in s3::list_prefixes(cfg, &tree)? {
            let id = folder
                .strip_prefix(tree.as_str())
                .and_then(|f| f.strip_prefix("project="))
                .map(|id| id.trim_end_matches('/'))
                .filter(|id| openlens_storage::valid_project(id));
            out.extend(id.map(str::to_owned));
        }
    }
    Ok(out)
}

/// What S3 holds under the id `project` that is not of the project here, if
/// there is one. Nothing when that id was deleted since 0.19.1: the next
/// copy deletes it.
fn objects_of(
    cfg: &Config,
    root: &Path,
    meta: &Meta,
    project: &str,
) -> Result<Vec<Object>, String> {
    if crate::purge::copy_pending(root, project) {
        return Ok(Vec::new());
    }
    let mut out = s3::list_objects(cfg, &format!("events/project={project}/"))?;
    let created = created(meta, project)?;
    if let Some(since) = created {
        let name = |o: &Object| o.key.rsplit('/').next().unwrap_or_default().to_owned();
        out.retain(|o| !is_own(&name(o), since));
    }
    for tables in s3::list_prefixes(cfg, "rollups/")? {
        let tree = format!("{tables}project={project}/");
        let Some(since) = created else {
            out.extend(s3::list_objects(cfg, &tree)?);
            continue;
        };
        for day in s3::list_prefixes(cfg, &tree)? {
            // A table has the same name whoever made it: those of a day on
            // the disk replaced the older ones, or will with the next copy.
            if !root.join(&day).is_dir() {
                let there = s3::list_objects(cfg, &day)?.into_iter();
                out.extend(there.filter(|o| o.modified.is_some_and(|at| at < since)));
            }
        }
    }
    out.retain(|o| !root.join(&o.key).is_file());
    Ok(out)
}

/// What S3 holds under the id `project` that no project here reads.
pub(crate) fn of(
    cfg: &Config,
    root: &Path,
    meta: &Meta,
    project: &str,
) -> Result<Option<Leftover>, String> {
    let there = objects_of(cfg, root, meta, project)?;
    let day = |o: &Object| o.key.split('/').find_map(day_of);
    let days: BTreeSet<NaiveDate> = there.iter().filter_map(day).collect();
    let reused = created(meta, project)?.is_some();
    Ok((!there.is_empty()).then(|| Leftover {
        project: project.to_owned(),
        reused,
        objects: there.len(),
        bytes: there.iter().map(|o| o.size).sum(),
        days: days.len(),
        first_day: days.first().map(ToString::to_string),
        last_day: days.last().map(ToString::to_string),
    }))
}

/// [`of`] for every id that S3 has a folder for.
pub(crate) fn list(cfg: &Config, root: &Path, meta: &Meta) -> Result<Vec<Leftover>, String> {
    let mut out = Vec::new();
    for project in projects(cfg)? {
        out.extend(of(cfg, root, meta, &project)?);
    }
    Ok(out)
}

/// Delete what [`of`] found under the id `project`. Returns the objects
/// deleted.
pub(crate) fn delete(
    cfg: &Config,
    root: &Path,
    meta: &Meta,
    project: &str,
) -> Result<usize, String> {
    let mut n = 0;
    for o in objects_of(cfg, root, meta, project)? {
        // A project created since they were listed may have sent a table
        // under the same name: the copy job waits for this turn, and what it
        // sent is on the disk.
        let _turn = turn();
        if root.join(&o.key).is_file() {
            continue;
        }
        s3::delete(cfg, &o.key)?;
        n += 1;
    }
    Ok(n)
}
