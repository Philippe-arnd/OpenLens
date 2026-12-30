//! The other drawings of UI v4 (#1308), as plain SVG made by the server:
//! columns above and below zero, bars from a start to an end, a value
//! against another, a path, and a value against its limit.
//!
//! They receive numbers and texts and compute only places on the drawing.
//! Each one has a sentence for a screen reader, and its values are written,
//! so nothing is said by a colour alone.

use maud::{Markup, html};

use crate::draw::{Tone, n1, percent, ratio, thin_bar};
use crate::icon;

/// One part of a column.
#[derive(Debug, Clone, PartialEq)]
pub struct Part<'a> {
    /// What it counts: "New".
    pub name: &'a str,
    /// How much, zero or more, above zero or below it.
    pub value: f64,
    /// Its value as written.
    pub text: String,
    /// Its colour.
    pub tone: Tone,
}

/// One column of [`columns`].
#[derive(Debug, Clone, PartialEq)]
pub struct Column<'a> {
    /// Its name on the axis: "12 Oct".
    pub label: &'a str,
    /// The value written on top; may be empty.
    pub value: &'a str,
    /// The parts above zero, from zero up.
    pub up: Vec<Part<'a>>,
    /// The parts below zero, from zero down.
    pub down: Vec<Part<'a>>,
}

/// The drawing of [`columns`] and [`steps`], in pixels: its height, where
/// the values may start and where the bars end.
const HEIGHT: f64 = 240.0;
const TOP: f64 = 24.0;
const BOTTOM: f64 = 214.0;

/// The places on the drawing for `n` bars, and those left free before the
/// first one: a few bars stay in the middle and are not giant.
fn places(n: usize) -> (f64, f64) {
    let all = n.max(5) as f64;
    (all, (all - n as f64) / 2.0)
}

/// Whether the text of column `i` of `n` is written: all of them when they
/// are few, else about six.
fn labelled(i: usize, n: usize) -> bool {
    i.is_multiple_of(n.div_ceil(6).max(1))
}

/// The label of a column on the axis: "Dec, so far" is "Dec" there, or it
/// would leave the drawing. The table has it whole.
fn on_axis(label: &str) -> &str {
    label.split(", ").next().unwrap_or(label)
}

