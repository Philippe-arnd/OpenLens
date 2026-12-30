//! How people use the app over time: its rhythm (#1098), on People ›
//! Retention, and the shape of use (#1105), on People › Audience.

use super::titled;
use crate::bars::{Column, Part, columns};
use crate::draw::Tone;
use crate::rows::{line_title, link_line};
use crate::shapes::{RangeLine, range_line_to};
use crate::*;
use openlens_engine::goals::Standing;
use openlens_engine::ranges::Range;
use openlens_engine::rhythm::{FeatureRhythm, Interval, Rhythm};
use openlens_engine::use_shape::{Group, Shape};

/// "Weekly", or "Not known".
fn word(i: &Interval) -> &'static str {
    use openlens_engine::rhythm::Cadence;
    match i.rhythm {
        Some(Cadence::Daily) => "Daily",
        Some(Cadence::Weekly) => "Weekly",
        Some(Cadence::Monthly) => "Monthly",
        None => "Not known",
    }
}

/// The features whose lines are on the page at once.
const LINES: usize = 12;

/// What the feature map expects, in words, and in days when it names an
/// interval.
fn expected(declared: Option<&str>) -> (&str, Option<f64>) {
    match declared {
        Some("daily") => ("Every day", Some(1.0)),
        Some("weekly") => ("Every week", Some(7.0)),
        Some("monthly") => ("Every month", Some(30.0)),
        Some("occasional") => ("Now and then", None),
        Some(other) => (other, None),
        None => ("Not said", None),
    }
}

/// The features used at another rhythm than the map expects, in a sentence:
/// the first one, which the most people use.
fn differs(features: &[FeatureRhythm]) -> Option<String> {
    let f = features.iter().find(|f| f.differs == Some(true))?;
    let (words, _) = expected(f.declared.as_deref());
    Some(format!(
        "{} is used every {:.1} days, and expected {}.",
        f.name.as_deref().unwrap_or(&f.key),
        f.interval.median_days?,
        words.to_lowercase()
    ))
}

/// The end of the scale that every line shares, in days.
fn longest(features: &[FeatureRhythm]) -> f64 {
    features
        .iter()
        .filter(|f| f.interval.median_days.is_some())
        .flat_map(|f| {
            let i = &f.interval;
            [i.median_days, i.high, expected(f.declared.as_deref()).1]
        })
        .flatten()
        .filter(|d| d.is_finite())
        .fold(1.0, f64::max)
}

/// One feature: the days between two uses on their line, with a mark for
/// what the map expects. Without enough people, a dash and why. `most` is
/// the end of the scale.
fn feature(pid: &str, f: &FeatureRhythm, most: f64) -> Markup {
    let i = &f.interval;
    let name = f.name.as_deref().unwrap_or(&f.key);
    let (words, expected) = expected(f.declared.as_deref());
    let why = i.why.as_deref().unwrap_or("");
    link_line(
        &format!("/p/{pid}/features/{}", url_enc(&f.key)),
        html! {
            (line_title(name, why))
            @match i.median_days {
                Some(days) => {
                    span.rh-n { strong.num { (format!("{days:.1}")) } span.sr-only { " days between two uses" } }
                    span.rh-line { (range_line_to(&RangeLine {
                        name,
                        value: days,
                        range: i.low.zip(i.high).map(|(low, high)| Range { low, high }),
                        goal: None,
                        standing: Standing::None,
                        before: None,
                        expected,
                        show: &|v| format!("{v:.1} days"),
                    }, most)) }
                }
                None => { span.rh-n { "—" } span.rh-line {} }
            }
            span.rh-expected { span.sr-only { "Expected: " } (words) }
            span.rh-people { (compact(i.sample)) (if i.sample == 1 { " person" } else { " people" }) }
        },
    )
}

/// How often people come back, to the app and to each feature.
pub(super) fn rhythm_card(pid: &str, r: &Rhythm) -> Markup {
    let (first, others) = r.features.split_at(r.features.len().min(LINES));
    let most = longest(&r.features);
    let marked = r
        .features
        .iter()
        .any(|f| f.interval.median_days.is_some() && expected(f.declared.as_deref()).1.is_some());
    html! {
        section.card.pad.stack aria-labelledby="rhythm-h" {
            (titled("rhythm-h", "Days between two uses", html! {
                "The middle value, over the people active on " (openlens_engine::rhythm::MIN_ACTIVE_DAYS) " days or more in the last " (r.days) ", of the days between two uses. The pale band is its 95% range. The mark is what the feature map expects. "
                @if r.app.rhythm.is_some() { (r.note) }
            }, html! {
                @if marked {
                    div.legend aria-hidden="true" { span { svg.rline.rh-mark width="8" height="16" { line.expected x1="4" x2="4" y1="0" y2="16" {} } "Expected" } }
                }
            }))
            p {
                "The app: " strong { (word(&r.app)) } "."
                @if r.app.rhythm.is_none() { " " (r.note) }
                @if let Some(line) = differs(&r.features) { " " (line) }
            }
            @if !r.features.is_empty() {
                div.rh-list {
                    div.err-heads aria-hidden="true" {
                        span { "Feature" } span.rh-n { "Days" } span.rh-line {} span.rh-expected { "Expected" } span.rh-people { "Counted" }
                    }
                    @for f in first { (feature(pid, f, most)) }
                    @if !others.is_empty() {
                        details.all-lines {
                            summary { "The " (others.len()) " other features" }
                            @for f in others { (feature(pid, f, most)) }
                        }
                    }
                }
            }
            @if !r.unavailable_days.is_empty() {
                p.muted.small { (r.unavailable_days.len()) " older days are not counted per feature: their events are gone." (uncounted(&r.uncounted_days)) }
            }
        }
    }
}

