//! Three small drawings of UI v4 (#1302): a value on a line with its range
//! and its goal, one mark per day, one bar per day. Plain SVG made by the
//! server; the numbers and the standing come from the engine.

use maud::{Markup, html};
use openlens_engine::goals::Standing;
use openlens_engine::ranges::Range;

use crate::draw::{Tone, n1, percent, ratio};

/// The goal on a [`range_line`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Goal<'a> {
    /// Its target, on the scale of the value.
    pub target: f64,
    /// More is better: the goal is "at least".
    pub up: bool,
    /// In words: "8% or less".
    pub words: &'a str,
}

/// A value on a line.
#[derive(Clone, Copy)]
pub struct RangeLine<'a> {
    /// The measure: "Churn".
    pub name: &'a str,
    /// Its value now.
    pub value: f64,
    /// Its 95% range, when there is one.
    pub range: Option<Range>,
    /// The goal, when the owner set one.
    pub goal: Option<Goal<'a>>,
    /// Against that goal.
    pub standing: Standing,
    /// The value before, as a hollow dot.
    pub before: Option<f64>,
    /// What somebody expected, as a mark.
    pub expected: Option<f64>,
    /// How a value is written.
    pub show: &'a dyn Fn(f64) -> String,
}

/// The sentence of a range line, with every value it draws.
fn sentence(r: &RangeLine<'_>) -> String {
    let mut out = format!("{}: {} now", r.name, (r.show)(r.value));
    if let Some(g) = r.goal {
        out.push_str(&format!(", goal {}", g.words));
    }
    out.push('.');
    // Without a goal, it stands against what was expected.
    match (r.standing, r.goal.is_some()) {
        (Standing::None, _) => {}
        (Standing::Better, true) => out.push_str(" Better than the goal."),
        (Standing::Better, false) => out.push_str(" Better than expected."),
        (Standing::Close, _) => out.push_str(" Too close to call."),
        (Standing::Worse, true) => out.push_str(" Worse than the goal."),
        (Standing::Worse, false) => out.push_str(" Below what was expected."),
    }
    if let Some(range) = r.range {
        out.push_str(&format!(
            " Between {} and {}.",
            (r.show)(range.low),
            (r.show)(range.high)
        ));
    }
    if let Some(v) = r.before {
        out.push_str(&format!(" Before: {}.", (r.show)(v)));
    }
    if let Some(v) = r.expected {
        out.push_str(&format!(" Expected: {}.", (r.show)(v)));
    }
    out
}

/// A value on its line: the side of the goal a little darker, the 95% range
/// as a thick pale line, a dot on the value and a line on the goal. The
/// scale holds all of them with a margin, whatever their distance.
#[must_use]
pub fn range_line(r: &RangeLine<'_>) -> Markup {
    on_scale(r, None)
}

/// [`range_line`] from zero to `most`: lines under each other on one scale.
#[must_use]
pub fn range_line_to(r: &RangeLine<'_>, most: f64) -> Markup {
    on_scale(r, Some(most))
}

fn on_scale(r: &RangeLine<'_>, most: Option<f64>) -> Markup {
    let all = || {
        [
            Some(r.value),
            r.range.map(|x| x.low),
            r.range.map(|x| x.high),
            r.goal.map(|g| g.target),
            r.before,
            r.expected,
        ]
        .into_iter()
        .flatten()
        .filter(|v| v.is_finite())
    };
    let low = most.map_or_else(|| all().fold(f64::INFINITY, f64::min), |_| 0.0);
    let high = most.unwrap_or_else(|| all().fold(f64::NEG_INFINITY, f64::max));
    let part = |v: f64| {
        if high > low {
            0.08 + 0.84 * ratio(v - low, high - low)
        } else {
            0.5
        }
    };
    let x = |v: f64| percent(part(v));
    html! {
        svg class={ "rline " (Tone::from(r.standing).class()) } width="100%" height="34" role="img" aria-label=(sentence(r)) {
            rect.track x="0" y="11" width="100%" height="12" rx="6" {}
            @if let Some(g) = r.goal {
                @let at = part(g.target);
                // The side where the owner wants to be.
                rect.wanted x=(percent(if g.up { at } else { 0.0 })) y="11" width=(percent(if g.up { 1.0 - at } else { at })) height="12" rx="6" {}
            }
            @if let Some(range) = r.range {
                line.range x1=(x(range.low)) x2=(x(range.high)) y1="17" y2="17" {}
            }
            @if let Some(v) = r.before { circle.before cx=(x(v)) cy="17" r="5" {} }
            circle.value cx=(x(r.value)) cy="17" r="6.5" {}
            @if let Some(v) = r.expected { line.expected x1=(x(v)) x2=(x(v)) y1="6" y2="28" {} }
            @if let Some(g) = r.goal { line.goal x1=(x(g.target)) x2=(x(g.target)) y1="3" y2="31" {} }
        }
    }
}

