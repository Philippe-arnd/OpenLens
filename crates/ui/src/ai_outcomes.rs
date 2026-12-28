//! What becomes of an AI feature's answers (#1101, D-221), on its page:
//! the shares with their ranges, and the newest prompt version and model
//! against the one before. Shown only when the app sends `$ai_outcome`.
//! Numbers only: no word says whether a difference is good.

use maud::{Markup, html};
use openlens_engine::ai_outcomes::{AiFeature, Comparison, Share};

use crate::{compact, icon, th_num};

/// A share as `62%`, or a dash.
fn pct(x: Option<f64>) -> String {
    x.map_or_else(|| "—".to_owned(), |x| format!("{:.0}%", x * 100.0))
}

/// A share's range as `55% to 70%`.
fn range(s: &Share) -> String {
    match (s.low, s.high) {
        (Some(_), Some(_)) => format!("{} to {}", pct(s.low), pct(s.high)),
        _ => "—".to_owned(),
    }
}

/// A difference in points, signed.
fn points(x: Option<f64>) -> String {
    x.map_or_else(|| "—".to_owned(), |x| format!("{:+.0}", x * 100.0))
}

/// What a share is called.
fn name(measure: &str) -> &'static str {
    match measure {
        "accepted" => "Accepted",
        "edited" => "Edited",
        "rejected" => "Rejected",
        "retried" => "Asked again",
        "abandoned" => "Given up",
        _ => "Success followed",
    }
}

/// The card of one AI feature over `days`.
pub(crate) fn card(x: &AiFeature, days: i64) -> Markup {
    let r = &x.rates;
    html! {
        section.card.wide aria-labelledby="ai-h" {
            h2 #ai-h { (icon("spark")) "What becomes of its AI answers" }
            p.muted.small {
                "Last " (days) " days: " (compact(r.answers)) " answer" @if r.answers != 1 { "s" } " with an outcome"
                @if r.only_shown > 0 { ", " (compact(r.only_shown)) " only shown" }
                ". The range is where the share lies 95 times in 100."
            }
            table.plain {
                thead { tr { th { "Outcome" } (th_num("Share")) (th_num("Range")) (th_num("Answers")) } }
                tbody { @for (m, s) in r.all() {
                    tr {
                        th scope="row" { (name(m)) }
                        td.num { (pct(s.share)) }
                        td.num.muted { (range(s)) }
                        td.num { (compact(s.count)) " / " (compact(s.of)) }
                    }
                } }
            }
            @for c in &x.comparisons { (comparison(c)) }
        }
    }
}

/// The newest version against the one before.
fn comparison(c: &Comparison) -> Markup {
    let what = if c.by == "model" {
        "Model"
    } else {
        "Prompt version"
    };
    html! {
        p { (what) " " code { (c.version) } " against " code { (c.before) } ", the one before:" }
        table.plain aria-label={ (what) " comparison" } {
            thead { tr { th { "Outcome" } (th_num("Before")) (th_num("Now")) (th_num("Difference, points")) (th_num("Range")) } }
            tbody { @for x in &c.changes {
                tr {
                    th scope="row" { (name(x.measure)) }
                    td.num { (pct(x.before.share)) " " span.muted { "of " (compact(x.before.of)) } }
                    td.num { (pct(x.now.share)) " " span.muted { "of " (compact(x.now.of)) } }
                    td.num { (points(x.difference)) }
                    td.num.muted { @if x.low.is_some() { (points(x.low)) " to " (points(x.high)) } @else { "—" } }
                }
            } }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openlens_engine::ai_outcomes::{Change, Rates};

    #[test]
    fn a_comparison_shows_both_shares_the_difference_and_its_range() {
        let share = |count, of| Share {
            count,
            of,
            share: Some(count as f64 / of as f64),
            low: Some(0.1),
            high: Some(0.9),
        };
        let x = AiFeature {
            rates: Rates {
                answers: 200,
                accepted: share(120, 200),
                ..Rates::default()
            },
            comparisons: vec![Comparison {
                by: "prompt_version",
                version: "<b>v2".into(),
                before: "v1".into(),
                changes: vec![Change {
                    measure: "accepted",
                    before: share(80, 100),
                    now: share(40, 100),
                    difference: Some(-0.4),
                    low: Some(-0.51),
                    high: Some(-0.27),
                }],
            }],
            ..AiFeature::default()
        };
        let html = card(&x, 30).into_string();
        for part in ["60%", "80%", "40%", "-40", "-51 to -27", "&lt;b&gt;v2"] {
            assert!(html.contains(part), "{part}: {html}");
        }
    }
}
