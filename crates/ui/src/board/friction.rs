//! The frictions seen in the most recorded sessions (#1060, D-155): what
//! happened, on which page, in how many sessions and how that moved.
//! Counts only: what to do about them is for a finding (#1148, D-212).
//! They read the last 14 days: recordings are kept 30.

use crate::*;
use openlens_engine::frictions::MAX_DAYS;

/// The section; nothing while no friction was read.
pub(super) fn frictions(pid: &str, f: &Filters, b: &Board) -> Markup {
    let groups = b.frictions.as_deref().unwrap_or_default();
    html! {
        @if !groups.is_empty() {
            section.stack aria-labelledby="fric-h" {
                div.section-head {
                    h2 id="fric-h" { "Frictions in the recorded sessions" } // no_detail: the link beside it opens them all
                    @if !shared() {
                        a.small href={ (detail_url(pid, "/pages", f)) "#struggle-h" } { "All frictions" }
                    }
                }
                p.muted.small { "Those seen in the most sessions of the last " (MAX_DAYS) " days." }
                (crate::struggle::rows(pid, groups, groups.len()))
            }
        }
    }
}
