//! The list of features of UI v4 (#1301): one line per feature with its
//! share of people, how that share moved, and the share that finished.
//! Also the ring, the arrow and the breakdown row, for other pages.
//!
//! Nothing is computed here: the engine says each share, the share before
//! and whether the change is clear (its 95% range leaves out zero).

use maud::{Markup, html};

use crate::draw::{Tone, percent, ratio, thin_bar};
use crate::{icon, pct};

/// A share in the period before.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Change {
    /// The share before, from 0 to 1.
    pub before: f64,
    /// The engine's word: the 95% range of the change leaves out zero.
    /// Without it, no points and no colour are shown.
    pub clear: bool,
}

/// The people who reached the end of a feature.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Finished {
    /// The feature has no success event.
    NoEndStep,
    /// It has one, and the app has not sent it yet.
    NotSent,
    /// The share of its people who finished, from 0 to 1, and its change
    /// when the period before is known.
    Share(f64, Option<Change>),
}

/// One feature of [`feature_lines`].
#[derive(Debug, Clone)]
pub struct FeatureLine<'a> {
    /// Its name.
    pub name: &'a str,
    /// Its page; none on a shared page.
    pub href: Option<&'a str>,
    /// The share of people who used it, from 0 to 1.
    pub share: f64,
    /// Its change, when the period before is known.
    pub change: Option<Change>,
    /// Who finished.
    pub finished: Finished,
    /// The facts shown when the line is open: "231 of 312 people". The
    /// changes are added in words.
    pub detail: Markup,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Up,
    Down,
    Flat,
}

/// The direction of a clear change; flat otherwise.
fn way(now: f64, change: Option<Change>) -> Way {
    match change.filter(|c| c.clear) {
        Some(c) if now > c.before => Way::Up,
        Some(c) if now < c.before => Way::Down,
        _ => Way::Flat,
    }
}

/// The difference of two shares in points: `+8 pts`, with one decimal under
/// one point, or under ten when a share is written with one.
pub(crate) fn points(now: f64, before: f64) -> String {
    let d = (now - before) * 100.0;
    let sign = if d < 0.0 { "−" } else { "+" };
    let d = d.abs();
    if d < 0.95 || (d < 9.95 && now.min(before) * 100.0 < 9.95) {
        format!("{sign}{d:.1} pts")
    } else {
        format!("{sign}{d:.0} pts")
    }
}

/// A change in words: "+8 pts, from 80% to 88%", or "No clear change, 91%
/// before".
#[must_use]
pub fn change_words(now: f64, change: Option<Change>) -> String {
    match change {
        None => "No value before".to_owned(),
        Some(c) if way(now, change) == Way::Flat => {
            format!("No clear change, {} before", pct(c.before))
        }
        Some(c) => format!(
            "{}, from {} to {}",
            points(now, c.before),
            pct(c.before),
            pct(now)
        ),
    }
}

/// The arrow of a change: up, down or flat, with its words for a screen
/// reader. It says the direction only, so it has no colour of a goal.
/// Nothing when there is no value before.
#[must_use]
pub fn trend_arrow(now: f64, change: Option<Change>) -> Markup {
    let glyph = match way(now, change) {
        Way::Up => "arrow-up-right",
        Way::Down => "arrow-down-right",
        Way::Flat => "arrow-right",
    };
    html! {
        @if change.is_some() {
            span.trend-arrow { (icon(glyph)) span.sr-only { (change_words(now, change)) } }
        }
    }
}

/// A share of 100% as a ring, with its number beside it.
#[must_use]
pub fn ring(share: f64) -> Markup {
    let on = format!("{:.1} 100", ratio(share, 1.0) * 100.0);
    html! {
        span.ring {
            svg width="28" height="28" viewBox="0 0 28 28" aria-hidden="true" focusable="false" {
                circle.track cx="14" cy="14" r="11" {}
                circle.on cx="14" cy="14" r="11" pathLength="100" stroke-dasharray=(on) transform="rotate(-90 14 14)" {}
            }
            strong.num { (pct(share)) }
        }
    }
}

