//! OpenLens's own footprint (#990): the process's resident memory, read
//! from `/proc/self/status` (Linux; nothing elsewhere), sampled once a
//! minute into one row per UTC day in the metadata store, with the starts
//! counted at boot. `/metrics` and `capacity.get` read it.
//!
//! `VmRSS` is the process's resident set, not the container's cgroup
//! figure that `docker stats` shows (which also counts the page cache):
//! the two differ, and this one is what OpenLens itself holds.

use std::io::Read as _;
use std::sync::OnceLock;

use chrono::{DateTime, Utc};
use openlens_engine::capacity::Memory;

use crate::AppState;

/// Most bytes of `/proc/self/status` read (it is a few kB).
const STATUS_MAX: u64 = 64 * 1024;

static STARTED: OnceLock<DateTime<Utc>> = OnceLock::new();

/// When this process started (set at boot, or on first use).
pub(crate) fn started_at() -> DateTime<Utc> {
    *STARTED.get_or_init(Utc::now)
}

/// Resident memory, from `/proc/self/status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Rss {
    /// `VmRSS`, bytes.
    pub(crate) resident: u64,
    /// `VmHWM` (the largest `VmRSS` so far), bytes, when present.
    pub(crate) peak: Option<u64>,
}

/// One `Name:   123 kB` field of `/proc/self/status`, in bytes.
fn field(text: &str, name: &str) -> Option<u64> {
    let line = text
        .lines()
        .find_map(|l| l.strip_prefix(name).and_then(|rest| rest.strip_prefix(':')))?;
    let mut parts = line.split_whitespace();
    let n: u64 = parts.next()?.parse().ok()?;
    let scale: u64 = match parts.next() {
        // The kernel writes `kB` for 1024 bytes.
        Some("kB") => 1024,
        None => 1,
        Some(_) => return None,
    };
    if parts.next().is_some() {
        return None;
    }
    n.checked_mul(scale)
}

/// The resident memory in a `/proc/self/status` text: `None` without a
/// readable `VmRSS`.
pub(crate) fn parse_status(text: &str) -> Option<Rss> {
    Some(Rss {
        resident: field(text, "VmRSS")?,
        peak: field(text, "VmHWM"),
    })
}

/// The process's resident memory now, when the system reports it.
pub(crate) fn read() -> Option<Rss> {
    let file = std::fs::File::open("/proc/self/status").ok()?;
    let mut text = String::new();
    file.take(STATUS_MAX).read_to_string(&mut text).ok()?;
    parse_status(&text)
}

/// The process's memory now, for `capacity.get`.
pub(crate) fn memory() -> Option<Memory> {
    read().map(|r| Memory {
        rss_bytes: r.resident,
        peak_bytes: r.peak,
        started_at: started_at().to_rfc3339(),
    })
}

/// At boot: note the start time and count a start on today's row.
/// Blocking.
pub(crate) fn boot(state: &AppState) {
    let at = started_at();
    if let Err(err) = state.meta.record_self_start(at) {
        tracing::warn!(%err, "cannot record the start in the footprint history");
    }
}

/// One sample (every minute): the resident memory and the bytes under
/// the data directory at the last disk measurement, added to today's
/// row. Nothing when the memory cannot be read. Blocking.
pub(crate) fn sample(state: &AppState) {
    let Some(rss) = read() else {
        return;
    };
    let data_bytes = state
        .caches
        .capacity
        .lock()
        .ok()
        .and_then(|c| c.as_ref().map(|(_, u)| u.used));
    if let Err(err) = state
        .meta
        .record_self_sample(Utc::now(), rss.resident, data_bytes)
    {
        tracing::warn!(%err, "cannot record the footprint sample");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATUS: &str = "Name:\topenlens\nUmask:\t0022\nState:\tS (sleeping)\n\
VmPeak:\t 1203456 kB\nVmSize:\t 1100000 kB\nVmHWM:\t  250000 kB\nVmRSS:\t  180000 kB\n\
RssAnon:\t  150000 kB\nThreads:\t12\n";

    #[test]
    fn the_resident_memory_and_its_peak_are_read_in_bytes() {
        let r = parse_status(STATUS);
        assert!(r.is_some_and(|r| r.resident == 180_000 * 1024));
        assert!(r.is_some_and(|r| r.peak.is_some_and(|p| p > r.resident)));
        // `VmRSS` is not `RssAnon`, whatever the order.
        assert!(r.is_some_and(|r| r.resident > 150_000 * 1024));
    }

    #[test]
    fn a_missing_resident_set_is_none_and_a_missing_peak_is_only_the_peak() {
        assert_eq!(parse_status("Name:\topenlens\nThreads:\t12\n"), None);
        assert_eq!(parse_status(""), None);
        let no_peak = parse_status("VmRSS:\t  4 kB\n");
        assert!(no_peak.is_some_and(|r| r.peak.is_none() && r.resident > 0));
    }

    #[test]
    fn a_malformed_resident_set_is_none() {
        for bad in [
            "VmRSS:\t  lots kB\n",
            "VmRSS:\t  -4 kB\n",
            "VmRSS:\t  4 parsecs\n",
            "VmRSS:\t  4 kB extra\n",
            "VmRSS:\n",
            "VmRSS:\t  99999999999999999999 kB\n",
            "VmRSS:\t  18446744073709551615 kB\n",
        ] {
            assert_eq!(parse_status(bad), None, "{bad:?}");
        }
    }
}
