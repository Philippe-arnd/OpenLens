//! A number as a tile, for the pages that show some (People, Releases,
//! Digest): its value, what it is compared with, and its definition on an
//! ⓘ beside the link, not inside it (no nested interactive content).

use crate::*;

/// How a number moved.
pub(crate) struct Delta {
    /// `up`, `down` or `right` (the same).
    pub(crate) glyph: &'static str,
    /// The signed change: "+12%", "−0.4 pts".
    pub(crate) text: String,
}

/// `d` with its sign, a real minus.
pub(super) fn signed(d: f64, decimals: usize) -> String {
    format!("{d:+.decimals$}").replacen('-', "−", 1)
}

/// A count or an amount against the one before, as a relative change. It has
/// no range, so an arrow and no colour. None when there is nothing to
/// compare with.
pub(crate) fn delta(now: f64, before: f64) -> Option<Delta> {
    if !now.is_finite() || !before.is_finite() || before <= 0.0 {
        return None;
    }
    Some(relative((now - before) / before))
}

/// A relative change, as [`delta`] shows it.
pub(crate) fn relative(change: f64) -> Delta {
    let d = change * 100.0;
    Delta {
        glyph: arrow(d, d.abs() < 0.5),
        text: format!("{}%", signed(d, 0)),
    }
}

/// The arrow of a change; `same` when it is shown as 0.
fn arrow(d: f64, same: bool) -> &'static str {
    if same {
        "right"
    } else if d > 0.0 {
        "up"
    } else {
        "down"
    }
}

/// A delta: icon, signed change, and in words, for screen readers and on
/// hover, what the arrow says. A change without a range has no colour
/// (D-253).
pub(crate) fn delta_mark(d: &Delta) -> Markup {
    let word = match d.glyph {
        "up" => "up",
        "down" => "down",
        _ => "the same",
    };
    html! {
        span.delta.flat title=(word) {
            (icon(d.glyph)) (d.text) span.sr-only { " (" (word) ")" }
        }
    }
}

/// What a tile shows besides its label.
pub(crate) struct Kpi {
    /// The value (a `small` may follow the number).
    pub(crate) value: Markup,
    /// One line under the value.
    pub(crate) sub: String,
    /// The delta and what it is compared with ("vs the 10 days before").
    pub(crate) moved: Option<(Delta, String)>,
    /// A second line under the first.
    pub(crate) more: Option<String>,
}

/// The ids of a tile's definition button and popover.
fn def_id(label: &str) -> String {
    let slug: String = label
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    format!("kpi-{slug}")
}

/// A plain tile when `href` is none: a detail page's own numbers (People
/// screens, #550), which lead nowhere else.
pub(crate) fn kpi_tile(href: Option<&str>, label: &str, k: Kpi) -> Markup {
    let id = def_id(label);
    let inner = html! {
        div.kpi-head { span { (label) } }
        div.kpi-value { (k.value) }
        @if !k.sub.is_empty() { p.kpi-sub { (k.sub) } }
        @if let Some(m) = &k.more { p.kpi-sub { (m) } }
        @if let Some((d, against)) = &k.moved {
            div.kpi-foot { (delta_mark(d)) span { (against) } }
        }
    };
    html! {
        div.kpi-slot {
            @match href.filter(|_| !shared()) {
                Some(href) => a.card.kpi href=(href) { (inner) },
                None => div.card.kpi { (inner) },
            }
            @if let Some(def) = crate::glossary::definition(label) {
                button.info type="button" id={ (id) "-btn" } popovertarget=(id) aria-label={ "Definition: " (label) } { (icon("info")) }
                div.kpi-pop popover="auto" id=(id) { strong { (label) } " " (def) }
            }
        }
    }
}
