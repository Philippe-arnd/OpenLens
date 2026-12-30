//! What the drawings of UI v4 share (#1294): a colour with one meaning and
//! the numbers of an SVG attribute. Sizes are attributes and colours are
//! classes, because the CSP forbids `style`.

use maud::{Markup, html};
use openlens_engine::goals::Standing;

/// What a colour says. It never says it alone: an icon, a word or a shape
/// says the same.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tone {
    /// Blue: how many use, or no goal.
    #[default]
    Use,
    /// Green: better than the goal; in a list of features, gained.
    Better,
    /// Orange: too close to call.
    Close,
    /// Red: worse than the goal, an error, an action with no way back.
    Worse,
    /// Magenta: lost, or used less.
    Lost,
    /// Grey: nothing to point at.
    Quiet,
    /// Dark: a count that is not people, or a time.
    Ink,
}

impl Tone {
    /// Its class. It sets `--c` (fills, lines, icons) and `--c-text`
    /// (text) for what is inside.
    #[must_use]
    pub fn class(self) -> &'static str {
        match self {
            Self::Use => "tone-use",
            Self::Better => "tone-better",
            Self::Close => "tone-close",
            Self::Worse => "tone-worse",
            Self::Lost => "tone-lost",
            Self::Quiet => "tone-quiet",
            Self::Ink => "tone-ink",
        }
    }

    /// The icon that says the same as the colour.
    #[must_use]
    pub fn icon(self) -> &'static str {
        match self {
            Self::Use => "info",
            Self::Better => "circle-check",
            Self::Close => "circle-equal",
            Self::Worse => "circle-alert",
            Self::Lost => "arrow-down-right",
            Self::Quiet | Self::Ink => "minus",
        }
    }
}

/// How a value stands against its goal, as the engine says it. Without a
/// goal a measure stays blue.
impl From<Standing> for Tone {
    fn from(s: Standing) -> Self {
        match s {
            Standing::None => Self::Use,
            Standing::Better => Self::Better,
            Standing::Close => Self::Close,
            Standing::Worse => Self::Worse,
        }
    }
}

/// `v` out of `max`, between 0 and 1; 0 for what is not a number.
pub(crate) fn ratio(v: f64, max: f64) -> f64 {
    let r = v / max;
    if r.is_finite() {
        r.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// A place or a length as an SVG percentage; `of` is between 0 and 1.
pub(crate) fn percent(of: f64) -> String {
    format!("{:.2}%", ratio(of, 1.0) * 100.0)
}

/// A number with one decimal, for an SVG attribute.
pub(crate) fn n1(v: f64) -> String {
    format!("{:.1}", if v.is_finite() { v } else { 0.0 })
}

/// A number with two decimals: a day of a curve is one unit wide.
fn n2(v: f64) -> String {
    format!("{:.2}", if v.is_finite() { v } else { 0.0 })
}

/// The path of a smooth line through these points, in the order of their
/// `x`. Between two points it never goes above or below them (a monotone
/// cubic), so it shows no value that was not measured. A point alone is a
/// line without a length: the round end of its stroke draws a dot.
pub(crate) fn smooth(at: &[(f64, f64)]) -> String {
    let Some((x, y)) = at.first() else {
        return String::new();
    };
    let mut out = format!("M{},{}", n2(*x), n2(*y));
    if at.len() == 1 {
        out.push_str("h0");
        return out;
    }
    // The width and the slope of each piece.
    let pieces: Vec<(f64, f64)> = at
        .iter()
        .zip(at.iter().skip(1))
        .map(|(a, b)| {
            let wide = b.0 - a.0;
            (wide, if wide > 0.0 { (b.1 - a.1) / wide } else { 0.0 })
        })
        .collect();
    // The slope at a point: flat where the line turns, else between those of
    // the two pieces, closer to the gentler one.
    let slope = |i: usize| {
        let before = i.checked_sub(1).and_then(|j| pieces.get(j));
        match (before, pieces.get(i)) {
            (Some((h0, s0)), Some((h1, s1))) if s0 * s1 > 0.0 => {
                let (a, b) = (2.0 * h1 + h0, h1 + 2.0 * h0);
                (a + b) / (a / s0 + b / s1)
            }
            (Some(_), Some(_)) | (None, None) => 0.0,
            (Some((_, s)), None) | (None, Some((_, s))) => *s,
        }
    };
    for (i, (a, b)) in at.iter().zip(at.iter().skip(1)).enumerate() {
        let third = (b.0 - a.0) / 3.0;
        out.push_str(&format!(
            "C{},{} {},{} {},{}",
            n2(a.0 + third),
            n2(a.1 + slope(i) * third),
            n2(b.0 - third),
            n2(b.1 - slope(i + 1) * third),
            n2(b.0),
            n2(b.1)
        ));
    }
    out
}

/// A thin bar on its track, filled to `share` (0 to 1). It is decoration:
/// the number beside it says the value.
pub(crate) fn thin_bar(share: f64, tone: Tone) -> Markup {
    html! {
        svg class={ "thin " (tone.class()) } width="100%" height="8" aria-hidden="true" focusable="false" {
            rect.track width="100%" height="8" rx="4" {}
            rect.on width=(percent(share)) height="8" rx="4" {}
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// Every number of a path, two by two.
    fn points(path: &str) -> Vec<(f64, f64)> {
        path.split(['M', 'C', ' '])
            .filter_map(|p| p.split_once(','))
            .map(|(x, y)| (x.parse().unwrap(), y.parse().unwrap()))
            .collect()
    }

    /// The handles of each piece stay between its two ends, so the curve does
    /// too: no value is drawn that was not measured.
    #[test]
    fn a_smooth_line_never_leaves_its_values() {
        let days = [5.0, 5.0, 90.0, 0.0, 3.0, 4.0, 60.0, 61.0];
        let at: Vec<(f64, f64)> = (0u8..).map(f64::from).zip(days).collect();
        let drawn = points(&smooth(&at));
        assert_eq!(drawn.len(), 1 + 3 * (at.len() - 1));
        for piece in drawn.windows(4).step_by(3) {
            let (low, high) = (piece[0].1.min(piece[3].1), piece[0].1.max(piece[3].1));
            for (_, y) in piece {
                assert!((low - 0.01..=high + 0.01).contains(y), "{piece:?}");
            }
        }
        // It passes through every point.
        for (i, p) in at.iter().enumerate() {
            assert_eq!(drawn[3 * i], *p);
        }
        assert_eq!(smooth(&[]), "");
        assert_eq!(smooth(&[(0.5, 3.0)]), "M0.50,3.00h0");
    }

    #[test]
    fn a_drawing_never_gets_a_number_it_cannot_draw() {
        for (v, max) in [
            (1.0, 0.0),
            (0.0, 0.0),
            (f64::NAN, 1.0),
            (f64::INFINITY, 1.0),
            (-3.0, 1.0),
            (9.0, 1.0),
        ] {
            assert!((0.0..=1.0).contains(&ratio(v, max)), "{v} of {max}");
            let html = thin_bar(v, Tone::Use).into_string();
            assert!(!html.contains("NaN") && !html.contains("inf"), "{html}");
        }
        assert!(!n1(f64::NAN).contains("NaN"));
    }
}
