//! What each feature costs and gives, as a drawing (#1361): across, the
//! share of the people who use it; up, the files its releases changed. One
//! dot per feature, with its name where it has room.
//!
//! The server does not know how wide the drawing is shown: a place across is
//! a share of the width, a letter is a length in pixels. So a name is drawn
//! only where it meets no other at any width of its range, one range for a
//! phone and one for a larger screen. Every name and number is in the list
//! under the drawing.

use std::ops::RangeInclusive;

use maud::{Markup, html};

use crate::draw::{n1, percent, ratio};
use crate::pct;

/// One feature of the drawing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Dot<'a> {
    /// Its name.
    pub name: &'a str,
    /// The share of people who used it, from 0 to 1.
    pub share: f64,
    /// The files changed in it.
    pub files: i64,
}

/// The drawing, in pixels: its height, and the places of the highest value
/// and of zero.
const HEIGHT: f64 = 308.0;
const TOP: f64 = 28.0;
const FLOOR: f64 = 262.0;
/// The radius of a dot, with its outline.
const DOT: f64 = 7.0;
/// The widths a phone and a larger screen may give the drawing.
const NARROW: RangeInclusive<f64> = 220.0..=600.0;
const WIDE: RangeInclusive<f64> = 480.0..=1500.0;
/// The most letters of a name.
const LETTERS: usize = 24;

/// Where something lies: across, from `at` (a share of the width) plus the
/// pixels `left` to `at` plus `right`; down, in pixels.
#[derive(Debug, Clone, Copy)]
struct Place {
    at: f64,
    left: f64,
    right: f64,
    top: f64,
    foot: f64,
}

impl Place {
    /// Whether the two meet at one of the `widths`. Their distance is a
    /// straight line of the width, so both ends of the range tell.
    fn meets(&self, other: &Self, widths: &RangeInclusive<f64>) -> bool {
        let apart = self.at - other.at;
        let (a, b) = (apart * widths.start(), apart * widths.end());
        a.min(b) < other.right - self.left
            && a.max(b) > other.left - self.right
            && self.top < other.foot
            && other.top < self.foot
    }

    /// Whether it stays inside the drawing at every one of the `widths`.
    fn inside(&self, widths: &RangeInclusive<f64>) -> bool {
        let w = widths.start();
        self.at * w + self.left >= 0.0 && self.at * w + self.right <= *w && self.top >= 0.0
    }
}

/// The side of a dot its name is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Right,
    Left,
}

/// A name as drawn: cut when it is long.
fn short(name: &str) -> String {
    if name.chars().count() > LETTERS {
        let cut: String = name.chars().take(LETTERS - 1).collect();
        format!("{}…", cut.trim_end())
    } else {
        name.to_owned()
    }
}

/// The most room a name takes, in pixels.
fn room(name: &str) -> f64 {
    let letter = |c: char| if c.is_ascii() { 7.8 } else { 13.0 };
    short(name).chars().map(letter).sum()
}

/// The highest value of an axis and the step between two of its lines: the
/// first of `steps`, or ten, a hundred… times one, that makes five lines at
/// most.
fn axis(max: f64, steps: &[f64]) -> (f64, f64) {
    let max = if max.is_finite() { max.max(0.0) } else { 0.0 };
    let mut size = 1.0;
    loop {
        if let Some(step) = steps.iter().map(|s| s * size).find(|s| max <= s * 5.0) {
            return ((max / step).ceil().max(1.0) * step, step);
        }
        size *= 10.0;
    }
}

/// The place across of `share`, as a share of the width: a little room is
/// left at both ends, so that no dot is on the edge.
fn across(share: f64, most: f64) -> f64 {
    0.03 + 0.92 * ratio(share, most)
}