/// Bars the active-days curve is drawn with, at most: one per day of a
/// week, else one per several days.
const BARS: usize = 7;

/// The curve as (days, people), at most [`BARS`] rows, each of as many
/// days.
fn bars(active_days: &[i64]) -> Vec<(String, i64)> {
    let step = if active_days.len() > BARS {
        active_days.len().div_ceil(BARS - 1)
    } else {
        1
    };
    active_days
        .chunks(step)
        .enumerate()
        .map(|(i, c)| {
            let (from, to) = (i * step + 1, i * step + c.len());
            let label = if from == to {
                from.to_string()
            } else {
                format!("{from} to {to}")
            };
            (label, c.iter().sum())
        })
        .collect()
}

/// The curves of the roles or the features, one row each.
fn group_table(what: &str, groups: &[Group]) -> Markup {
    let half = |g: &Group| -> i64 {
        let from = g.active_days.len().div_ceil(2).saturating_sub(1);
        g.active_days.iter().skip(from).sum()
    };
    html! {
        @if !groups.is_empty() {
            div.scroll { table {
                thead { tr {
                    th scope="col" { (what) }
                    (th_num("Active in it"))
                    (th_num("One day only"))
                    (th_num("Half the days or more"))
                } }
                tbody { @for g in groups {
                    tr {
                        th scope="row" { (g.key) }
                        td.num { (compact(g.people)) }
                        td.num { (compact(g.active_days.first().copied().unwrap_or(0))) }
                        td.num { (compact(half(g))) }
                    }
                } }
            } }
        }
    }
}

/// How many people came on how many days of the period, in one sentence and
/// as bars, with the same per role and per feature folded under it.
pub(super) fn curve(s: &Shape) -> Markup {
    let texts: Vec<(String, i64, String)> = bars(&s.active_days)
        .into_iter()
        .map(|(days, n)| (days, n, compact(n)))
        .collect();
    let drawn: Vec<Column<'_>> = texts
        .iter()
        .map(|(days, n, text)| Column {
            label: days,
            value: text,
            up: vec![Part {
                name: "people",
                value: *n as f64,
                text: text.clone(),
                tone: Tone::Use,
            }],
            down: Vec::new(),
        })
        .collect();
    html! {
        // The first sentence is the growth, which has its own drawing.
        @if let Some(line) = s.sentences.get(1) { p { (line) } }
        (columns("People by number of active days", &drawn))
        @if !(s.roles.is_empty() && s.features.is_empty()) {
            details.table-view {
                summary { "By role and feature" }
                (group_table("Role", &s.roles))
                (group_table("Feature", &s.features))
                @if !s.unavailable_days.is_empty() {
                    p.muted.small { (s.unavailable_days.len()) " older days are not counted per feature: their events are gone." }
                }
            }
        }
        @for n in &s.notes { p.muted.small { (n) } }
    }
}

/// The days that count for nobody, when there are some.
pub(super) fn not_counted(s: &Shape) -> Markup {
    html! {
        @if !s.uncounted_days.is_empty() { p.muted.small { (uncounted(&s.uncounted_days).trim_start()) } }
    }
}

/// What to know when some days count for nobody.
fn uncounted(days: &[String]) -> String {
    if days.is_empty() {
        return String::new();
    }
    let n = days.len();
    format!(
        " {n} older {} not counted at all: an old version of OpenLens did not keep when people were active.",
        if n == 1 { "day is" } else { "days are" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bars_keep_everyone_and_stay_few() {
        for n in [7_usize, 28, 84] {
            let days: Vec<i64> = (0..n).map(|d| d as i64).collect();
            let b = bars(&days);
            assert!(b.len() <= BARS);
            assert_eq!(b.iter().map(|x| x.1).sum::<i64>(), days.iter().sum::<i64>());
        }
        assert_eq!(bars(&[1; 7])[0].0, "1");
        assert_eq!(bars(&[1; 28])[0].0, "1 to 5");
    }
}