/// The bar of a share, on the scale of the whole list (`longest`). A clear
/// gain is its end in green; a clear loss is a dashed outline after it.
pub(crate) fn bar(share: f64, change: Option<Change>, longest: f64) -> Markup {
    let way = way(share, change);
    let before = change.map_or(share, |c| c.before);
    let at = |v: f64| ratio(v, longest);
    let (low, high) = (at(share.min(before)), at(share.max(before)));
    html! {
        svg.fl-svg width="100%" height="22" aria-hidden="true" focusable="false" {
            @match way {
                Way::Flat => rect.on width=(percent(at(share))) height="22" rx="4" {},
                Way::Up => {
                    rect.on width=(percent(low)) height="22" rx="4" {}
                    rect.gained x=(percent(low)) width=(percent(high - low)) height="22" rx="4" {}
                }
                Way::Down => {
                    rect.on width=(percent(low)) height="22" rx="4" {}
                    rect.lost x=(percent(low)) y="1" width=(percent(high - low)) height="20" rx="4" {}
                }
            }
            @if way != Way::Flat {
                svg x=(percent(high)) width="1" height="22" overflow="visible" {
                    text class=(if way == Way::Up { "gained" } else { "lost" }) x="8" y="16" { (points(share, before)) }
                }
            }
        }
    }
}

/// The largest share the list draws: now, or before when it is outlined.
pub(crate) fn longest_of(shares: impl Iterator<Item = (f64, Option<Change>)>) -> f64 {
    shares
        .map(|(share, change)| match change.filter(|c| c.clear) {
            Some(c) => share.max(c.before),
            None => share,
        })
        .filter(|v| v.is_finite())
        .fold(0.0, f64::max)
}

/// The features, one line each, on one scale: the longest bar fills the
/// width. A line opens in place, without a script, and says its numbers in
/// words. A screen reader gets one sentence per line.
#[must_use]
pub fn feature_lines(lines: &[FeatureLine<'_>]) -> Markup {
    let longest = longest_of(lines.iter().map(|l| (l.share, l.change)));
    html! {
        div.fl-heads.muted.small aria-hidden="true" { span {} span { "Used by" } span {} span { "Of them, finished" } }
        div.flines {
            @for l in lines { (feature_line(l, longest)) }
        }
    }
}

fn feature_line(l: &FeatureLine<'_>, longest: f64) -> Markup {
    // In the first days nothing has a value before: said once above the
    // lines, not on each.
    let told = |now, change: Option<Change>| change.map(|c| change_words(now, Some(c)));
    let used = told(l.share, l.change);
    html! {
        details.fline {
            summary {
                span.sr-only {
                    (l.name) ": " (pct(l.share)) " of people. "
                    @if let Some(used) = &used { (used) ". " }
                    @match l.finished {
                        Finished::NoEndStep => "No end step.",
                        Finished::NotSent => "Its end event has not come yet.",
                        Finished::Share(s, c) => {
                            (pct(s)) " finished."
                            @if let Some(said) = told(s, c) { " " (said) "." }
                        }
                    }
                }
                span.fl-name aria-hidden="true" { (l.name) }
                strong.fl-share.num aria-hidden="true" { (pct(l.share)) }
                span.fl-bar aria-hidden="true" { (bar(l.share, l.change, longest)) }
                span.fl-end aria-hidden="true" {
                    @match l.finished {
                        Finished::NoEndStep => span.muted.small { "No end step" },
                        Finished::NotSent => span.muted.small { "Not received" },
                        Finished::Share(s, c) => { (ring(s)) (trend_arrow(s, c)) }
                    }
                }
                (icon("chev"))
            }
            div.fl-more {
                p { (l.detail) }
                p { "Used it: " (pct(l.share)) "." @if let Some(used) = &used { " " (used) "." } }
                @match l.finished {
                    Finished::NoEndStep => {},
                    Finished::NotSent => p { "Finished: not known. The app has not sent its end event yet." },
                    Finished::Share(s, c) => p { "Finished: " (pct(s)) "." @if let Some(said) = told(s, c) { " " (said) "." } },
                }
                @if let Some(href) = l.href { p { a href=(href) { "Open " (l.name) } } }
            }
        }
    }
}

/// One part of a number: a name, a thin bar, its number, and one muted
/// line.
#[derive(Debug, Clone)]
pub struct Breakdown<'a> {
    /// What it counts.
    pub name: &'a str,
    /// How full the bar is, from 0 to 1.
    pub fill: f64,
    /// Its number as written: "+33".
    pub number: &'a str,
    /// One muted line under it; may be empty.
    pub note: &'a str,
    /// The colour of its bar.
    pub tone: Tone,
    /// Where the line leads; none for a line that is not a link.
    pub href: Option<&'a str>,
}

