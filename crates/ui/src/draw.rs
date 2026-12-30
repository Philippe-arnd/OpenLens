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
    use super::*;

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
