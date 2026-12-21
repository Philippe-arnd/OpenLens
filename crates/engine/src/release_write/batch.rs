//! A batch of releases written back (#1031, D-162): every release of it
//! is written, with one issue for the batch, filed under its last release
//! (the one the board leads with) and listing the releases judged
//! together, the candidates marked.

use openlens_meta::release_writes::ReleaseWrite;

use super::{ISSUE_PRS, Judged, escape};
use crate::commands::Host;
use crate::commands::tickets::{self, Draft, Ticket};
use crate::verdict::Report;

/// The releases judged together with `r`, oldest first.
pub(super) fn releases(r: &Report) -> Vec<String> {
    r.batch.clone().map(|b| b.releases).unwrap_or_default()
}

impl Judged {
    /// Judged with other releases (#1031, D-162).
    pub(super) fn batched(&self) -> bool {
        self.batch.len() > 1
    }

    /// The release a batch's issue is filed under: the batch's last, the
    /// one the board leads with; the release itself when judged alone.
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
        .take(ISSUE_PRS)
        .map(|r| {
            let r2 = escape(r, 100);
            if j.candidates.contains(r) {
                format!("{r2} (candidate)")
            } else {
                r2
            }
        })
        .collect();
    let more = j.batch.len().saturating_sub(ISSUE_PRS);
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

/// The open issue a release of a batch links instead of filing one: the
/// batch's, when another release of it filed it.
pub(super) fn filed<H: Host>(host: &H, project: &str, j: &Judged, draft: &Draft) -> Option<Ticket> {
    if !j.batched() {
        return None;
    }
    tickets::load(host.meta(), project)
        .into_iter()
        .find(|t| t.fp == draft.ticket.fp && t.issue.is_some() && t.closed.is_none())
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

/// The batch's section in a regression issue; empty for a release judged
/// alone.
pub(super) fn issue_section(j: &Judged) -> String {
    if j.batched() {
        format!("\n## Releases judged together\n\n{}\n", batch_line(j))
    } else {
        String::new()
    }
}

/// The fingerprint of a release's issue, `subject` being
/// `environment:release`: the board's "release" finding's, so a click on
/// the board and the write-back share one issue.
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
