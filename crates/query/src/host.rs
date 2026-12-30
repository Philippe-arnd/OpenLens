//! Query memory and parallelism from the machine, not constants (#444).
//!
//! The query memory pool was a fixed 768 MiB and every query used two
//! partitions, whatever the host: memory beyond 1 GiB was never used, and
//! under 768 MiB the kernel killed the process before DataFusion spilled.
//! Both now follow the container (D-033), and the pool stops at 768 MiB
//! (D-097). Under a limit the pool takes 45 % of it (D-133): the rest of
//! the process (caches, Parquet buffers, HTTP) needed more than the 256
//! MiB it was left, and 4 M events under a 1 GiB cap were killed. There
//! is no setting: when the detection is wrong, the detection is fixed.

use std::path::Path;

use crate::Limits;

const MIB: u64 = 1024 * 1024;
/// Share of the memory limit given to the pool, in percent (D-133). The
/// other 55 % is for the rest of the process: HTTP, ingestion buffers,
/// caches, Parquet reads outside the pool, the allocator's own overhead.
const SHARE_PERCENT: u64 = 45;
/// Smallest pool, even on a tiny host: below it no board can run. It
/// applies only under about 284 MiB, so the share holds down to the
/// smallest instance (D-133).
const FLOOR: u64 = 128 * MIB;
/// Largest pool, whatever the host (D-097), and the pool when no limit is
/// known: with the rest of the process, measured at 1.2-1.4 GB under a
/// 2 GiB cap at 4 M events (D-133), it keeps OpenLens between 1 and 2 GiB.
/// A query that needs more spills to disk or answers
/// *narrow the dates* (D-071, D-267) instead of growing with the machine.
const CEILING: u64 = 768 * MIB;

/// The memory this process may use, in bytes: the cgroup limit (v2, then
/// v1), capped by physical memory, or physical memory alone. `None` when
/// none of them can be read.
pub(crate) fn memory_limit() -> Option<u64> {
    let physical = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| meminfo_total(&s));
    let own = std::fs::read_to_string("/proc/self/cgroup")
        .ok()
        .and_then(|s| own_cgroup(&s));
    let v2 = own.and_then(|path| {
        // In a container the process's cgroup is the root of what it
        // sees; under systemd (`MemoryMax=`) it is a path below the root,
        // and any ancestor may set a tighter limit.
        ancestors(&path)
            .filter_map(|dir| read_limit(&Path::new("/sys/fs/cgroup").join(dir).join("memory.max")))
            .min()
    });
    let cgroup =
        v2.or_else(|| read_limit(Path::new("/sys/fs/cgroup/memory/memory.limit_in_bytes")));
    effective(cgroup, physical)
}

/// The cgroup v2 path of this process, from `/proc/self/cgroup`
/// (`0::/system.slice/openlens.service`), without its leading `/`.
pub(crate) fn own_cgroup(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix("0::"))
        .map(|p| p.trim().trim_start_matches('/').to_owned())
}

/// `a/b/c`, then `a/b`, `a` and `` (the root).
fn ancestors(path: &str) -> impl Iterator<Item = &str> {
    let mut next = Some(path);
    std::iter::from_fn(move || {
        let cur = next?;
        next = if cur.is_empty() {
            None
        } else {
            Some(
                cur.rfind('/')
                    .map_or("", |i| cur.get(..i).unwrap_or_default()),
            )
        };
        Some(cur)
    })
}

/// The query pool for a process allowed `limit` bytes: [`SHARE_PERCENT`]
/// of the limit, between [`FLOOR`] and [`CEILING`] (D-133).
pub(crate) fn pool_for(limit: Option<u64>) -> u64 {
    match limit {
        Some(l) => (l / 100)
            .saturating_mul(SHARE_PERCENT)
            .clamp(FLOOR, CEILING),
        // Unknown host: the ceiling.
        None => CEILING,
    }
}

/// Threads for queries: the CPUs this process may use (quota included),
/// from 1 to 8.
pub(crate) fn query_threads() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 8))
}

/// Pool per hot query slot: a board query that runs beside others gets
/// about this much of the pool before it spills (#748).
const POOL_PER_SLOT: u64 = 128 * MIB;
/// Fewest hot queries at once, whatever the pool: one long query does not
/// hold back all the others (#748). A query that runs alone does (D-267).
const MIN_SLOTS: usize = 2;

