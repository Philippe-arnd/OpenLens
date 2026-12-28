//! What OpenLens sees (#1099, D-241): one line under the board's tiles,
//! which every number of the board shares, and the pages behind it.

use openlens_engine::capture_coverage::{CaptureCoverage, Part};

use crate::*;

/// "seen: about 85% of page loads", its change, then the pages and what
/// the measure cannot tell. Nothing when the board did not read it.
pub(super) fn seen(b: &Board) -> Markup {
    let Some(c) = &b.capture_coverage else {
        return html! {};
    };
    html! {
        p.muted.small {
            "Seen: "
            @if let Some(r) = c.seen.share_range { span title={ "95% range: " (range_words(r)) } { (c.sentence()) } }
            @else { (c.sentence()) }
            @if let Some(p) = c.previous.as_ref().and_then(|p| p.share) { ", " (pct(p)) " over the period before" }
            @if c.seen.share.is_some() { ". The numbers above are as received, not corrected." }
        }
        details {
            summary.small.muted { "What OpenLens cannot see" }
            (pages(c))
            ul.small.muted {
                @if let Some(p) = &c.older_sdk { li { (older(p)) } }
                @if let Some(p) = &c.detailed { li { (detailed(p)) } }
                @for l in c.left_out { li { (l) } }
            }
        }
    }
}

fn older(p: &Part) -> String {
    format!(
        "{} of page views come from a browser SDK older than this server.",
        pct(p.share)
    )
}

fn detailed(p: &Part) -> String {
    format!(
        "{} of sessions send their Web Vitals, scrolls and form fields. Counts of people and sessions do not depend on them.",
        pct(p.share)
    )
}

/// The pages as a table: left out of a share link, which names no route.
fn pages(c: &CaptureCoverage) -> Markup {
    if c.pages.is_empty() || shared() {
        return html! {};
    }
    html! {
        div.scroll { table.plain {
            thead { tr {
                th scope="col" { "Page" }
                th.num scope="col" { "Served" } th.num scope="col" { "Reported by a browser" }
                th.num scope="col" { "Seen" } th.num scope="col" { "Period before" }
            } }
            tbody { @for p in &c.pages {
                tr {
                    th scope="row" { code { (p.page) } }
                    td.num { (compact(p.seen.served)) }
                    td.num { (compact(p.seen.reported)) }
                    td.num { (ranged(p.seen.share.unwrap_or_default(), p.seen.share_range)) }
                    td.num.muted { @match p.previous_share { Some(s) => (pct(s)), None => "—" } }
                }
            } }
        } }
        @if c.pages_more > 0 { p.muted.small { (c.pages_more) " more pages." } }
    }
}

#[cfg(test)]
mod tests {
    use openlens_engine::capture_coverage::{PageSeen, Seen};

    use super::*;

    fn board(share: Option<f64>) -> Board {
        let seen = Seen {
            served: 100,
            reported: 70,
            matched: 70,
            share,
            share_range: None,
        };
        Board {
            capture_coverage: Some(CaptureCoverage {
                why: share
                    .is_none()
                    .then(|| "No server SDK sends route stats".into()),
                pages: vec![PageSeen {
                    page: "/pricing".into(),
                    seen: seen.clone(),
                    previous_share: None,
                }],
                seen,
                ..CaptureCoverage::default()
            }),
            ..Board::default()
        }
    }

    #[test]
    fn the_share_seen_is_said_and_an_unknown_one_says_why() {
        assert!(super::seen(&Board::default()).into_string().is_empty());
        let html = super::seen(&board(Some(0.7))).into_string();
        assert!(html.contains("about 70% of page loads"), "{html}");
        assert!(
            html.contains("not corrected") && html.contains("/pricing"),
            "{html}"
        );
        let html = super::seen(&board(None)).into_string();
        assert!(
            html.contains("unknown. No server SDK") && !html.contains("about"),
            "{html}"
        );
        // A share link names no route.
        let html = render_shared(|| super::seen(&board(Some(0.7)))).into_string();
        assert!(html.contains("70%") && !html.contains("/pricing"), "{html}");
    }
}
