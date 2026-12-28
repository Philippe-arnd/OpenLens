//! What the owner and their agent concluded, on a page (#1148, D-212):
//! when the app was last analysed and by whom, always shown, then the
//! findings by the priority their author gave, the first one as a large
//! card. The board, the weekly digest and the portfolio share it, so a
//! finding reads the same everywhere. Its words are data: maud escapes
//! them. A shared page gets redacted findings
//! ([`openlens_engine::analysed::Analysed::for_share`]).

use crate::*;
use chrono::Utc;
use openlens_engine::analysed::{self, LastAnalysis, UNREAD, last_line};
use openlens_engine::findings::{Finding, Kind};

/// Findings the list shows before "Show all".
const ROWS: usize = 4;

/// *Last analysis: 27 Dec 2026, by claude (12 days ago)*, *Not analysed
/// yet*, or that the findings could not be read.
pub(crate) fn last(at: Option<&LastAnalysis>, unavailable: bool) -> String {
    if unavailable {
        UNREAD.to_owned()
    } else {
        last_line(at, Utc::now())
    }
}

/// What a finding is about, with the colour of its author's word.
fn about(f: &Finding) -> Markup {
    let (glyph, word) = match f.kind {
        Kind::Release => ("release", "Release"),
        Kind::Ticket => ("task", "Ticket"),
        Kind::Feature => ("layers", "Feature"),
        Kind::Account => ("users", "Account"),
        Kind::App => ("globe", "App"),
    };
    let tone = analysed::tone(&f.latest.said.conclusion);
    html! {
        span class={ "tag tone-" (tone) } { (icon(glyph)) (word) }
        @if let Some(p) = f.latest.said.priority { span.tag { (p.word()) " priority" } }
    }
}

/// Who wrote it, when, how long ago, and what came out since.
pub(crate) fn when(f: &Finding) -> Markup {
    html! {
        (analysed::byline(f, Utc::now()))
        @if let Some(c) = &f.changed_since { "; since then, " (c) }
    }
}

/// What a page adds to a finding.
#[derive(Default)]
pub(crate) struct Beside {
    /// The measures behind it.
    pub(crate) measures: Markup,
    /// Where to look: address, label. None on a share link.
    pub(crate) links: Vec<(String, String)>,
}

fn lead(f: &Finding, b: &Beside) -> Markup {
    let said = &f.latest.said;
    html! {
        article.card.lead {
            div.lead-top { (about(f)) span.muted.small { (when(f)) } }
            div.lead-text {
                h3 { (f.headline()) }
                @if !said.reason.is_empty() { p.evidence { (said.reason) } }
            }
            (b.measures)
            @if let Some(n) = &said.next_step {
                div.next { (icon("idea")) div { strong { "Next step" } p { (n) } } }
            }
            @if !b.links.is_empty() {
                div.actions {
                    @for (i, (href, label)) in b.links.iter().enumerate() {
                        a class=(if i == 0 { "btn primary" } else { "btn ghost" }) href=(href) { (label) }
                    }
                }
            }
        }
    }
}

fn row(f: &Finding, b: &Beside) -> Markup {
    let said = &f.latest.said;
    html! {
        li.row.finding {
            div {
                h3 { (f.headline()) }
                div.meta { (about(f)) span { (when(f)) } }
                @if !said.reason.is_empty() { p.step { (said.reason) } }
                @if let Some(n) = &said.next_step { p.step { span.label { "Next step: " } (n) } }
                @if !b.links.is_empty() {
                    div.links { @for (href, label) in &b.links { a href=(href) { (label) } } }
                }
            }
        }
    }
}

/// The findings `all`, in their order: the first as a card, the others in
/// a list, four then the rest on demand. Nothing without any.
pub(crate) fn cards(all: &[Finding], beside: impl Fn(&Finding) -> Beside) -> Markup {
    let Some((first, rest)) = all.split_first() else {
        return html! {};
    };
    html! {
        div.focus-grid {
            (lead(first, &beside(first)))
            @if !rest.is_empty() {
                div.card.ranked {
                    ol { @for f in rest.iter().take(ROWS) { (row(f, &beside(f))) } }
                    @if rest.len() > ROWS {
                        details {
                            summary { "Show all " (all.len()) }
                            ol { @for f in rest.iter().skip(ROWS) { (row(f, &beside(f))) } }
                        }
                    }
                }
            }
        }
    }
}

/// Said under the last analysis when no finding is shown: the absence of a
/// finding says nothing about the app.
pub(crate) fn none(analysed: bool) -> Markup {
    html! {
        @if analysed { "No finding is open. That does not say that all is well, only that nobody wrote one." }
        @else { "OpenLens gives the measures and concludes nothing. What you or your agent conclude from them shows here." }
    }
}

/// A finding on `kind` and `subject`, for the tests.
#[cfg(test)]
pub(crate) fn finding(kind: Kind, subject: &str, conclusion: &str) -> Finding {
    let mut f = crate::release_verdict::finding(subject, conclusion, "One in three gives up.");
    f.kind = kind;
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finding_reads_with_its_reason_its_author_and_its_age() {
        let mut f = finding(Kind::Feature, "export", "painful");
        f.latest.said.reason = "<b>One</b> in three".into();
        f.latest.said.next_step = Some("Watch two sessions.".into());
        f.latest.at = (Utc::now() - chrono::Duration::days(40)).to_rfc3339();
        f.changed_since = Some("release v3 came out on 20 Dec 2026".into());
        let many = vec![f.clone(); 7];
        let html = cards(&many, |_| Beside::default()).into_string();
        assert!(html.contains("Feature export: painful"), "{html}");
        assert!(html.contains("&lt;b&gt;One"), "{html}");
        assert!(html.contains("by claude"), "{html}");
        // An old finding is visibly old.
        assert!(html.contains("40 days ago"), "{html}");
        assert!(html.contains("since then, release v3 came out"), "{html}");
        // Never an order OpenLens would give: the author's, or none.
        assert!(!html.contains("priority"), "{html}");
        let (shown, more) = html.split_once("<details").unwrap_or_default();
        assert_eq!(shown.matches(r#"class="row finding""#).count(), 4);
        assert!(more.contains("Show all 7"), "{more}");
        assert_eq!(more.matches(r#"class="row finding""#).count(), 2);
    }
}