/// Hot queries that run at once over a pool of `pool` bytes with `threads`
/// query threads (#748): one per [`POOL_PER_SLOT`] of the pool, at most
/// the threads, at least [`MIN_SLOTS`]. No more than those under a memory
/// limit that keeps the pool below [`CEILING`]: what a query reads from the
/// files is outside the pool, on each of its threads, and three at once took
/// a server of 1 GiB past the 900 MB it promises (D-482). A board starts some thirty
/// queries; beyond this they only split the pool thinner, so each spills
/// or fails (*a query ran out of memory beside others*), and add their
/// memory outside it. No setting (D-014): it follows the pool (D-133).
pub(crate) fn query_slots(pool: u64, threads: usize) -> usize {
    if pool < CEILING {
        return MIN_SLOTS;
    }
    let by_pool = usize::try_from(pool / POOL_PER_SLOT).unwrap_or(usize::MAX);
    by_pool.min(threads).max(MIN_SLOTS)
}

fn read_limit(path: &Path) -> Option<u64> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| parse_limit(&s))
}

/// A cgroup memory limit file: a number of bytes, or `max` (no limit).
/// cgroup v1 writes a huge number instead of `max`; [`effective`] caps it.
pub(crate) fn parse_limit(text: &str) -> Option<u64> {
    let t = text.trim();
    if t == "max" {
        return None;
    }
    t.parse::<u64>().ok().filter(|&n| n > 0)
}

/// `MemTotal` of `/proc/meminfo`, in bytes.
pub(crate) fn meminfo_total(text: &str) -> Option<u64> {
    text.lines().find_map(|l| {
        let rest = l.strip_prefix("MemTotal:")?;
        let kib = rest.trim().strip_suffix("kB")?.trim().parse::<u64>().ok()?;
        kib.checked_mul(1024)
    })
}

/// The cgroup limit unless it is above physical memory (no real limit).
pub(crate) fn effective(cgroup: Option<u64>, physical: Option<u64>) -> Option<u64> {
    match (cgroup, physical) {
        (Some(c), Some(p)) => Some(c.min(p)),
        (Some(c), None) => Some(c),
        (None, p) => p,
    }
}

/// This process's resident memory in MiB (`VmRSS`), for the query log;
/// none when `/proc` cannot be read.
pub(crate) fn resident_mib() -> Option<u64> {
    status_mib("VmRSS:")
}

/// The most resident memory this process has had, in MiB (`VmHWM`).
pub(crate) fn peak_mib() -> Option<u64> {
    status_mib("VmHWM:")
}

fn status_mib(name: &str) -> Option<u64> {
    std::fs::read_to_string("/proc/self/status")
        .ok()?
        .lines()
        .find_map(|l| l.strip_prefix(name))?
        .trim()
        .strip_suffix("kB")?
        .trim()
        .parse::<u64>()
        .ok()
        .map(|kib| kib / 1024)
}

/// A byte count in MiB, for the startup log.
pub(crate) fn mib(bytes: u64) -> u64 {
    bytes / MIB
}