/// One day of [`day_squares`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DayMark {
    /// Before the first data: a short line.
    NoData,
    /// No visit: a pale mark.
    Away,
    /// A visit: a full mark.
    Came,
}

/// One mark per day. `label` is its sentence: "9 active days of 28". Its
/// width can be stretched: the marks fill it.
#[must_use]
pub fn day_squares(label: &str, days: &[DayMark]) -> Markup {
    let width = days.len().max(1) * 7;
    html! {
        svg.dsquares width=(width) height="16" viewBox={ "0 0 " (width) " 16" } preserveAspectRatio="none" role="img" aria-label=(label) {
            @for (i, d) in days.iter().enumerate() {
                @let x = i * 7;
                @match d {
                    DayMark::NoData => line.none x1=(x + 1) x2=(x + 5) y1="8" y2="8" {},
                    DayMark::Away => rect.away x=(x) y="1" width="6" height="14" rx="2" {},
                    DayMark::Came => rect.came x=(x) y="1" width="6" height="14" rx="2" {},
                }
            }
        }
    }
}

/// One thin bar per day, for a row of a table. A day without data is a
/// short line, a day at zero has no bar. `label` is its sentence.
#[must_use]
pub fn day_bars(label: &str, days: &[Option<f64>], tone: Tone) -> Markup {
    let width = days.len().max(1) * 5;
    let most = days
        .iter()
        .flatten()
        .copied()
        .filter(|v| v.is_finite())
        .fold(0.0, f64::max);
    html! {
        svg class={ "dbars " (tone.class()) } width=(width) height="28" viewBox={ "0 0 " (width) " 28" } role="img" aria-label=(label) {
            line.base x1="0" x2=(width) y1="27.5" y2="27.5" {}
            @for (i, d) in days.iter().enumerate() {
                @match d.filter(|v| v.is_finite()) {
                    None => line.none x1=(i * 5 + 1) x2=(i * 5 + 4) y1="22" y2="22" {},
                    Some(v) => {
                        @if v > 0.0 {
                            // The smallest day is still a mark.
                            @let h = (25.0 * ratio(v, most)).max(2.0);
                            rect x=(i * 5 + 1) y=(n1(27.0 - h)) width="3" height=(n1(h)) rx="1" {}
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(v: f64) -> String {
        format!("{v}")
    }

    fn line(value: f64, target: f64, up: bool) -> RangeLine<'static> {
        RangeLine {
            name: "Churn",
            value,
            range: Some(Range {
                low: value - 1.0,
                high: value + 1.0,
            }),
            goal: Some(Goal {
                target,
                up,
                words: "8 or less",
            }),
            standing: Standing::Close,
            before: None,
            expected: None,
            show: &show,
        }
    }

    /// The number, in percent, of the attribute `name` in the element that
    /// starts with `tag`.
    fn at(html: &str, tag: &str, name: &str) -> f64 {
        let rest = html.split(tag).nth(1).unwrap();
        let value = rest.split(&format!(" {name}=\"")).nth(1).unwrap();
        let value = value.split('"').next().unwrap();
        value.trim_end_matches('%').parse().unwrap()
    }

    #[test]
    fn the_dot_the_range_and_a_far_goal_are_inside_the_track() {
        for target in [1e6, -1e6, 6.0] {
            let html = range_line(&line(6.0, target, false)).into_string();
            let dot = at(&html, r#"class="value""#, "cx");
            let goal = at(&html, r#"class="goal""#, "x1");
            let low = at(&html, r#"class="range""#, "x1");
            let high = at(&html, r#"class="range""#, "x2");
            for v in [dot, goal, low, high] {
                assert!(v > 0.0 && v < 100.0, "{target}: {html}");
            }
            assert!(low <= dot && dot <= high);
            assert_eq!(target > 6.0, goal > dot, "{target}: {html}");
        }
    }

    /// "At least" shades what is above the goal, "at most" what is below.
    #[test]
    fn the_shaded_side_is_the_one_the_owner_wants() {
        let side = |up| {
            let html = range_line(&line(6.0, 8.0, up)).into_string();
            let of = |name| at(&html, r#"class="wanted""#, name);
            (of("x"), of("width"))
        };
        let (below, above) = (side(false), side(true));
        assert!(below.0 == 0.0 && above.0 > 0.0, "{below:?} {above:?}");
        // Neither goes past the end of the track.
        assert!((below.1 - above.0).abs() < 0.2, "{below:?} {above:?}");
        assert!((above.0 + above.1 - 100.0).abs() < 0.2, "{above:?}");
    }

    #[test]
    fn a_range_line_says_every_value_and_works_alone() {
        let mut l = line(6.0, 8.0, false);
        l.before = Some(7.0);
        l.expected = Some(5.0);
        let html = range_line(&l).into_string();
        assert!(html.contains(
            "Churn: 6 now, goal 8 or less. Too close to call. Between 5 and 7. Before: 7. Expected: 5."
        ));
        l = RangeLine {
            range: None,
            goal: None,
            standing: Standing::None,
            before: None,
            expected: None,
            ..l
        };
        let html = range_line(&l).into_string();
        assert!(html.contains("\"Churn: 6 now.\"") && !html.contains("NaN"));
        l.value = f64::NAN;
        assert!(!range_line(&l).into_string().contains("cx=\"NaN"));
    }

    /// On one scale, the same value is at the same place on every line.
    #[test]
    fn lines_on_one_scale_can_be_compared() {
        let dot = |value: f64| {
            at(
                &range_line_to(&line(value, 8.0, false), 30.0).into_string(),
                "<circle",
                "cx",
            )
        };
        assert!(dot(3.0) < dot(12.0) && dot(12.0) < dot(30.0));
        assert!((dot(12.0) * 2.0 - dot(3.0) - dot(21.0)).abs() < 0.1);
    }

    /// Each kind of day has its own shape, not only its own colour.
    #[test]
    fn a_day_before_the_first_data_does_not_look_like_a_day_away() {
        let one = |d| {
            let html = day_squares("x", &[d]).into_string();
            let class = html.split(" class=\"").nth(2).unwrap();
            (html.contains("<line"), class[..4].to_owned())
        };
        let all = [one(DayMark::NoData), one(DayMark::Away), one(DayMark::Came)];
        assert!(all[0].0 && !all[1].0 && all[0] != all[1] && all[1] != all[2]);
        let bars = day_bars("x", &[None, Some(0.0), Some(3.0)], Tone::Worse).into_string();
        assert_eq!(bars.matches(r#"class="none""#).count(), 1);
        assert_eq!(bars.matches("<rect").count(), 1);
    }

    /// 28 days fit in the 310 px of a card at 390 px.
    #[test]
    fn a_month_of_days_fits_a_phone() {
        let squares = day_squares("x", &[DayMark::Came; 28]).into_string();
        assert!(at(&squares, "<svg", "width") <= 310.0);
        let bars = day_bars("x", &[Some(1.0); 28], Tone::Worse).into_string();
        assert!(at(&bars, "<svg", "width") <= 310.0);
    }
}
