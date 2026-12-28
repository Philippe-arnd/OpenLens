//! What people use most (#618, #1059): the five most used features, each
//! with its share of the active users, its curve over the window and the
//! days before it, its change against the days before and the first
//! signal the engine derives from the insights (`Board::feature_signals`);
//! beside it, the most done tasks (the features with a success event)
//! and how often they succeed. Every length is an SVG attribute (the CSP
//! forbids `style`).

use crate::*;
use openlens_engine::{FeatureCurve, FeatureUse};

/// How many features the list shows.
const TOP: usize = openlens_engine::board_curves::FEATURES;

/// How many tasks the card shows.
const TASKS: usize = 4;

/// A share with no decimal: "81%".
fn share(r: f64) -> String {
    format!("{:.0}%", r * 100.0)
}

/// The map health finding for a success event that fires on entry.
fn on_entry_finding(pid: &str, key: &str) -> String {
    format!(
        "/p/{pid}/features#{}",
        crate::features::finding_anchor("success_always", Some(key))
    )
}

/// A feature's users in the window against the days before: "↑ 6%",
/// "Steady" within 5 %, "2× more", "New"; nothing to compare with
/// without a window.
fn change(users: Option<(i64, i64)>) -> Markup {
    let Some((now, before)) = users else {
        return html! { span.muted { "—" } };
    };
    let (tone, text) = if before <= 0 {
        if now > 0 {
            ("good", "New".to_owned())
        } else {
            ("flat", "—".to_owned())
        }
    } else {
        let r = now as f64 / before as f64;
        let d = (r - 1.0) * 100.0;
        if r >= 2.0 {
            ("good", format!("{r:.0}× more"))
        } else if d.abs() < 5.0 {
            ("flat", "Steady".to_owned())
        } else if d > 0.0 {
            ("good", format!("↑ {d:.0}%"))
        } else {
            ("bad", format!("↓ {:.0}%", -d))
        }
    };
    html! { span class={ "delta " (tone) } { (text) } }
}

/// "Used by this week" for the default window, else "Used by".
fn used_by(b: &Board) -> &'static str {
    match &b.window {
        Some(w) if w.days == 7 && w.release.is_none() && w.until.is_none() => "Used by this week",
        _ => "Used by",
    }
}

/// A feature's curve, with the window's releases marked.
fn curve(b: &Board, c: Option<&FeatureCurve>) -> Markup {
    let (Some(curves), Some(c)) = (&b.curves, c) else {
        return html! {};
    };
    let days: Vec<&str> = curves.series.iter().map(|d| d.day.as_str()).collect();
    let marks: Vec<usize> = super::charts::release_days(&days, super::charts::window_releases(b))
        .into_iter()
        .map(|(i, _)| i)
        .collect();
    let points: Vec<Option<f64>> = c.daily.iter().map(|n| Some(*n as f64)).collect();
    super::charts::sparkline(&points, &marks, 110.0, 24.0)
}

