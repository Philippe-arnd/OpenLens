//! What the Features page shows from the board (#1317): the features that
//! nobody used, and the most done tasks, the features with a success event,
//! with how often they succeed.

use crate::*;
use openlens_engine::FeatureUse;

/// How many tasks the card shows.
const TASKS: usize = 4;

/// The map health finding for a success event every user reaches.
fn always_finding(pid: &str, key: &str) -> String {
    format!(
        "/p/{pid}/map#{}",
        crate::features::finding_anchor("success_always", Some(key))
    )
}

/// The declared features nobody used, where the map does not expect it, with
/// the engine's words for it; nothing when each was used.
pub(crate) fn unused(pid: &str, f: &Filters, b: &Board) -> Markup {
    let unused: Vec<(&FeatureUse, &str)> = b
        .features
        .iter()
        .filter_map(|x| Some((x, b.not_used(x)?)))
        .collect();
    html! {
        @if let Some((_, label)) = unused.first() {
            p.muted.small {
                (label) ": "
                @for (i, (x, _)) in unused.iter().enumerate() {
                    @if i > 0 { ", " }
                    (feature_link(pid, &x.key, x.name.as_deref().unwrap_or(&x.key), x.declared, f))
                }
                "."
            }
        }
    }
}

/// Whether `x` is a task the card can count: declared, with a success
/// event reached.
fn is_task(x: &FeatureUse) -> bool {
    x.declared && x.users > 0 && x.completed_users > 0
}

/// Most done tasks: the features with a success event, by success events
/// reached, with the share of their users who reached it. A success
/// every user reaches may fire on entry (#612): it is said under the
/// list, with its Map health finding, and the reader knows which.
pub(crate) fn tasks(pid: &str, f: &Filters, b: &Board) -> Markup {
    let mut done: Vec<&FeatureUse> = b.features.iter().filter(|x| is_task(x)).collect();
    done.sort_by_key(|x| std::cmp::Reverse(x.completed));
    done.truncate(TASKS);
    let always: Vec<&FeatureUse> = done
        .iter()
        .copied()
        .filter(|x| x.success_always())
        .collect();
    html! {
        section.card.wide.tasks aria-labelledby="tasks-h" {
            div.section-head {
                h2 id="tasks-h" { "Most done tasks" } // no_detail: each task opens its feature
                @if !done.is_empty() { span.small.muted { "Succeed" } }
            }
            @if done.is_empty() {
                p.muted.small { "No task done yet: a task is a feature with a success event in the feature map." }
            }
            @for x in &done {
                @let rate = x.success_rate.unwrap_or(0.0);
                @let name = x.name.as_deref().unwrap_or(&x.key);
                @let row = html! {
                    b { (name) }
                    span.small.muted.num { (compact(x.completed)) " done" }
                    span class="delta flat" { (pct(rate)) }
                };
                @if shared() { div.task { (row) } }
                @else { a.task href=(detail_url(pid, &format!("/features/{}", url_enc(&x.key)), f)) { (row) } }
            }
            @for x in &always {
                p.small.muted {
                    @if shared() { (x.name.as_deref().unwrap_or(&x.key)) }
                    @else { a href=(always_finding(pid, &x.key)) { (x.name.as_deref().unwrap_or(&x.key)) } }
                    ": every user reached its success event. Check that it does not fire on entry."
                }
            }
            @if !done.is_empty() {
                p.small.muted { "Done counts everyone, visitors included. Succeed is the share of the feature's users." }
            }
            @if !shared() {
                p.small {
                    a href=(detail_url(pid, "/flows?to=success", f)) { "Paths to success" }
                }
            }
        }
    }
}
