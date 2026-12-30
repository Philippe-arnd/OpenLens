//! The Features page of UI v4 (#1361): what each feature costs and gives, as
//! a drawing, then every feature with its use, the share that finished and
//! the files its releases changed.
//!
//! No word on a feature is ours: a change is written when the engine says it
//! is clear, and what is not known says why, in the engine's words.

use openlens_engine::FeatureUse;
use openlens_engine::subtraction::{Changes, FeatureChanges};
use openlens_featuremap::FeatureMap;

use crate::feature_dots::{Dot, changes_words, feature_dots};
use crate::feature_line::{Change, Finished, bar, change_words, longest_of, ring, trend_arrow};
use crate::features::ticks;
use crate::filter_bar::kept_href;
use crate::rows::{Choice, choice_menu, copy_text};
use crate::*;

/// The order of the list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FeatureOrder {
    /// Most used first.
    #[default]
    Used,
    /// Most files changed first.
    Changed,
}

impl FeatureOrder {
    /// The order `asked` in the address; the usual one for another word.
    #[must_use]
    pub fn parse(asked: Option<&str>) -> Self {
        if asked == Some("changed") {
            Self::Changed
        } else {
            Self::Used
        }
    }
}

/// What the page shows.
pub struct FeaturesView<'a> {
    /// The project.
    pub p: &'a ProjectInfo<'a>,
    /// The filters in use.
    pub f: &'a Filters,
    /// The board of the period.
    pub board: &'a Board,
    /// The map.
    pub map: &'a FeatureMap,
    /// What the releases of the period changed.
    pub changes: &'a Changes,
    /// The order asked.
    pub order: FeatureOrder,
}

/// One line of the list.
struct Line<'a> {
    used: &'a FeatureUse,
    changes: Option<&'a FeatureChanges>,
    /// The map says when a use of it is finished.
    ends: bool,
}

impl Line<'_> {
    fn name(&self) -> &str {
        self.used.name.as_deref().unwrap_or(&self.used.key)
    }

    fn files(&self) -> Option<i64> {
        self.changes?.effort.as_ref().map(|e| e.files)
    }

    fn change(&self) -> Option<Change> {
        let b = self.used.before.as_ref()?;
        change_of(b.share_before, b.share_change.and_then(|c| c.clear))
    }

    fn finished(&self) -> Option<Finished> {
        if !self.ends {
            return Some(Finished::NoEndStep);
        }
        if self.used.success_unseen {
            return Some(Finished::NotSent);
        }
        let b = self.used.before.as_ref();
        let change =
            b.and_then(|b| change_of(b.finished_before, b.finished_change.and_then(|c| c.clear)));
        Some(Finished::Share(self.used.success_rate?, change))
    }
}

/// A change for a line. Without a range it is not known to be clear.
fn change_of(before: Option<f64>, clear: Option<bool>) -> Option<Change> {
    Some(Change {
        before: before?,
        clear: clear.unwrap_or(false),
    })
}

/// The lines in the order asked: those nobody used come last.
fn lines<'a>(v: &FeaturesView<'a>) -> Vec<Line<'a>> {
    let ends = |key: &str| {
        let mut all = v.map.features.iter();
        all.any(|f| f.key == key && f.success.is_some())
    };
    let mut out: Vec<Line<'a>> = v
        .board
        .features
        .iter()
        .map(|used| Line {
            used,
            changes: v.changes.features.iter().find(|c| c.key == used.key),
            ends: ends(&used.key),
        })
        .collect();
    // The board gives the most used first, and a sort keeps its order.
    out.sort_by_key(|l| l.used.users == 0);
    if v.order == FeatureOrder::Changed {
        out.sort_by_key(|l| std::cmp::Reverse(l.files()));
    }
    out
}

/// The days of the period in words; its own name without them.
fn days(b: &Board) -> String {
    let series = b.curves.as_ref().map(|c| c.current()).unwrap_or_default();
    match (series.first(), series.last()) {
        (Some(a), Some(z)) => days_read(&a.day, &z.day),
        _ => b
            .window
            .as_ref()
            .map_or_else(String::new, |w| w.label.clone()),
    }
}

fn people(n: i64) -> String {
    format!(
        "{} {}",
        compact(n),
        if n == 1 { "person" } else { "people" }
    )
}

/// The page's own query for an order.
fn own(order: FeatureOrder) -> &'static [(&'static str, &'static str)] {
    match order {
        FeatureOrder::Used => &[],
        FeatureOrder::Changed => &[("order", "changed")],
    }
}