/// The section: the list and the tasks side by side.
pub(super) fn features(pid: &str, f: &Filters, b: &Board) -> Markup {
    // Adoption is over the active users of the same period: the last 30
    // days (MAU), or the board's window (D-161, D-060).
    let active = b
        .window
        .as_ref()
        .map_or(b.users.mau, |w| w.current.users)
        .max(1);
    // The engine's order (most users first), as its curves were read.
    let top: Vec<(&FeatureUse, Vec<openlens_engine::Signal>)> = b
        .features
        .iter()
        .filter(|x| x.users > 0)
        .take(TOP)
        .map(|x| (x, b.feature_signals(x)))
        .collect();
    // The declared features nobody used: named under the list, with the
    // engine's words for it.
    let unused: Vec<&FeatureUse> = b
        .features
        .iter()
        .filter(|x| x.declared && x.uses == 0)
        .collect();
    let unused_label = unused.first().and_then(|x| {
        b.feature_signals(x)
            .into_iter()
            .find(|s| s.label.starts_with("Not used"))
            .map(|s| s.label)
    });
    let curve_of = |key: &str| {
        b.curves
            .as_ref()
            .and_then(|c| c.features.iter().find(|x| x.key == key))
    };
    html! {
        section.stack aria-labelledby="use-h" {
            div.section-head {
                h2 id="use-h" { "What people use most" } // no_detail: the link beside it and each row open their pages
                @if !shared() && !b.features.is_empty() {
                    a.small href=(detail_url(pid, "/features", f)) {
                        "All features"
                    }
                }
            }
            div.use {
                div.card.table-card {
                    @if top.is_empty() {
                        p.muted.pad { "No feature has been used yet. Features come from " code { "data-feature" } " attributes and the feature map." }
                    } @else {
                        div.scroll { table.stacked {
                            thead { tr {
                                th scope="col" { "Feature" }
                                th scope="col" { (used_by(b)) }
                                th scope="col" { (curve_days(b)) }
                                th.num scope="col" { "vs before" }
                                th scope="col" { "Worth knowing" }
                            } }
                            tbody {
                                @for (i, (x, signals)) in top.iter().enumerate() {
                                    @let adoption = x.users as f64 / active as f64;
                                    @let c = curve_of(&x.key);
                                    tr {
                                        th scope="row" {
                                            span.muted.num { (i + 1) ". " }
                                            (feature_link(pid, &x.key, x.name.as_deref().unwrap_or(&x.key), x.declared, f))
                                        }
                                        td title={ (compact(x.users)) (if x.users == 1 { " user" } else { " users" }) } {
                                            (super::charts::bar_with(adoption, &format!("{} · {}", share(adoption), compact(x.users))))
                                        }
                                        td { (curve(b, c)) }
                                        td.num { (change(c.map(|c| (c.now, c.before)))) }
                                        td {
                                            @if let Some(s) = signals.first() {
                                                span class={ "tag tone-" (s.tone) } { (s.label) }
                                            }
                                        }
                                    }
                                }
                            }
                        } }
                        p.muted.small.pad {
                            "Of the " (compact(active)) " users active " (super::period(b, "in the last 30 days")) "."
                        }
                    }
                    @if let Some(label) = &unused_label {
                        p.muted.small.pad {
                            (label) ": "
                            @for (i, x) in unused.iter().enumerate() {
                                @if i > 0 { ", " }
                                (feature_link(pid, &x.key, x.name.as_deref().unwrap_or(&x.key), x.declared, f))
                            }
                            "."
                        }
                    }
                }
                (tasks(pid, f, b))
            }
        }
    }
}

/// The curve column's header: the days it spans.
fn curve_days(b: &Board) -> String {
    b.curves.as_ref().map_or_else(
        || "Curve".to_owned(),
        |c| format!("{} days", c.series.len()),
    )
}

/// Whether `x` is a task the card can count: declared, with a success
/// event reached, and not one that fires on entry (#612).
fn is_task(x: &FeatureUse) -> bool {
    x.declared && x.users > 0 && x.completed_users > 0 && !x.success_on_entry()
}

/// Most done tasks: the features with a success event, by success events
/// reached, with the share of their users who reached it. A success
/// that fires on entry is no task (#612): it is named apart, with its
/// Map health finding.
fn tasks(pid: &str, f: &Filters, b: &Board) -> Markup {
    let mut done: Vec<&FeatureUse> = b.features.iter().filter(|x| is_task(x)).collect();
    done.sort_by_key(|x| std::cmp::Reverse(x.completed));
    done.truncate(TASKS);
    let on_entry: Vec<&FeatureUse> = b
        .features
        .iter()
        .filter(|x| x.users > 0 && x.success_on_entry())
        .collect();
    html! {
        div.card.pad.tasks {
            div.section-head {
                h3 { "Most done tasks" }
                @if !done.is_empty() { span.small.muted { "Succeed" } }
            }
            @if done.is_empty() {
                p.muted.small { "No task done yet: a task is a feature with a success event in the feature map." }
            }
            @for x in &done {
                @let rate = (x.completed_users as f64 / x.users as f64).min(1.0);
                @let name = x.name.as_deref().unwrap_or(&x.key);
                @let row = html! {
                    b { (name) }
                    span.small.muted.num { (compact(x.completed)) " done" }
                    span class={ "delta " (if rate >= 0.8 { "good" } else { "warn" }) }
                        title=[b.task_time(&x.key).map(|t| format!("Task time: median {}, p90 {}", duration(t.median_secs), duration(t.p90_secs)))] {
                        (share(rate))
                    }
                };
                @if shared() { div.task { (row) } }
                @else { a.task href=(detail_url(pid, &format!("/features/{}", url_enc(&x.key)), f)) { (row) } }
            }
            @for x in &on_entry {
                p.small.muted {
                    @if shared() { (x.name.as_deref().unwrap_or(&x.key)) }
                    @else { a href=(on_entry_finding(pid, &x.key)) { (x.name.as_deref().unwrap_or(&x.key)) } }
                    " is not counted: its success event fires on entry, so every user reaches it."
                }
            }
            @if !done.is_empty() {
                p.small.muted { "Done counts everyone, visitors included. Succeed is the share of the feature's users." }
            }
            @if !shared() {
                p.small {
                    a href=(detail_url(pid, "/features", f)) { "All tasks" }
                    " · "
                    a href=(detail_url(pid, "/flows?to=success", f)) { "Paths to success" }
                }
            }
        }
    }
}
