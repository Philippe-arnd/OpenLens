//! *Findings* (#1148, D-212): when the app was last analysed and by whom,
//! always there, then what the owner and their agent concluded, by the
//! priority they gave, each with its author and its date. OpenLens adds no
//! word: without a finding, the section says so and the measures around it
//! stand alone. A finding on the newest release has its measures by layer
//! beside it. On a share link, only what each concludes and when.

use crate::analysed::{Beside, cards, last, none};
use crate::*;
use openlens_engine::findings::{Finding, Kind};

/// Where a finding leads.
fn links(pid: &str, f: &Filters, b: &Board, x: &Finding) -> Vec<(String, String)> {
    if shared() {
        return Vec::new();
    }
    let s = &x.subject;
    match x.kind {
        Kind::Release => {
            let on = Filters {
                release: Some(s.clone()),
                ..f.clone()
            };
            vec![
                (detail_url(pid, "/errors", &on), format!("Errors on {s}")),
                (
                    format!("/p/{pid}/releases?env={}", url_enc(&f.environment)),
                    "Full comparison".to_owned(),
                ),
            ]
        }
        Kind::Feature => {
            let page = detail_url(pid, &format!("/features/{}", url_enc(s)), f);
            let name = b
                .features
                .iter()
                .find(|u| u.key == *s)
                .and_then(|u| u.name.clone())
                .unwrap_or_else(|| s.clone());
            let mut out = vec![(page.clone(), name)];
            // What its users said this week (#718), when they did.
            if let Some((_, n)) = b.feedback_week.iter().find(|(k, n)| k == s && *n > 0) {
                out.push((
                    format!("{page}#said-h"),
                    format!("{} feedback this week", compact(*n)),
                ));
            }
            out
        }
        Kind::Ticket => vec![(
            format!("/p/{pid}/actions/{}", url_enc(s)),
            "Its recommendation".to_owned(),
        )],
        Kind::Account => vec![(detail_url(pid, "/accounts", f), "Accounts".to_owned())],
        Kind::App => Vec::new(),
    }
}

/// The measures of the newest release beside the finding on it.
fn measures(b: &Board, x: &Finding) -> Markup {
    let layers = b
        .latest_release
        .as_ref()
        .and_then(openlens_engine::board_verdict::LatestRelease::report)
        .filter(|r| x.kind == Kind::Release && r.release == x.subject)
        .map(openlens_engine::board_verdict::layers)
        .unwrap_or_default();
    crate::release_verdict::layers(&layers)
}

/// The section, on Next actions, closed at first: the cards above ask about
/// the same findings. `b` has the findings, and the names and
/// the measures beside them when Home was counted lately.
pub fn findings_section(pid: &str, f: &Filters, b: &Board) -> Markup {
    let a = &b.analysed;
    let unread = a.unavailable.is_some();
    let note = match a.findings.len() {
        0 => "all findings".to_owned(),
        n => format!("all findings ({n})"),
    };
    html! {
        (crate::page_parts::more_fold(&note, unread, html! {
            section.focus aria-labelledby="find-t" {
                h3 id="find-t" { "All findings" } // no_detail: each finding carries its links
                // A link to it opens the fold.
                div id="find-h" {
                    p.muted.small {
                        (last(a.last_analysis.as_ref(), unread)) "."
                        @if a.findings.is_empty() && !unread { " " (none(a.last_analysis.is_some())) }
                    }
                    (cards(&a.findings, |x| Beside { measures: measures(b, x), links: links(pid, f, b, x) }))
                }
            }
        }))
    }
}
