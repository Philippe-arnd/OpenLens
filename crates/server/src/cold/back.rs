//! Bringing the days that are on S3 only back to the disk.

use std::path::Path;

use super::{Turn, authoritative_cold_days, objects, restore, turn};
use crate::s3::Config;

/// The bytes the cold days of `project` hold on S3.
pub(crate) fn project_bytes(
    cfg: &Config,
    root: &Path,
    meta: &openlens_meta::Meta,
    project: &str,
) -> Result<u64, String> {
    let mut n = 0;
    for (p, day) in authoritative_cold_days(cfg, root, meta)? {
        if p == project {
            let there = objects(cfg, meta, &p, day)?;
            n += there.iter().map(|(_, size)| size).sum::<u64>();
        }
    }
    Ok(n)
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