/// The Features page.
pub fn features_page(v: &FeaturesView<'_>) -> Markup {
    let (p, f, b) = (v.p, v.f, v.board);
    let lines = lines(v);
    let n = v.map.features.len();
    let what = if n == 1 { "feature" } else { "features" };
    let to = format!("/p/{}/features", url_enc(p.id));
    let hrefs = [FeatureOrder::Used, FeatureOrder::Changed].map(|o| kept_href(&to, f, own(o)));
    let choice = |label, href, order| Choice {
        label,
        count: None,
        href,
        on: v.order == order,
    };
    let unread = |block| b.unread.iter().any(|u| u.block == block);
    layout_in(
        "Features",
        Some(p),
        context_bar_kept(p.id, b, f, "/features", own(v.order), true),
        html! {
            (page_head(&PageHead {
                title: "Features",
                about: Some(html! { "Your agent reads the features in your code and writes them in " code { "openlens.features.yaml" } ". That file is the map." }),
                line: html! { (shown_of(n, n, what, &days(b))) },
                actions: map_button(p),
            }))
            @if unread(openlens_engine::BoardBlock::FeatureMoves) {
                p.notice role="status" { "The period before could not be read now: no change is shown." }
            }
            section.card aria-labelledby="all-h" {
                div.section-head {
                    div.title-row {
                        h2 id="all-h" { "All features" }
                        (crate::glossary::bubble("all-about", "in this list", html! {
                            "Used by: the share of the active people who used it. Finished: of them, how many reached the end. A change in green or magenta is clear: its 95% range leaves out zero. Changes: the files that the releases of the period changed."
                        }))
                    }
                    (choice_menu("features-order", "Order", &[
                        choice("Most used first", hrefs[0].as_str(), FeatureOrder::Used),
                        choice("Most changed first", hrefs[1].as_str(), FeatureOrder::Changed),
                    ]))
                }
                (list(v, &lines))
            }
            // After the list: Home leads here for all the features.
            (cost(v, &lines))
        },
    )
}

fn map_button(p: &ProjectInfo<'_>) -> Markup {
    html! { a.btn href={ "/p/" (url_enc(p.id)) "/map" } { (icon("layers")) "Map" } }
}

/// Cost against use, or why it is not known, with the one place to go.
fn cost(v: &FeaturesView<'_>, lines: &[Line<'_>]) -> Markup {
    // The shares of one or two people say nothing: the list has the counts.
    if v.board.audience.is_solo() {
        return html! {};
    }
    let dot = |l: &Line<'_>| Some((l.used.share?, l.files()?));
    let dots: Vec<Dot<'_>> = lines
        .iter()
        .filter_map(|l| {
            let (share, files) = dot(l)?;
            Some(Dot {
                name: l.name(),
                share,
                files,
            })
        })
        .collect();
    let of_one = || {
        let mut all = v.changes.features.iter();
        all.find_map(|c| c.effort_unknown.as_deref())
    };
    let why = v.changes.effort_unknown.as_deref().or_else(of_one);
    let pid = url_enc(v.p.id);
    let (to, label) = if !v.changes.linked {
        (
            format!("/p/{pid}/settings/install#others"),
            "Link the repository",
        )
    } else if v.changes.releases == 0 {
        (format!("/p/{pid}/releases"), "See the releases")
    } else {
        (format!("/p/{pid}/map"), "Open the map")
    };
    html! {
        section.card aria-labelledby="cost-h" {
            div.title-row {
                h2 id="cost-h" { "What each feature costs, and gives" }
                (crate::glossary::bubble("cost-about", "this drawing", html! {
                    "Across: the share of the active people who used it. Up: how many files the releases of the period changed in it, from the " code { "paths" } " of the map."
                }))
            }
            @if !dots.is_empty() {
                (feature_dots(&dots))
            } @else if let Some(why) = why {
                p { "What each feature costs is not known: " (ticks(why)) "." }
                p { a href=(to) { (label) } }
            } @else {
                p.muted { "The share of people could not be counted over this period." }
            }
        }
    }
}

fn list(v: &FeaturesView<'_>, lines: &[Line<'_>]) -> Markup {
    let longest = longest_of(
        lines
            .iter()
            .map(|l| (l.used.share.unwrap_or(0.0), l.change())),
    );
    html! {
        div.fcosts {
            div.fcost-h aria-hidden="true" {
                span {} span { "Used by" } span {} span { "Of them, finished" } span { "Changes" }
            }
            @for l in lines { (line(v, l, longest)) }
        }
    }
}

