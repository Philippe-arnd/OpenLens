//! Bringing the days that are on S3 only back to the disk.

use std::path::Path;

use super::{Turn, authoritative_cold_days, is_cold, objects, restore, turn};
use crate::s3::{self, Config};

/// The cold days of `project`, or of every one, and their bytes on S3.
pub(crate) fn cold_size(
    cfg: &Config,
    root: &Path,
    meta: &openlens_meta::Meta,
    project: Option<&str>,
) -> Result<(usize, u64), String> {
    let (mut days, mut bytes) = (0, 0);
    for (p, day) in authoritative_cold_days(cfg, root, meta)? {
        if project.is_none_or(|only| only == p) {
            let there = objects(cfg, meta, &p, day)?;
            days += 1;
            bytes += there.iter().map(|(_, size)| size).sum::<u64>();
        }
    }
    Ok((days, bytes))
}

/// Every cold day of `project` back on disk (a person's export reads
/// them), without the people forgotten since they left it. They go back to
/// S3 at the next hourly pass, not before the turn returned ends. Returns
/// the days too.
pub(crate) fn restore_project(
    cfg: &Config,
    root: &Path,
    meta: &openlens_meta::Meta,
    project: &str,
) -> Result<(usize, Turn), String> {
    let turn = turn();
    let mut n = 0;
    for (p, day) in authoritative_cold_days(cfg, root, meta)? {
        if p == project {
            restore(cfg, root, meta, &p, day)?;
            n += 1;
        }
    }
    Ok((n, turn))
}

/// Every cold day of every project back on the disk, for good (D-308): the
/// cold tier is off. `stop` is asked before each day why not to go on. A day
/// that fails does not stop the others, unless S3 does not answer: the first
/// error is returned at the end. Returns the days.
pub(crate) fn restore_all(
    cfg: &Config,
    root: &Path,
    meta: &openlens_meta::Meta,
    stop: impl Fn() -> Option<String>,
) -> Result<usize, String> {
    let (mut n, mut failed) = (0, None);
    for (project, day) in authoritative_cold_days(cfg, root, meta)? {
        if let Some(why) = stop() {
            return Err(why);
        }
        let _turn = turn();
        if !is_cold(root, &project, day) {
            continue;
        }
        match restore(cfg, root, meta, &project, day) {
            Ok(_) => n += 1,
            Err(why) => {
                tracing::warn!(%project, %day, err = %why, "a cold day did not come back");
                if !s3::reachable(cfg) {
                    return Err(why);
                }
                failed = failed.or(Some(why));
            }
        }
    }
    failed.map_or(Ok(n), Err)
}