/// The side of each name that has room at every one of the `widths`, the
/// farthest dots first: these are the ones to look at.
fn sides(dots: &[(f64, f64, &str)], widths: &RangeInclusive<f64>) -> Vec<Option<Side>> {
    let mut taken: Vec<Place> = dots
        .iter()
        .map(|(at, y, _)| Place {
            at: *at,
            left: -DOT,
            right: DOT,
            top: y - DOT,
            foot: y + DOT,
        })
        .collect();
    let mut order: Vec<usize> = (0..dots.len()).collect();
    let far = |i: &usize| {
        dots.get(*i)
            .map_or(0.0, |(at, y, _)| at.max(1.0 - y / FLOOR))
    };
    order.sort_by(|a, b| far(b).total_cmp(&far(a)));
    let mut out = vec![None; dots.len()];
    for i in order {
        let Some((at, y, name)) = dots.get(i) else {
            continue;
        };
        let w = room(name);
        for side in [Side::Right, Side::Left] {
            let (left, right) = match side {
                Side::Right => (DOT + 3.0, DOT + 3.0 + w),
                Side::Left => (-DOT - 3.0 - w, -DOT - 3.0),
            };
            let place = Place {
                at: *at,
                left,
                right,
                top: y - 9.0,
                foot: y + 9.0,
            };
            if place.inside(widths) && !taken.iter().any(|t| t.meets(&place, widths)) {
                taken.push(place);
                if let Some(o) = out.get_mut(i) {
                    *o = Some(side);
                }
                break;
            }
        }
    }
    out
}

/// "14 changes".
pub(crate) fn changes_words(files: i64) -> String {
    format!("{files} change{}", if files == 1 { "" } else { "s" })
}

/// The drawing in words: how many features, the most used, the most changed.
fn sentence(dots: &[Dot<'_>]) -> String {
    let said = |d: &Dot<'_>| {
        format!(
            "{}: {} of people, {}",
            d.name,
            pct(d.share),
            changes_words(d.files)
        )
    };
    let mut out = format!(
        "{} feature{} by share of people and changes to their code.",
        dots.len(),
        if dots.len() == 1 { "" } else { "s" }
    );
    if let Some(d) = dots.iter().max_by(|a, b| a.share.total_cmp(&b.share)) {
        out.push_str(&format!(" Most used, {}.", said(d)));
    }
    if let Some(d) = dots.iter().max_by_key(|d| d.files) {
        out.push_str(&format!(" Most changed, {}.", said(d)));
    }
    out.push_str(" The list below has them all.");
    out
}

fn label(at: f64, y: f64, name: &str, side: Side, class: &str) -> Markup {
    let (x, anchor) = match side {
        Side::Right => (DOT + 3.0, "start"),
        Side::Left => (-DOT - 3.0, "end"),
    };
    html! {
        svg class=[(!class.is_empty()).then_some(class)] x=(percent(at)) y=(n1(y)) width="1" height="1" overflow="visible" {
            text.n x=(n1(x)) y="4.5" text-anchor=(anchor) { (short(name)) }
        }
    }
}

