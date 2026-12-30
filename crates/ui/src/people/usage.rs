//! How people use the app over time: its rhythm (#1098), on People ›
//! Retention, and the shape of use (#1105), on People › Audience.

use super::{card, share_rows};
use crate::*;
use openlens_engine::rhythm::{Interval, Rhythm};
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

/// "7.0 days (6.0 to 8.1)", or a dash.
fn days(i: &Interval) -> String {
    match (i.median_days, i.low, i.high) {
        (Some(m), Some(low), Some(high)) => format!("{m:.1} days ({low:.1} to {high:.1})"),
        _ => "—".to_owned(),
    }
}

/// How often people come back, to the app and to each feature.
pub(super) fn rhythm_card(r: &Rhythm) -> Markup {
    card(
        "rhythm-h",
        "How often they come back",
        html! { span.muted.small { "Last " (r.days) " days" } },
        html! {
            p { strong { (word(&r.app)) } ". " (r.note) }
            @if !r.features.is_empty() {
                div.scroll { table {
                    thead { tr {
                        th scope="col" { "Feature" }
                        th scope="col" { "Rhythm" }
                        th scope="col" { "Expected use" }
                        (th_num("Days between uses"))
                        (th_num("People counted"))
                    } }
                    tbody { @for f in &r.features {
                        tr {
                            th scope="row" { (f.name.as_deref().unwrap_or(&f.key)) }
                            td title=[f.interval.why.as_deref()] { (word(&f.interval)) }
                            td {
                                (f.declared.as_deref().unwrap_or("—"))
                                @if f.differs == Some(true) { " " span.tag { "differs" } }
                            }
                            td.num { (days(&f.interval)) }
                            td.num { (compact(f.interval.sample)) span.muted { " of " (compact(f.interval.used_by)) } }
                        }
                    } }
                } }
            }
            p.muted.small { "The middle value, over the people active on " (openlens_engine::rhythm::MIN_ACTIVE_DAYS) " days or more, of the days between two uses, with its 95% range." }
            @if !r.unavailable_days.is_empty() {
                p.muted.small { (r.unavailable_days.len()) " older days are not counted per feature: their events are gone." (uncounted(&r.uncounted_days)) }
            }
        },
    )
}

/// Bars the active-days curve is drawn with, at most: one per day of a
/// week, else one per several days.
const BARS: usize = 7;

/// The curve as (label, people), at most [`BARS`] rows, each of as many
/// days.
fn bars(active_days: &[i64]) -> Vec<(String, i64)> {
    let step = active_days.len().div_ceil(BARS).max(1);
    active_days
        .chunks(step)
        .enumerate()
        .map(|(i, c)| {
            let (from, to) = (i * step + 1, i * step + c.len());
            let label = match (from, to) {
                (1, 1) => "1 day".to_owned(),
                (a, b) if a == b => format!("{a} days"),
                (a, b) => format!("{a} to {b} days"),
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
    html! {
        // The first sentence is the growth, which has its own drawing.
        @if let Some(line) = s.sentences.get(1) { p { (line) } }
        (share_rows(&bars(&s.active_days), s.people as f64))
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
        assert_eq!(bars(&[1; 7])[0].0, "1 day");
        assert_eq!(bars(&[1; 28])[0].0, "1 to 4 days");
    }
}