/// A breakdown row; the whole row is the link when there is one.
#[must_use]
pub fn breakdown_row(b: &Breakdown<'_>) -> Markup {
    let inside = html! {
        span.bd-top {
            span.bd-name { (b.name) }
            " " (thin_bar(b.fill, b.tone))
            strong.num { (b.number) }
        }
        @if !b.note.is_empty() { " " span.bd-note { (b.note) } }
    };
    html! {
        @match b.href {
            Some(href) => a.bd-row href=(href) { (inside) },
            None => div.bd-row { (inside) },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(name: &str, share: f64, change: Option<Change>, finished: Finished) -> FeatureLine<'_> {
        FeatureLine {
            name,
            href: Some("/p/p1/features/x"),
            share,
            change,
            finished,
            detail: html! { "3 of 9 people" },
        }
    }

    fn change(before: f64, clear: bool) -> Option<Change> {
        Some(Change { before, clear })
    }

    /// The width in percent of the first bar of each line.
    fn widths(html: &str) -> Vec<f64> {
        html.split(r#"<rect class="on" width=""#)
            .skip(1)
            .filter_map(|r| r.split('%').next()?.parse().ok())
            .collect()
    }

    /// A change whose range contains zero draws nothing and says so.
    #[test]
    fn a_change_that_is_not_clear_has_no_points_and_no_colour() {
        let html = |clear| {
            let finished = Finished::Share(0.5, change(0.4, clear));
            feature_lines(&[line("Search", 0.7, change(0.6, clear), finished)]).into_string()
        };
        let (clear, unclear) = (html(true), html(false));
        assert!(clear.contains("gained") && clear.contains("pts"), "{clear}");
        for word in ["gained", "lost", "pts"] {
            assert!(!unclear.contains(word), "{word}: {unclear}");
        }
        assert!(unclear.contains("No clear change"));
    }

    #[test]
    fn the_bars_are_in_the_order_of_their_shares() {
        let html = feature_lines(&[
            line("A", 0.8, None, Finished::NoEndStep),
            line("B", 0.3, change(0.31, false), Finished::NoEndStep),
            line("C", 0.1, None, Finished::NoEndStep),
        ])
        .into_string();
        let w = widths(&html);
        assert_eq!(w.len(), 3, "{html}");
        assert!(w[0] > w[1] && w[1] > w[2], "{w:?}");
        assert!(w[0] > 99.0, "the longest fills the width: {w:?}");
    }

    /// Decimals are for the small ones: "−26 pts", not "−26.0 pts".
    #[test]
    fn a_large_change_has_no_decimal() {
        assert_eq!(points(0.02, 0.28), "−26 pts");
        assert_eq!(points(0.0, 0.02), "−2.0 pts");
        assert_eq!(points(0.5, 0.495), "+0.5 pts");
    }

    /// The app does not send the end event yet: no share, and not "no end".
    #[test]
    fn an_end_event_that_never_came_is_no_share() {
        let html = feature_lines(&[line("Search", 0.8, None, Finished::NotSent)]).into_string();
        assert!(html.contains("has not come yet") && html.contains("Not received"));
        assert!(
            !html.contains("% finished") && !html.contains("No end step"),
            "{html}"
        );
    }

    /// What was lost is outlined after the bar, inside the width.
    #[test]
    fn a_loss_is_drawn_after_the_bar_and_inside_the_row() {
        let html = feature_lines(&[
            line("Reports", 0.3, change(0.9, true), Finished::NoEndStep),
            line("Search", 0.7, None, Finished::NoEndStep),
        ])
        .into_string();
        assert!(html.contains(r#"class="lost""#) && html.contains("−60 pts"));
        assert!(widths(&html).iter().all(|w| *w < 100.0), "{html}");
    }

    #[test]
    fn nobody_everybody_and_no_line_at_all_are_valid_drawings() {
        let html = feature_lines(&[
            line("None", 0.0, change(0.0, true), Finished::Share(0.0, None)),
            line(
                "All",
                1.0,
                change(f64::NAN, false),
                Finished::Share(1.0, None),
            ),
        ])
        .into_string();
        assert!(!html.contains("NaN"), "{html}");
        let zero = feature_lines(&[line("None", 0.0, None, Finished::NoEndStep)]).into_string();
        assert!(!zero.contains("NaN"), "{zero}");
        assert!(feature_lines(&[]).into_string().contains("flines"));
    }

    /// A screen reader gets one sentence, and the drawing is silent.
    #[test]
    fn a_line_is_one_sentence_for_a_screen_reader() {
        let finished = Finished::Share(0.88, change(0.8, true));
        let html =
            feature_lines(&[line("Search", 0.74, change(0.66, true), finished)]).into_string();
        let summary = html.split("</summary>").next().unwrap();
        assert!(summary.contains(
            "Search: 74% of people. +8 pts, from 66% to 74%. 88% finished. +8 pts, from 80% to 88%."
        ));
        for part in ["fl-name", "fl-share num", "fl-bar", "fl-end"] {
            let tag = summary.split(&format!("class=\"{part}\"")).nth(1).unwrap();
            assert!(tag.starts_with(r#" aria-hidden="true""#), "{part}");
        }
        assert!(!summary.contains("<a "), "no link inside a summary");
    }
}
