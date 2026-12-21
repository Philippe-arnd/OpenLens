//! A batch of releases written back (#1031, D-162): every release of it
//! is written, its summary listing the releases judged together, the
//! candidates marked. OpenLens opens no issue (D-166); an issue an earlier
//! version filed under the batch's last release still gets the news that
//! it is healthy now, once.

use openlens_meta::release_writes::ReleaseWrite;

use super::{Judged, escape};
use crate::commands::Host;
use crate::commands::tickets::{self, Ticket};
use crate::verdict::Report;

/// Releases of a batch named in its line.
const SHOWN: usize = 30;

/// The releases judged together with `r`, oldest first.
pub(super) fn releases(r: &Report) -> Vec<String> {
    r.batch.clone().map(|b| b.releases).unwrap_or_default()
}

impl Judged {
    /// Judged with other releases (#1031, D-162).
    pub(super) fn batched(&self) -> bool {
        self.batch.len() > 1
    }

    /// The release a batch's issue is under: the batch's last, the one
    /// the board leads with; the release itself when judged alone.
    pub(super) fn subject(&self) -> &str {
        self.batch
            .last()
            .filter(|_| self.batched())
            .map_or(self.release.as_str(), String::as_str)
    }
}

/// The releases of a batch, outside strings escaped, the candidates
/// marked.
fn batch_line(j: &Judged) -> String {
    let names: Vec<String> = j
        .batch
        .iter()
        .take(SHOWN)
        .map(|r| {
            let r2 = escape(r, 100);
            if j.candidates.contains(r) {
                format!("{r2} (candidate)")
            } else {
                r2
            }
        })
        .collect();
    let more = j.batch.len().saturating_sub(SHOWN);
    let more = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    format!(
        "Judged with {} releases, too short to judge alone: {}{more}.",
        j.batch.len(),
        names.join(", ")
    )
}

/// The batch's line in a verdict summary; empty for a release judged
/// alone.
pub(super) fn summary_line(j: &Judged) -> String {
    if j.batched() {
        format!("- {}\n", batch_line(j))
    } else {
        String::new()
    }
}

/// The fingerprint of a release's issue, `subject` being
/// `environment:release`: the board's "release" finding's, as the issue
/// an earlier version filed and an agent's recorded one carry.
pub(super) fn fingerprint(project: &str, subject: &str) -> String {
    crate::commands::short_hash(&format!("{project}|release|{subject}"))
}

/// Whether the news that a release no longer looks regressed is left to
/// its batch's last release: only when the release's own issue is the
/// batch's, which that release comments on. A release whose issue is
/// another one (filed before it was judged with others) comments on it.
pub(super) fn left_to_last<H: Host>(host: &H, project: &str, j: &Judged, w: &ReleaseWrite) -> bool {
    let Some((own, _)) = &w.issue else {
        return false;
    };
    is_batch_issue(project, j, *own, &tickets::load(host.meta(), project))
}

/// Whether issue `own` of the release `j` is its batch's issue, filed
/// under the batch's last release (another release than `j`).
pub(super) fn is_batch_issue(project: &str, j: &Judged, own: i64, tickets: &[Ticket]) -> bool {
    if !j.batched() || j.subject() == j.release {
        return false;
    }
    let fp = fingerprint(project, &format!("{}:{}", super::ENVIRONMENT, j.subject()));
    tickets.iter().any(|t| {
        t.fp == fp && t.issue.as_ref().and_then(|(n, _)| i64::try_from(*n).ok()) == Some(own)
    })
}