/// A value that can be drawn.
fn finite(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

/// How much the parts of one side add up to.
fn total(parts: &[Part<'_>]) -> f64 {
    parts.iter().map(|p| finite(p.value).max(0.0)).sum()
}

/// Columns that stack above and below zero, on one scale. `label` is the
/// sentence of the drawing: what it shows, from what to what. The values of
/// every part are in the table under it.
#[must_use]
pub fn columns(label: &str, columns: &[Column<'_>]) -> Markup {
    let up = columns.iter().map(|c| total(&c.up)).fold(0.0, f64::max);
    let down = columns.iter().map(|c| total(&c.down)).fold(0.0, f64::max);
    let n = columns.len();
    if n == 0 {
        return html! { p.muted { "Nothing to draw yet." } };
    }
    let zero = if up + down > 0.0 {
        TOP + (BOTTOM - TOP) * ratio(up, up + down)
    } else {
        BOTTOM
    };
    let height = |v: f64| (BOTTOM - TOP) * ratio(finite(v).max(0.0), up + down);
    let (places, free) = places(n);
    let width = 1.0 / places;
    // The parts of a column: where each starts and how tall it is.
    let stack = |parts: &[Part<'_>], above: bool| -> Vec<(f64, f64, Tone)> {
        let mut edge = zero;
        let mut out = Vec::new();
        for p in parts.iter().filter(|p| finite(p.value) > 0.0) {
            let h = height(p.value);
            let y = if above { edge - h } else { edge };
            edge = if above { y } else { edge + h };
            // A hairline between two parts, never more than the part.
            let gap = (h / 2.0).min(1.0);
            out.push((if above { y } else { y + gap }, h - gap, p.tone));
        }
        out
    };
    html! {
        svg.colbars width="100%" height=(HEIGHT) role="img" aria-label=(label) {
            line.zero x1="0" x2="100%" y1=(n1(zero)) y2=(n1(zero)) {}
            @for (i, c) in columns.iter().enumerate() {
                @let x = (i as f64 + free) * width;
                @let mid = percent(x + width / 2.0);
                @for (y, h, tone) in stack(&c.up, true).into_iter().chain(stack(&c.down, false)) {
                    rect class=(tone.class()) x=(percent(x + width * 0.15)) width=(percent(width * 0.7)) y=(n1(y)) height=(n1(h)) rx="3" {}
                }
                @if !c.value.is_empty() && (n <= 8 || i == 0 || i + 1 == n) {
                    text.v.mid[n > 6 && i > 0 && i + 1 < n] x=(mid) y=(n1(zero - height(total(&c.up)) - 7.0)) text-anchor="middle" { (c.value) }
                }
                @if labelled(i, n) {
                    text.ax x=(mid) y=(HEIGHT - 6.0) text-anchor="middle" { (on_axis(c.label)) }
                }
            }
        }
        (columns_table(columns))
    }
}

/// The numbers of [`columns`], for a screen reader and for who wants them.
fn columns_table(columns: &[Column<'_>]) -> Markup {
    html! {
        details.as-table {
            summary.small.muted { "Show as a table" }
            ul {
                @for c in columns {
                    li {
                        strong { (c.label) }
                        @if !c.value.is_empty() { ": " (c.value) }
                        // One part that is the whole is said once.
                        @for p in c.up.iter().chain(&c.down).filter(|p| c.up.len() + c.down.len() > 1 || p.text != c.value) { ", " (p.name) " " (p.text) }
                    }
                }
            }
        }
    }
}

/// One bar of [`steps`].
#[derive(Debug, Clone, PartialEq)]
pub struct Step<'a> {
    /// Its name on the axis: "New".
    pub name: &'a str,
    /// Where it starts; none for a whole amount, drawn from the bottom. The
    /// scale fits the steps, so the length of a whole is not its amount.
    pub start: Option<f64>,
    /// Where it ends.
    pub end: f64,
    /// Its value as written: "+640".
    pub text: &'a str,
    /// Its colour.
    pub tone: Tone,
}

/// Bars that go from a start to an end, step by step, each joined to the
/// next by a dotted line. `label` is the sentence of the drawing, with every
/// value.
#[must_use]
pub fn steps(label: &str, steps: &[Step<'_>]) -> Markup {
    let n = steps.len();
    if n == 0 {
        return html! { p.muted { "Nothing to draw yet." } };
    }
    let ends = || {
        steps
            .iter()
            .flat_map(|s| [s.start.unwrap_or(s.end), s.end])
            .map(finite)
    };
    let low = ends().fold(f64::INFINITY, f64::min);
    let high = ends().fold(f64::NEG_INFINITY, f64::max);
    // The lowest end stays clear of the bottom, so a whole always has a
    // length.
    let floor = BOTTOM - 40.0;
    let y = |v: f64| {
        if high > low {
            floor - (floor - TOP) * ratio(finite(v) - low, high - low)
        } else {
            (TOP + floor) / 2.0
        }
    };
    let (places, free) = places(n);
    let width = 1.0 / places;
    html! {
        svg.colbars width="100%" height=(HEIGHT) role="img" aria-label=(label) {
            line.zero x1="0" x2="100%" y1=(BOTTOM) y2=(BOTTOM) {}
            @for (i, s) in steps.iter().enumerate() {
                @let x = (i as f64 + free) * width;
                @let mid = percent(x + width / 2.0);
                @let (a, b) = (s.start.map_or(BOTTOM, y), y(s.end));
                @let top = a.min(b);
                rect class=(s.tone.class()) x=(percent(x + width * 0.14)) width=(percent(width * 0.72)) y=(n1(top)) height=(n1((a - b).abs().max(2.0))) rx="3" {}
                @if i + 1 < n {
                    line.join x1=(percent(x + width * 0.86)) x2=(percent(x + width * 1.14)) y1=(n1(b)) y2=(n1(b)) {}
                }
                text.v x=(mid) y=(n1(top - 7.0)) text-anchor="middle" { (s.text) }
                text.ax x=(mid) y=(HEIGHT - 6.0) text-anchor="middle" { (s.name) }
            }
        }
    }
}

/// One line of [`pairs`]: the same thing in two groups.
#[derive(Debug, Clone, PartialEq)]
pub struct Pair<'a> {
    /// What is compared: "Last seen on Reports".
    pub name: &'a str,
    /// In the first group.
    pub value: f64,
    /// Its value as written.
    pub text: &'a str,
    /// In the second group.
    pub against: f64,
    /// Its value as written.
    pub against_text: &'a str,
    /// A line under it: the 95% range of the difference, or that it is too
    /// close to call. May be empty.
    pub note: &'a str,
    /// The colour of the first group; [`Tone::Quiet`] when the difference
    /// is not clear.
    pub tone: Tone,
}

/// Which dot is which in [`pairs`], beside the title of the card. `tone` is
/// the colour of the first group.
#[must_use]
pub fn pairs_legend(first: &str, second: &str, tone: Tone) -> Markup {
    html! {
        div class={ "legend cmp " (tone.class()) } aria-hidden="true" {
            span { svg width="12" height="12" { circle.full cx="6" cy="6" r="5" {} } (first) }
            span { svg width="12" height="12" { circle.hollow cx="6" cy="6" r="4.5" {} } (second) }
        }
    }
}

/// Values against others, on one scale: a full dot for the first group
/// (`first`: "Left"), a hollow one for the second (`second`: "Stayed"), and
/// a pale band between the two.
#[must_use]
pub fn pairs(first: &str, second: &str, pairs: &[Pair<'_>]) -> Markup {
    let most = pairs
        .iter()
        .flat_map(|p| [finite(p.value), finite(p.against)])
        .fold(0.0, f64::max);
    // The dots stay whole at both ends.
    let x = |v: f64| percent(0.02 + 0.96 * ratio(finite(v), most));
    html! {
        div.cmp {
            @for p in pairs {
                div class={ "cmp-row " (p.tone.class()) } {
                    div.cmp-top {
                        span.name { (p.name) }
                        span { strong.num { (p.text) } span.muted.small { " against " (p.against_text) } }
                    }
                    svg width="100%" height="24" role="img" aria-label={ (p.name) ": " (first) " " (p.text) ", " (second) " " (p.against_text) } {
                        line.track x1="0" x2="100%" y1="12" y2="12" {}
                        line.band x1=(x(p.value.min(p.against))) x2=(x(p.value.max(p.against))) y1="12" y2="12" {}
                        circle.hollow cx=(x(p.against)) cy="12" r="5" {}
                        circle.full cx=(x(p.value)) cy="12" r="6" {}
                    }
                    @if !p.note.is_empty() { p.muted.small { (p.note) } }
                }
            }
        }
    }
}

/// One line of [`paths`].
#[derive(Debug, Clone, PartialEq)]
pub struct Path<'a> {
    /// The steps, in order.
    pub steps: Vec<&'a str>,
    /// How many took it.
    pub count: f64,
    /// The same as written.
    pub text: &'a str,
}

/// Paths as names with arrows, a number and a bar, on one scale.
#[must_use]
pub fn paths(paths: &[Path<'_>]) -> Markup {
    let most = paths.iter().map(|p| finite(p.count)).fold(0.0, f64::max);
    html! {
        ol.paths-list {
            @for p in paths {
                li {
                    span.steps-of {
                        @for (i, s) in p.steps.iter().enumerate() {
                            @if i > 0 { " " (icon("right")) span.sr-only { "then " } }
                            span { (s) }
                        }
                    }
                    span.sr-only { ": " }
                    strong.num { (p.text) }
                    (thin_bar(ratio(finite(p.count), most), Tone::Use))
                }
            }
        }
    }
}

/// A value and the mark of its limit, both inside the bar however far apart
/// they are. The sentence for a screen reader: "Failed payments: 7 now, the
/// limit is 3".
#[must_use]
pub fn limit_bar(
    name: &str,
    (value, text): (f64, &str),
    (limit, limit_text): (f64, &str),
    tone: Tone,
) -> Markup {
    let (value, limit) = (finite(value).max(0.0), finite(limit).max(0.0));
    // The limit is at the middle at most, and the longest bar stops short
    // of the end, so that both are read.
    let most = (limit * 2.0).max(value * 1.2);
    let mark = percent(ratio(limit, most));
    html! {
        svg class={ "limit-bar " (tone.class()) } width="100%" height="28" role="img" aria-label={ (name) ": " (text) " now, the limit is " (limit_text) } {
            rect.track y="10" width="100%" height="8" rx="4" {}
            rect.on y="10" width=(percent(ratio(value, most))) height="8" rx="4" {}
            line.mark x1=(mark) x2=(mark) y1="3" y2="25" {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(name: &str, value: f64) -> Part<'_> {
        Part {
            name,
            value,
            text: finite(value).to_string(),
            tone: Tone::Use,
        }
    }

    fn column(up: &[f64], down: &[f64]) -> Column<'static> {
        Column {
            label: "12 Oct",
            value: "x",
            up: up.iter().map(|v| part("Up", *v)).collect(),
            down: down.iter().map(|v| part("Down", *v)).collect(),
        }
    }

    /// Every number of the attribute `name`, a percentage or not.
    fn numbers(html: &str, name: &str) -> Vec<f64> {
        html.split(&format!(" {name}=\""))
            .skip(1)
            .filter_map(|r| r.split('"').next()?.trim_end_matches('%').parse().ok())
            .collect()
    }

    fn valid(html: &str) {
        for bad in ["NaN", "inf", "=\"-"] {
            assert!(!html.contains(bad), "{bad}: {html}");
        }
        for name in ["y", "height", "x", "width", "cx", "x1", "x2"] {
            assert!(numbers(html, name).iter().all(|v| *v <= HEIGHT), "{name}");
        }
    }

    #[test]
    fn columns_draw_any_numbers() {
        for all in [
            vec![],
            vec![column(&[3.0], &[])],
            vec![column(&[2.0], &[2.0]), column(&[2.0], &[2.0])],
            vec![column(&[], &[1.0]), column(&[], &[4.0])],
            vec![column(&[0.0], &[0.0])],
            vec![column(&[f64::NAN, f64::INFINITY], &[-2.0])],
        ] {
            valid(&columns("People by week", &all).into_string());
        }
    }

    /// What is above zero is drawn above it, and what is below, below.
    #[test]
    fn the_parts_are_on_their_side_of_zero() {
        let html = columns("People", &[column(&[5.0, 2.0], &[3.0])]).into_string();
        let zero = numbers(&html, "y1")[0];
        let rects: Vec<(f64, f64)> = html
            .split("<rect")
            .skip(1)
            .map(|r| (numbers(r, "y")[0], numbers(r, "height")[0]))
            .collect();
        assert_eq!(rects.len(), 3);
        assert!(rects[0].0 + rects[0].1 <= zero + 0.2 && rects[1].0 < rects[0].0);
        assert!(rects[2].0 >= zero);
        assert!(rects[0].1 > rects[2].1 && rects[2].1 > rects[1].1);
        assert!(html.contains("Up 5") && html.contains("Down 3"));
    }

    #[test]
    fn steps_draw_any_numbers() {
        let step = |start, end| Step {
            name: "New",
            start,
            end,
            text: "+1",
            tone: Tone::Better,
        };
        for all in [
            vec![],
            vec![step(None, 5.0)],
            vec![step(Some(5.0), 5.0), step(Some(5.0), 5.0)],
            vec![step(Some(-1.0), -5.0), step(None, -5.0)],
            vec![step(Some(f64::NAN), 2.0)],
        ] {
            valid(&steps("From 1 to 2", &all).into_string());
        }
        // A step starts where the one before ended.
        let html = steps("x", &[step(None, 10.0), step(Some(10.0), 14.0)]).into_string();
        let (y, h) = (numbers(&html, "y"), numbers(&html, "height"));
        // The first height is the drawing's own; texts have a y too.
        let (whole, next) = (y[0], y[3]);
        assert!(next < whole && (next + h[2] - whole).abs() < 0.2, "{html}");
    }

    #[test]
    fn the_two_values_of_a_pair_are_in_their_order() {
        let pair = |value, against| Pair {
            name: "Last seen on Reports",
            value,
            text: "44%",
            against,
            against_text: "14%",
            note: "",
            tone: Tone::Lost,
        };
        for (value, against) in [(0.44, 0.14), (0.0, 0.0), (1.0, 1.0), (0.1, f64::NAN)] {
            valid(&pairs("Left", "Stayed", &[pair(value, against)]).into_string());
        }
        let html = pairs("Left", "Stayed", &[pair(0.44, 0.14)]).into_string();
        let cx = numbers(&html, "cx");
        // The second group, then the first.
        assert!(cx[0] < cx[1], "{cx:?}");
        assert!(html.contains("Last seen on Reports: Left 44%, Stayed 14%"));
        let legend = pairs_legend("Left", "Stayed", Tone::Lost).into_string();
        assert!(legend.contains("tone-lost") && legend.find("Left") < legend.find("Stayed"));
    }

    /// The value and its limit are both inside, also far past the limit.
    #[test]
    fn a_value_and_its_limit_are_both_inside_the_bar() {
        for (value, limit) in [
            (0.0, 5.0),
            (7.0, 3.0),
            (1e6, 1.0),
            (0.0, 0.0),
            (3.0, 0.0),
            (f64::NAN, 2.0),
        ] {
            let html = limit_bar("Errors", (value, "7"), (limit, "3"), Tone::Worse).into_string();
            valid(&html);
            let (on, mark) = (numbers(&html, "width")[2], numbers(&html, "x1")[0]);
            assert!(on < 100.0 && mark < 100.0, "{value} of {limit}: {html}");
            if value > limit {
                assert!(on > mark, "{html}");
            }
            assert!(html.contains("7 now, the limit is 3"));
        }
    }

    #[test]
    fn a_path_reads_in_its_order() {
        let html = paths(&[
            Path {
                steps: vec!["Search", "Checkout"],
                count: 52.0,
                text: "52",
            },
            Path {
                steps: vec!["Dashboard"],
                count: 0.0,
                text: "0",
            },
        ])
        .into_string();
        valid(&html);
        assert!(html.find("Search") < html.find("then ") && html.contains("Checkout"));
    }
}