impl Limits {
    /// The defaults, with the memory pool sized to this host (#444, D-033):
    /// 45 % of the container's memory limit (cgroup v2 or v1, else
    /// physical memory), from 128 MiB to 768 MiB (D-097, D-133). Logs what
    /// it chose: one INFO line with the pool and the limit seen.
    pub fn from_host() -> Self {
        let limit = memory_limit();
        let pool = pool_for(limit);
        tracing::info!(
            query_memory_mib = mib(pool),
            memory_limit_mib = limit.map(mib),
            query_threads = query_threads(),
            query_slots = query_slots(pool, query_threads()),
            "query limits from the host"
        );
        Self {
            memory: usize::try_from(pool).unwrap_or(usize::MAX),
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn cgroup_files_never_panic_and_max_means_no_limit() {
        // cgroup v2: a number, or "max".
        assert_eq!(parse_limit("1073741824\n"), Some(1024 * MIB));
        assert_eq!(parse_limit("max\n"), None);
        // cgroup v1 writes "no limit" as a huge number: read as is, then
        // capped by physical memory (see below) or by the ceiling.
        assert_eq!(
            parse_limit("9223372036854771712\n"),
            Some(9_223_372_036_854_771_712)
        );
        assert_eq!(pool_for(parse_limit("9223372036854771712")), CEILING);
        assert_eq!(parse_limit(""), None);
        assert_eq!(parse_limit("garbage"), None);
        assert_eq!(parse_limit("-1"), None);
        assert_eq!(parse_limit("0"), None);
        assert_eq!(parse_limit("99999999999999999999999"), None);
        assert_eq!(parse_limit("12 34"), None);
        assert_eq!(read_limit(Path::new("/nonexistent/memory.max")), None);
    }

    #[test]
    fn a_systemd_unit_limit_is_found_from_the_process_cgroup() {
        assert_eq!(
            own_cgroup("0::/system.slice/openlens.service\n").as_deref(),
            Some("system.slice/openlens.service")
        );
        // In a container, the process sees its cgroup as the root.
        assert_eq!(own_cgroup("0::/\n").as_deref(), Some(""));
        assert_eq!(own_cgroup("12:memory:/x\n"), None);
        let all: Vec<&str> = ancestors("system.slice/openlens.service").collect();
        assert_eq!(all, ["system.slice/openlens.service", "system.slice", ""]);
    }

    #[test]
    fn the_pool_follows_a_small_container_and_stops_at_the_ceiling() {
        // Under the default 1 GiB limit, 45 %: the rest of the process
        // keeps more than half (D-133).
        let gib = 1024 * MIB;
        assert_eq!(pool_for(Some(gib)), gib / 100 * 45);
        assert!(pool_for(Some(gib)) < gib / 2);
        // 2 GiB and more: the ceiling (D-097), the pool does not grow with
        // the machine.
        assert_eq!(pool_for(Some(2 * gib)), CEILING);
        assert_eq!(pool_for(Some(64 * gib)), CEILING);
        assert_eq!(pool_for(Some(u64::MAX)), CEILING);
        // No limit known: the ceiling, which keeps the process between 1
        // and 2 GiB (D-133).
        assert_eq!(pool_for(None), CEILING);
        assert!(pool_for(Some(768 * MIB)) < pool_for(Some(gib)));
        // The share holds down to small instances (D-133): 512 MiB gives
        // about 230 MiB, leaving the rest of the process more than half.
        assert_eq!(pool_for(Some(512 * MIB)), 512 * MIB / 100 * 45);
        assert!(pool_for(Some(512 * MIB)) > 225 * MIB);
        assert!(pool_for(Some(512 * MIB)) < 235 * MIB);
        // A tiny container still gets a usable pool: the floor.
        assert_eq!(FLOOR, 128 * MIB);
        assert_eq!(pool_for(Some(256 * MIB)), FLOOR);
        assert_eq!(pool_for(Some(128 * MIB)), FLOOR);
        assert_eq!(pool_for(Some(1)), FLOOR);
    }

    #[test]
    fn hot_queries_at_once_follow_the_pool_and_never_fall_under_two() {
        let gib = 1024 * MIB;
        // Never under two, however small the pool or few the threads.
        for pool in [
            0,
            1,
            FLOOR,
            pool_for(Some(256 * MIB)),
            pool_for(Some(512 * MIB)),
        ] {
            for threads in [0, 1, 2, 8] {
                assert!(query_slots(pool, threads) >= 2, "{pool} {threads}");
            }
        }
        // A bigger pool lets more run at once, up to the threads.
        let small = query_slots(pool_for(Some(gib)), 8);
        let large = query_slots(pool_for(Some(2 * gib)), 8);
        assert!(large > small, "{small} {large}");
        assert!(query_slots(CEILING, 4) <= 4);
        // Under a 1 GiB cap, no more than on the smallest server, whatever
        // the threads (D-482), and each slot keeps its share of the pool.
        assert_eq!(small, query_slots(FLOOR, 1));
        assert!(pool_for(Some(gib)) / small as u64 >= POOL_PER_SLOT);
    }

    #[test]
    fn a_cgroup_above_physical_memory_is_no_limit() {
        // cgroup v1 writes "no limit" as a huge number.
        assert_eq!(
            effective(Some(9_223_372_036_854_771_712), Some(8 * 1024 * MIB)),
            Some(8 * 1024 * MIB)
        );
        assert_eq!(effective(None, Some(4 * 1024 * MIB)), Some(4 * 1024 * MIB));
        assert_eq!(effective(None, None), None);
        assert_eq!(
            meminfo_total("MemTotal:       16303428 kB\nMemFree: 1 kB\n"),
            Some(16_303_428 * 1024)
        );
        assert_eq!(meminfo_total("nothing"), None);
    }
}