/// The drawing, one image with its sentence.
pub(crate) fn feature_dots(dots: &[Dot<'_>]) -> Markup {
    let (wide, across_step) = axis(
        dots.iter().map(|d| d.share).fold(0.0, f64::max),
        &[0.01, 0.02, 0.05, 0.1, 0.2],
    );
    let (high, up_step) = axis(
        dots.iter().map(|d| d.files).max().unwrap_or(0) as f64,
        &[1.0, 2.0, 5.0],
    );
    let y = |v: f64| FLOOR - (FLOOR - TOP) * ratio(v, high);
    let lines = |most: f64, step: f64| {
        (0..=((most / step).round() as usize).min(5)).map(move |k| k as f64 * step)
    };
    let placed: Vec<(f64, f64, &str)> = dots
        .iter()
        .map(|d| (across(d.share, wide), y(d.files as f64), d.name))
        .collect();
    let (narrow, large) = (sides(&placed, &NARROW), sides(&placed, &WIDE));
    html! {
        div.mplot.fdots {
            svg.maxis width="44" height=(n1(HEIGHT)) aria-hidden="true" focusable="false" {
                @for v in lines(high, up_step) { text x="36" y=(n1(y(v) + 4.0)) text-anchor="end" { (format!("{v:.0}")) } }
            }
            svg.mdays width="100%" height=(n1(HEIGHT)) role="img" aria-label=(sentence(dots)) {
                text x="0" y="12" { "Changes to its code" }
                @for v in lines(high, up_step) {
                    line.grid x1="0" x2="100%" y1=(n1(y(v))) y2=(n1(y(v))) {}
                }
                @for v in lines(wide, across_step) {
                    text x=(percent(across(v, wide))) y="281" text-anchor="middle" { (format!("{:.0}%", v * 100.0)) }
                }
                text x="100%" y="302" text-anchor="end" { "Share of people who use it" }
                @for (d, (at, y, _)) in dots.iter().zip(&placed) {
                    circle cx=(percent(*at)) cy=(n1(*y)) r="6" {
                        title { (d.name) ": " (pct(d.share)) " of people, " (changes_words(d.files)) }
                    }
                }
                @for ((at, y, name), sides) in placed.iter().zip(narrow.iter().zip(&large)) {
                    @match sides {
                        (Some(a), Some(b)) if a == b => (label(*at, *y, name, *a, "")),
                        (a, b) => {
                            @if let Some(a) = a { (label(*at, *y, name, *a, "narrow")) }
                            @if let Some(b) = b { (label(*at, *y, name, *b, "wide")) }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// Forty features, many of them on the same spot.
    fn forty() -> Vec<(String, f64, i64)> {
        (0..40)
            .map(|i| {
                let share = [0.02, 0.02, 0.05, 0.31, 0.74][i % 5] + (i / 10) as f64 * 0.01;
                (format!("Feature number {i}"), share, (i as i64 * 7) % 23)
            })
            .collect()
    }

    fn dots(all: &[(String, f64, i64)]) -> Vec<Dot<'_>> {
        all.iter()
            .map(|(name, share, files)| Dot {
                name,
                share: *share,
                files: *files,
            })
            .collect()
    }

    /// Two names never touch, on a phone or on a large screen.
    #[test]
    fn no_two_names_meet_at_any_width() {
        let all = forty();
        let placed: Vec<(f64, f64, &str)> = dots(&all)
            .iter()
            .map(|d| (across(d.share, 0.8), 262.0 - d.files as f64 * 10.0, d.name))
            .collect();
        for (widths, shown) in [(NARROW, [300.0, 390.0]), (WIDE, [900.0, 1440.0])] {
            let sides = sides(&placed, &widths);
            for w in shown {
                let names: Vec<(f64, f64, f64)> = placed
                    .iter()
                    .zip(&sides)
                    .filter_map(|((at, y, name), side)| {
                        let x = at * w;
                        Some(match (*side)? {
                            Side::Right => (x + 10.0, x + 10.0 + room(name), *y),
                            Side::Left => (x - 10.0 - room(name), x - 10.0, *y),
                        })
                    })
                    .collect();
                assert!(!names.is_empty(), "{w}");
                for (i, a) in names.iter().enumerate() {
                    assert!(a.0 >= 0.0 && a.1 <= w, "{w}: {a:?}");
                    for b in &names[i + 1..] {
                        let apart = a.1 <= b.0 || b.1 <= a.0 || (a.2 - b.2).abs() >= 16.0;
                        assert!(apart, "{w}: {a:?} {b:?}");
                    }
                }
            }
        }
    }

    /// Every feature has its dot and its words, with or without room for its
    /// name, and nothing on the drawing is a limit.
    #[test]
    fn every_feature_is_drawn_in_one_image_with_its_text() {
        let all = forty();
        let html = feature_dots(&dots(&all)).into_string();
        assert_eq!(html.matches("<circle").count(), all.len());
        assert_eq!(html.matches(r#"role="img""#).count(), 1);
        assert!(html.contains("40 features by share of people"));
        assert!(!html.contains("goal") && !html.contains("tone-"));
    }

    #[test]
    fn one_feature_nobody_used_is_a_valid_drawing() {
        for (share, files) in [(0.0, 0), (1.0, 100_000), (f64::NAN, 3)] {
            let html = feature_dots(&[Dot {
                name: "Export",
                share,
                files,
            }])
            .into_string();
            assert!(html.contains("<circle"), "{html}");
            assert!(
                !html.contains("cx=\"NaN") && !html.contains("inf"),
                "{html}"
            );
        }
    }
}
