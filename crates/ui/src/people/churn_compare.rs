//! What differs between the people who left and those who stayed, on People ›
//! Churn (#1352): the four least likely by chance as pairs, then every
//! comparison with its two sizes, the difference and its range. Nothing is
//! called a reason (D-217).

use openlens_engine::ChurnReport;
use openlens_engine::candidates::{Candidate, Group};

use super::churn::{being_counted, counted_to, disclose};
use super::titled;
use crate::bars::{Pair, pairs, pairs_legend};
use crate::draw::Tone;
use crate::*;

const TITLE: &str = "What differs from those who stayed";

/// Comparisons drawn at once.
const DRAWN: usize = 4;

/// A difference in points, signed.
fn signed(x: f64) -> String {
    let p = (x * 100.0).round() as i64;
    if p < 0 {
        format!("−{}", -p)
    } else {
        format!("+{p}")
    }
}

/// The difference `d` of two shares in points, with its range.
fn points(c: &Candidate) -> Markup {
    html! {
        strong { (c.difference.map_or_else(|| "—".to_owned(), |d| format!("{} pts", signed(d)))) }
        @if let Some((lo, hi)) = c.interval {
            " " span.muted.small { (signed(lo)) " to " (signed(hi)) }
        }
    }
}

/// The interval of a difference leaves out zero.
fn clear(c: &Candidate) -> bool {
    c.interval.is_some_and(|(lo, hi)| lo > 0.0 || hi < 0.0)
}

/// Those that set the people who left against those who stayed: where they
/// were last seen, and what they met on their last day. The others compare
/// how many left among two groups, and are in the table.
fn left_and_stayed(c: &Candidate) -> bool {
    matches!(c.kind, "place" | "friction")
}

/// "Last seen on billing", "Errors on their last day".
fn name(c: &Candidate) -> String {
    match (c.kind, c.subject.as_str()) {
        ("place", "(none)") => "Last seen outside the features".to_owned(),
        ("place", place) => format!("Last seen on {place}"),
        (_, what) => format!("{what} on their last day"),
    }
}

/// The card: four pairs, or why there is none.
pub(super) fn compare(f: &Filters, c: &ChurnReport) -> Markup {
    if let Some(now) = c.counting {
        return being_counted("diff-h", TITLE, now, &f.tz);
    }
    let some = c.comparisons.iter().any(left_and_stayed);
    html! {
        section.card.pad.stack aria-labelledby="diff-h" {
            (titled("diff-h", TITLE, html! {
                "Differences, not causes: watch a session that ended there to check. In colour when the 95% range of the difference leaves out zero. "
                (c.compared) " were compared, and the more comparisons, the more of them look large by chance. "
                (counted_to(c))
            }, html! { @if some { (pairs_legend("Left", "Stayed", Tone::Lost)) } }))
            @if c.comparisons.is_empty() {
                p.muted { "Nothing to compare yet: it needs users who left and users who stayed." }
            } @else {
                (drawn(c))
            }
        }
    }
}

/// Every comparison and the last places, folded.
pub(super) fn folded(pid: &str, f: &Filters, c: &ChurnReport) -> Markup {
    if let Some(now) = c.counting {
        return being_counted("lp-h", "The last thing they did", now, &f.tz);
    }
    html! {
        @if !c.comparisons.is_empty() {
            (disclose("All comparisons", &format!("{} of {} compared", c.comparisons.len(), c.compared), every(c)))
        }
        (last_place(pid, f, c))
    }
}

/// The four least likely by chance.
fn drawn(c: &ChurnReport) -> Markup {
    let first: Vec<&Candidate> = c
        .comparisons
        .iter()
        .filter(|x| left_and_stayed(x))
        .take(DRAWN)
        .collect();
    let texts: Vec<[String; 4]> = first
        .iter()
        .map(|x| {
            let note = match x.interval {
                Some((lo, hi)) if clear(x) => {
                    format!("{} to {} points", signed(lo), signed(hi))
                }
                _ => "Too close to call".to_owned(),
            };
            [name(x), pct(x.a.value), pct(x.b.value), note]
        })
        .collect();
    let all: Vec<Pair<'_>> = first
        .iter()
        .zip(&texts)
        .map(|(x, [name, left, stayed, note])| Pair {
            name,
            value: x.a.value,
            text: left,
            against: x.b.value,
            against_text: stayed,
            note,
            tone: if clear(x) { Tone::Lost } else { Tone::Quiet },
        })
        .collect();
    html! {
        @if all.is_empty() { p.muted { "Their last day has nothing to compare: see all comparisons." } }
        @else { (pairs("Left", "Stayed", &all)) }
    }
}

/// Every comparison, as a table.
fn every(c: &ChurnReport) -> Markup {
    let side = |g: &Group| {
        html! { (pct(g.value)) " " span.muted.small { "of " (compact(g.n)) ", " (g.who) } }
    };
    html! {
        div.scroll { table.plain {
            thead { tr {
                th scope="col" { "About" } th scope="col" { "Measure" } th scope="col" { "These users" }
                th scope="col" { "Against" } (th_num("Difference"))
            } }
            tbody { @for x in &c.comparisons {
                tr {
                    th scope="row" { span.mono { (x.subject) } }
                    td { (x.measure) }
                    td { (side(&x.a)) }
                    td { (side(&x.b)) }
                    td.num { (points(x)) }
                }
            } }
        } }
        p.muted.small { "The least likely by chance first. The range is where the difference likely is (95%): a range that holds 0 may be chance." }
    }
}

/// Where the people who left were last active, with a session to watch.
fn last_place(pid: &str, f: &Filters, c: &ChurnReport) -> Markup {
    if c.last_place.is_empty() {
        return html! {};
    }
    disclose(
        "The last thing they did",
        "where they were last active, with a session to watch",
        html! {
            div.scroll { table.plain {
                thead { tr {
                    th scope="col" { "Feature or page" }
                    (th_num("Churned users")) (th_num("Share")) (th_num("Users who stayed"))
                    th scope="col" { span.sr-only { "Replay" } }
                } }
                tbody { @for (place, n, share, base) in &c.last_place {
                    tr {
                        th scope="row" { span.mono { (place) } }
                        td.num { (compact(*n)) }
                        td.num { strong { (pct(*share)) } }
                        td.num { (pct(*base)) }
                        td { @if place != "(none)" && !shared() { a href=(crate::explore::filtered_href(pid, "/watch", f, &[("churned_at", place.as_str())])) { "Watch one" } } }
                    }
                } }
            } }
            p.muted.small { "Where churned users were last active, against where users who stayed were last seen. Watch one opens a session that churned there. " (counted_to(c)) }
        },
    )
}
