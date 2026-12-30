//! What people use (#1315): the five features most people used, each with its
//! share of people, how that share moved, and the share that finished. One
//! sentence names the one that grew the most and the one that fell the most,
//! when the engine calls the change clear.

use super::states;
use crate::feature_line::{Change, FeatureLine, Finished, feature_lines};
use crate::*;
use openlens_engine::{BoardBlock, FeatureUse, ShareChange};

/// How many features the card lists.
const TOP: usize = 5;

/// The share before, with the engine's word on whether the change is clear.
/// Without a range, nothing is.
fn change(before: Option<f64>, change: Option<&ShareChange>) -> Option<Change> {
    Some(Change {
        before: before?,
        clear: change.and_then(|c| c.clear) == Some(true),
    })
}

fn name(x: &FeatureUse) -> &str {
    x.name.as_deref().unwrap_or(&x.key)
}

/// The most used features, the largest share first; ties keep the order of
/// the engine. Each with its share of the `total` active people.
fn top(b: &Board, total: i64) -> Vec<(&FeatureUse, f64)> {
    let mut all: Vec<(&FeatureUse, f64)> = b
        .features
        .iter()
        .filter(|x| x.users > 0)
        .map(|x| {
            let share = x.share.unwrap_or(x.users as f64 / total.max(1) as f64);
            (x, share)
        })
        .collect();
    all.sort_by(|a, z| z.1.total_cmp(&a.1));
    all.truncate(TOP);
    all
}

/// "Export grew the most, Reports fell the most.": clear changes only.
/// Nothing when there is no period before to compare with.
fn moves(b: &Board) -> Option<String> {
    let m = b.feature_moves.as_ref()?;
    let named = |key: Option<&String>| {
        let key = key?;
        let known = b.features.iter().find(|x| x.key == *key);
        Some(known.map_or(key.as_str(), name).to_owned())
    };
    Some(match (named(m.grew.as_ref()), named(m.fell.as_ref())) {
        (Some(up), Some(down)) => format!("{up} grew the most, {down} fell the most."),
        (Some(up), None) => format!("{up} grew the most."),
        (None, Some(down)) => format!("{down} fell the most."),
        (None, None) => "No clear change in this period.".to_owned(),
    })
}

/// "231 of 312 people." and, with a value before, whether the difference
/// says something.
fn detail(b: &Board, x: &FeatureUse, total: i64) -> Markup {
    let small = |c: Option<&ShareChange>| c.and_then(|c| c.clear) == Some(false);
    let before = x.before.as_ref();
    let used = small(before.and_then(|p| p.share_change.as_ref()));
    let finished = small(before.and_then(|p| p.finished_change.as_ref()));
    html! {
        (name(x)) ": " (compact(x.users)) " of " (super::measures::people(total))
        // The people of a period are then an average of its days (D-322).
        @if b.population.is_some() { " on an average day" }
        "."
        @if used { " The difference is too small to call." }
        @if finished && !used { " For those who finished, the difference is too small to call." }
        @if let Some(why) = &x.no_before { " " (why) }
    }
}

/// Without a feature map: what it is, and what to ask the agent for one. A
/// shared page says only that there is none.
fn no_map(p: &ProjectInfo<'_>) -> Markup {
    html! {
        @if shared() {
            p.muted { "This app has no list of its features yet." }
        } @else {
            p {
                "Your coding agent can read the features in the code of the app and write them in "
                code { "openlens.features.yaml" }
                ". Home then says which ones people use, and who finishes what they start. Paste this to your agent:"
            }
            (crate::rows::copy_text(
                "map-prompt",
                "What to ask your agent",
                &crate::setup_progress::map_prompt(p.name, p.id),
            ))
            (crate::copy_button::script())
        }
    }
}

/// The card.
pub(super) fn features(p: &ProjectInfo<'_>, f: &Filters, b: &Board) -> Markup {
    let pid = p.id;
    // Over the active people of the same period: the board's window, or the
    // last 30 days.
    let total = b.window.as_ref().map_or(b.users.mau, |w| w.current.users);
    let top = top(b, total);
    let hrefs: Vec<Option<String>> = top
        .iter()
        .map(|(x, _)| {
            let path = format!("/features/{}", url_enc(&x.key));
            (x.declared && !shared()).then(|| detail_url(pid, &path, f))
        })
        .collect();
    let lines: Vec<FeatureLine<'_>> = top
        .iter()
        .zip(&hrefs)
        .map(|((x, share), href)| {
            let before = x.before.as_ref();
            FeatureLine {
                name: name(x),
                href: href.as_deref(),
                share: *share,
                change: change(
                    before.and_then(|p| p.share_before),
                    before.and_then(|p| p.share_change.as_ref()),
                ),
                finished: match x.success_rate {
                    _ if x.success_unseen => Finished::NotSent,
                    None => Finished::NoEndStep,
                    Some(r) => Finished::Share(
                        r,
                        change(
                            before.and_then(|p| p.finished_before),
                            before.and_then(|p| p.finished_change.as_ref()),
                        ),
                    ),
                },
                detail: detail(b, x, total),
            }
        })
        .collect();
    let declared = b.features.iter().filter(|x| x.declared).count();
    html! {
        section.card.home-card aria-labelledby="use-h" {
            div.title-row {
                h2 id="use-h" { "What people use" } // no_detail: the link beside it and each line open their pages
                (crate::glossary::bubble("about-use", "What people use", html! { "Share of people who used each one, and share of them who finished." }))
                @if !shared() && declared > 0 {
                    a.small.mlink href=(detail_url(pid, "/features", f)) {
                        @if declared == 1 { "The feature" } @else { "All " (declared) " features" }
                    }
                }
            }
            @if b.map_version.is_none() { (no_map(p)) }
            (super::notices::compares_from(b))
            @if lines.is_empty() {
                @if b.map_version.is_some() { p.muted { "No feature was used in this period." } }
            } @else {
                @if let Some(said) = moves(b) { p { (said) } }
                (states::unread(b, BoardBlock::FeatureMoves))
                (feature_lines(&lines))
            }
        }
    }
}
