//! The bar of a share, and the shade of a cohort's cell: shared with other
//! pages. Every length is an SVG attribute and every shade a class (the CSP
//! forbids `style`).

use crate::*;

/// A share as a bar and its number (the bar's width is an SVG attribute).
pub(crate) fn barcell(frac: f64) -> Markup {
    bar_with(frac, &pct(frac))
}

/// A bar filled to `frac` (0..1) followed by `text` (a count, a share):
/// the width is an SVG attribute, as the CSP forbids inline styles.
pub(crate) fn bar_with(frac: f64, text: &str) -> Markup {
    let w = (frac.clamp(0.0, 1.0) * 100.0).max(1.5);
    html! {
        div.barcell {
            svg viewBox="0 0 100 6" preserveAspectRatio="none" aria-hidden="true" focusable="false" {
                rect.bg width="100" height="6" rx="3" {}
                rect.fg width=(format!("{w:.1}")) height="6" rx="3" {}
            }
            span.num { (text) }
        }
    }
}

/// A share's shade, in tenths (`p0`…`p10`): the cell's class.
pub(crate) fn tenth(share: f64) -> u8 {
    (share.clamp(0.0, 1.0) * 10.0).round() as u8
}
