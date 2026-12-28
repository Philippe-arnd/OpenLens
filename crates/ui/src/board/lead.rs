//! The lead card of a release found regressed (#615, #1145): what its
//! finding concludes with who wrote it, the measures grouped by layer, the
//! next step, the errors on the release and the full comparison. It offers
//! no button that writes anywhere: the agent files the ticket and records
//! its link (D-166).

use crate::*;
use openlens_engine::board_verdict::Lead;

/// The card.
pub(super) fn card(pid: &str, f: &Filters, l: &Lead) -> Markup {
    let rel = &l.release;
    let on = Filters {
        release: Some(rel.clone()),
        ..f.clone()
    };
    html! {
        article.card.lead {
            div.lead-top {
                span.rank aria-hidden="true" { "01" }
                span.tag.tone-bad { (icon("alert")) "Release regressed" }
                span.muted.small {
                    @match (&l.previous, l.sessions.1) {
                        (Some(p), Some(n)) => { (rel) " vs " (p) " · " (compact(l.sessions.0)) " vs " (compact(n)) " sessions" }
                        _ => { (rel) " · " (compact(l.sessions.0)) " sessions" }
                    }
                }
            }
            div.lead-text {
                h2 { span.sr-only { "Finding 1: " } (l.headline) } // no_detail: the actions below
                @if !shared() { p.evidence { (l.evidence) } }
            }
            (crate::release_verdict::layers(&l.layers))
            // A shared board says the conclusion, never who wrote what.
            @if !shared() {
                div.next {
                    (icon("idea"))
                    div {
                        strong { "Next step" }
                        p { (l.next_step) }
                    }
                }
                div.actions {
                    a.btn.primary href=(detail_url(pid, "/errors", &on)) { "Errors on " (rel) }
                    a.btn.ghost href={ "/p/" (pid) "/releases?env=" (url_enc(&f.environment)) } { "Full comparison" }
                }
            }
        }
    }
}
