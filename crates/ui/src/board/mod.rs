//! The Focus board (#543: the v2 layout) and its sections.
//!
//! `now`: the status strip, "Production right now" (#614); `focus`: what
//! to focus on (the lead insight, the ranked list); `tiles`: the
//! outcomes (#616); `lifecycle`: the stages from visitor to retained
//! (#708); `visitors`: the anonymous traffic per entry page and channel
//! (#709); `charts`: active users per day and the retention line;
//! `features`: the Features table (#618). The other cards left for
//! the pages that own them (#620): Web Vitals for Pages, the release table
//! for Releases, paths to value for Feature flow, funnels and journeys for
//! each feature's page, flag cohorts for Flags, role gaps and the roles ×
//! features matrix for the Feature map, revenue for its tile's page.

use crate::*;

mod charts;
mod features;
mod focus;
mod in_flight;
mod lead;
mod lifecycle;
mod now;
mod tiles;
mod visitors;

pub(crate) use charts::{bar_with, barcell, tenth};
pub(crate) use focus::{Side, compare};
// The board's deltas, also on the Releases page (#549).
pub(crate) use tiles::{Kpi, delta, delta_mark, kpi_tile};

/// The board page before its content (#301): the layout and a waiting
/// panel, sent while a cold board is computed. `wait`: the seconds the
/// board took to compute last time, when known (D-073). The content
/// follows the panel in the same `<main>`, and the panel hides itself then
/// (`.board-waiting:not(:last-child)` in `app.css`; no script).
pub fn board_shell(p: &ProjectInfo<'_>, wait: Option<u64>) -> Markup {
    crate::waiting::waiting_shell("Focus board", p, "Computing the board…", wait)
}

/// The Focus board (#543, #588): the page head, the status strip
/// (#614), what to focus on, the outcomes (#616), active users and in
/// flight side by side, the Features table (#618) and the retention line
/// (#619); nothing else (#620). `plain`: optional plain-language `(title, next step)` per
/// insight (same order), shown instead of the original, which stays as
/// the tooltip.
pub fn board(
    p: &ProjectInfo<'_>,
    b: &Board,
    f: &Filters,
    host: &str,
    plain: &[(String, String)],
    revenue: Option<&openlens_engine::Revenue>,
    marks: &[Mark],
) -> Markup {
    if b.total_events == 0 {
        return layout(
            "Focus board",
            Some(p),
            html! { (crate::get_started::get_started_counts(b.get_started)) (empty(p, host)) },
        );
    }
    let scope = match (&f.role, &f.release) {
        (Some(r), Some(v)) => format!("{r} · {v}"),
        (Some(r), None) => r.clone(),
        (None, Some(v)) => v.clone(),
        (None, None) => "everyone".into(),
    };
    layout_in(
        "Focus board",
        Some(p),
        context_bar(p.id, b, f, "", true),
        html! {
            div.board {
                (crate::get_started::get_started_counts(b.get_started))
                div.page-head {
                    div {
                        h1 { "Focus board" }
                        (subtitle(p.id, b, f, &scope))
                        @if let Some(e) = b.window.as_ref().and_then(|w| w.estimate.as_ref()) {
                            (crate::cost::cost_line(e))
                        }
                        (crate::cost::unavailable_note(&b.unavailable_days))
                    }
                    @if !shared() {
                        div.actions {
                            // The setup once its required steps are done
                            // (#1028 B6): a chip to the checklist.
                            @if let (Some((d, t)), Some((done, total))) = (b.setup, b.setup_steps) {
                                @if t > 0 && d == t {
                                    (crate::project_settings::steps_chip(done, total, &format!("/p/{}/setup", url_enc(p.id))))
                                }
                            }
                            a.btn href={ "/p/" (p.id) "/digest" } { "This week vs last" }
                            a.btn href=(detail_url(p.id, "/breakdown?by=role", f)) { "Break down" }
                        }
                    }
                }
                (now::strip(p.id, f, b))
                (focus::focus(p.id, f, b, plain))
                (tiles::outcomes(p.id, f, b, revenue))
                (lifecycle::lifecycle(b))
                (visitors::visitors(b))
                div.split {
                    (charts::active_users(p.id, f, b, marks))
                    (in_flight::in_flight(p.id, b))
                }
                (features::features(p.id, f, b))
                (charts::retention_line(p.id, f, b))
                p.muted.small.center {
                    @match b.map_version {
                        Some(v) => { "Feature map v" (v) "." }
                        None => { "No feature map yet: roles are raw and features come only from data-feature. Ask your agent to push openlens.features.yaml for sharper insights." }
                    }
                }
            }
        },
    )
}

/// What a period block covers, in a sentence: the window's label
/// (D-161, D-060), or the block's fixed window `fixed` ("last 7 days").
pub(crate) fn period(b: &Board, fixed: &str) -> String {
    let Some(w) = &b.window else {
        return fixed.to_owned();
    };
    let mut c = w.label.chars();
    c.next()
        .map_or_else(String::new, |first| first.to_lowercase().chain(c).collect())
}

/// The window's length, as "the 4 days before" says it.
pub(crate) fn days_before(w: &openlens_engine::BoardWindow) -> String {
    if w.days == 1 {
        "day".to_owned()
    } else {
        format!("{} days", w.days)
    }
}

/// The page head's one line (#588): the window and what it is compared
/// with (D-161), and for a window of time (not one release) how many
/// releases went out in it, linked to the Releases page; or what the
/// board reads without a window. The numbers are in the outcomes and the
/// active users card, not repeated here.
fn subtitle(pid: &str, b: &Board, f: &Filters, scope: &str) -> Markup {
    match &b.window {
        Some(w) => html! {
            p {
                (w.label) " in " strong { (f.environment) } ", compared with the " (days_before(w)) " before."
                @if w.release.is_none() {
                    " " (releases_in_period(pid, f, w))
                }
                @if scope != "everyone" { " Only " strong { (scope) } "." }
            }
        },
        None => html! {
            p { "What " (scope) " did " (period(b, "lately")) " in " strong { (f.environment) } "." }
        },
    }
}

/// "3 releases in this period", linked to the environment's Releases page
/// (none on a share link): the releases marked on the daily chart
/// (D-161).
fn releases_in_period(pid: &str, f: &Filters, w: &openlens_engine::BoardWindow) -> Markup {
    let text = match w.releases_in_window.len() {
        0 => "No release in this period.".to_owned(),
        1 => "1 release in this period.".to_owned(),
        n => format!("{n} releases in this period."),
    };
    html! {
        @if shared() {
            (text)
        } @else {
            a href={ "/p/" (pid) "/releases?env=" (url_enc(&f.environment)) } { (text) }
        }
    }
}

/// The window's users against the same length before it (D-055), for
/// the active users card: "144 users, -8% against the 10 days before".
pub(crate) fn window_users(w: &openlens_engine::BoardWindow) -> String {
    let (now, before) = (w.current.users, w.previous.users);
    let change = if before == 0 {
        if now == 0 { "no change" } else { "new" }.to_owned()
    } else {
        let d = (now - before) as f64 / before as f64 * 100.0;
        format!("{}{d:.0}%", if d >= 0.0 { "+" } else { "" })
    };
    format!(
        "{} users, {change} against the {} before",
        compact(now),
        days_before(w)
    )
}

#[cfg(test)]
mod features_tests;
#[cfg(test)]
mod moved_tests;
#[cfg(test)]
mod outcomes_tests;
#[cfg(test)]
mod tests;