/// The sentence of a line for a screen reader.
fn sentence(l: &Line<'_>, share: Option<f64>) -> String {
    let mut out = match share {
        Some(s) => format!(
            "{}: {} of people. {}. ",
            l.name(),
            pct(s),
            change_words(s, l.change())
        ),
        None => format!("{}: {}. ", l.name(), people(l.used.users)),
    };
    out.push_str(&match (l.finished(), share) {
        (Some(Finished::NoEndStep), _) => "No end step. ".to_owned(),
        (Some(Finished::NotSent), _) => "Its end event has not come yet. ".to_owned(),
        (Some(Finished::Share(s, c)), Some(_)) => {
            format!("{} finished. {}. ", pct(s), change_words(s, c))
        }
        (Some(Finished::Share(..)), None) => {
            format!("{} finished. ", people(l.used.completed_users))
        }
        (None, _) => "Nobody could finish it. ".to_owned(),
    });
    out.push_str(&match l.files() {
        Some(n) => format!("{} to its code.", changes_words(n)),
        None => "The changes to its code are not known.".to_owned(),
    });
    out
}

/// One feature: the line is a link to its page when the map has it. A screen
/// reader gets one sentence.
fn line(v: &FeaturesView<'_>, l: &Line<'_>, longest: f64) -> Markup {
    let x = l.used;
    // One or two people are counted, never shared out; so are those of a
    // period whose active people were not read.
    let share = x.share.filter(|_| !v.board.audience.is_solo());
    let unused = v.board.not_used(x);
    // The reason of all the features is said once, under the list.
    let why = l
        .changes
        .filter(|_| v.changes.effort_unknown.is_none())
        .and_then(|c| c.effort_unknown.as_deref());
    let cells = html! {
        span.sr-only { (sentence(l, share)) }
        span.fl-name aria-hidden="true" { (l.name()) }
        strong.fl-share.num aria-hidden="true" { (share.map_or_else(|| people(x.users), pct)) }
        span.fl-bar aria-hidden="true" { @if let Some(s) = share { (bar(s, l.change(), longest)) } }
        span.fl-end aria-hidden="true" {
            @match (l.finished(), share) {
                (Some(Finished::NoEndStep), _) => span.muted.small { "No end step" },
                (Some(Finished::NotSent), _) => span.muted.small { "Not received" },
                (Some(Finished::Share(s, c)), Some(_)) => { (ring(s)) (trend_arrow(s, c)) },
                (Some(Finished::Share(..)), None) => span.num { (compact(x.completed_users)) " finished" },
                (None, _) => span.muted { "—" },
            }
        }
        span.fc-files aria-hidden="true" {
            @match l.files() {
                Some(n) => { span.num { (compact(n)) } span.fc-words { (if n == 1 { " change" } else { " changes" }) " to its code" } },
                // Said once, under the list.
                None if v.changes.effort_unknown.is_some() && !v.board.audience.is_solo() => span.muted { "—" },
                None => { span.muted.small { "Not known" span.fc-words { ": changes to its code" } } },
            }
        }
        @if unused.is_some() || !x.declared || why.is_some() {
            span.fc-note {
                @if let Some(words) = unused { (words) ". " }
                @if !x.declared { "Not in the map. " }
                @if let Some(why) = why { "Its changes are not known: " (ticks(why)) "." }
            }
        }
    };
    let to = format!("/p/{}/features/{}", url_enc(v.p.id), url_enc(&x.key));
    html! {
        @if x.declared {
            a.fcost href=(kept_href(&to, v.f, &[])) { (cells) (icon("right")) }
        } @else {
            div.fcost { (cells) }
        }
    }
}

/// The page of a project that has no map: what to give to the agent.
pub fn features_without_map(p: &ProjectInfo<'_>) -> Markup {
    let prompt = crate::setup_progress::map_prompt(p.name, p.id);
    layout(
        "Features",
        Some(p),
        html! {
            (page_head(&PageHead {
                title: "Features",
                about: None,
                line: html! {},
                actions: map_button(p),
            }))
            section.card.empty-state {
                span.chip-icon { (icon("layers")) }
                p { "No feature map yet. Your agent finds the features in the code and writes the map. Give it this text." }
                (copy_text("map-prompt", "Text for your agent", &prompt))
            }
            (crate::copy_button::script())
        },
    )
}

#[cfg(test)]
#[path = "features_list_tests.rs"]
mod tests;
