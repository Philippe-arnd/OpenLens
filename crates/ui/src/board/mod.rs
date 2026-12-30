//! The Focus board (#543: the v2 layout; #1059: the v3 mockup's order)
//! and its sections.
//!
//! `since`: what changed since the viewer's last visit (#1060, D-168);
//! `now`: the status strip, "Production right now" (#614); `tiles`: is
//! the product getting better, the outcomes with their curves (#616);
//! `findings`: what the owner and their agent concluded, and when (#1148,
//! D-212); `features`: what people use most and the most done tasks (#618,
//! #1059); `friction`: the frictions of the recorded sessions (#1060);
//! `seen`: the share of the pages served that a browser reported (#1099);
//! `charts`: the daily curves and the Trends card;
//! `in_flight`: what is in progress (#617); `lifecycle`: the stages from
//! visitor to retained (#708); `visitors`: the anonymous traffic per
//! entry page and channel (#709); `agent_visitors`: the sessions by
//! agents (#1094). The other cards left for the pages that
//! own them (#620): Web Vitals for Pages, the release table for Releases,
//! paths to value for Feature flow, funnels, journeys and task times
//! (#1198) for each feature's page, the weekly cohorts for Retention, flag
//! cohorts for Flags, role gaps and the roles × features matrix for the
//! Feature map, revenue for its tile's page.

use crate::*;
use openlens_engine::BoardBlock;

mod agent_visitors;
mod charts;
mod features;
mod findings;
mod friction;
mod in_flight;
mod lifecycle;
mod now;
mod seen;
mod since;
mod tiles;
mod visitors;

pub(crate) use charts::{bar_with, barcell, tenth};
// The board's deltas, also on the Releases page (#549).
pub(crate) use tiles::{Kpi, delta, delta_mark, kpi_tile, relative};

/// The board page before its content (#301): the layout and a waiting
/// panel, sent while a cold board is computed. `wait`: the seconds the
/// board took to compute last time, when known (D-073). The content
/// follows the panel in the same `<main>`, and the panel hides itself then
/// (`.board-waiting:not(:last-child)` in the stylesheet; no script).
pub fn board_shell(p: &ProjectInfo<'_>, wait: Option<u64>, f: &Filters) -> Markup {
    let bar = crate::waiting::ShellFilters {
        filters: f,
        path: "",
        page: &[],
        with_period: true,
    };
    crate::waiting::waiting_shell("Focus board", p, "Computing the board…", wait, &bar)
}

/// The Focus board (#543, #588, #1059): the page head, the status strip
/// (#614), the outcomes with their curves (#616), the findings (#1148),
/// what people use most (#618), the frictions, the Trends card and in
/// flight side by side, the lifecycle, the visitors and a link to the
/// weekly cohorts (#619); nothing else (#620).
pub fn board(
    p: &ProjectInfo<'_>,
    b: &Board,
    f: &Filters,
    host: &str,
    revenue: Option<&openlens_engine::Revenue>,
    marks: &[Mark],
) -> Markup {
    // A share link's reader has no app to connect, and no key to do it.
    if b.total_events == 0 && shared() {
        return layout(
            "Focus board",
            Some(p),
            html! {
                h1 { "Focus board" }
                (empty_state("board", "No data yet: this app has not sent an event.", None))
            },
        );
    }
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
                        (unread_note(b))
                        @if let Some(p) = &b.population { (crate::population_note(&p.note)) }
                        (behind_lines(b, &f.tz))
                        @let which = long_numbers(b, revenue.is_some());
                        @if let Some(at) = b.long_computed_at.filter(|_| !which.is_empty()) {
                            (long_line(at, &which, &f.tz))
                        }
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
                @if let Some(s) = &b.since_visit { (since::strip(p.id, f, s)) }
                (now::strip(p.id, f, b))
                @if !shared() { (crate::rules_page::stopped_notice(p.id, b.alerts.as_ref().map_or(0, |a| a.stopped_alerts))) }
                (tiles::outcomes(p.id, f, b, revenue))
                (findings::findings(p.id, f, b))
                (features::features(p.id, f, b))
                (friction::frictions(p.id, f, b))
                div.split {
                    (charts::trends(p.id, b, marks))
                    (in_flight::in_flight(p.id, b))
                }
                (lifecycle::lifecycle(b))
                (visitors::visitors(b))
                (agent_visitors::agent_visitors(b))
                @if !shared() {
                    p.small { a href=(detail_url(p.id, "/retention", f)) { "Do they come back? The weekly cohorts →" } }
                }
                p.muted.small.center {
                    @match b.map_version {
                        Some(v) => { "Feature map v" (v) "." }
                        None => { "No feature map yet: roles are raw and features come only from data-feature. Ask your agent to push openlens.features.yaml to name them and to follow tasks." }
                    }
                }
            }
        },
    )
}

/// Whether this page leaves out the numbers that come from the people
/// measured in detail alone: on a share link, when they are too few. The
/// note under the title says so.
fn few_people(b: &Board) -> bool {
    shared() && b.population.as_ref().is_some_and(|p| p.few())
}

/// What is read beside the board and could not be (D-281). A share link's
/// board shows neither, so it does not say it either.
fn unread_beside(b: &Board) -> openlens_engine::UnreadBeside {
    if shared() {
        openlens_engine::UnreadBeside::default()
    } else {
        b.unread_beside
    }
}

/// The blocks that could not be read (D-269), by the names the board gives
/// them, and why: never to someone without an account.
fn unread_note(b: &Board) -> Markup {
    let mut named: Vec<String> = b
        .unread
        .iter()
        .map(|u| {
            let name = block_name(u.block);
            if shared() {
                name.to_owned()
            } else {
                format!("{name} ({})", u.reason.words())
            }
        })
        .collect();
    let beside = unread_beside(b);
    for (name, unread) in [
        ("active accounts", beside.accounts),
        ("revenue", beside.revenue),
    ] {
        if unread {
            let why = openlens_engine::UnreadReason::Error.words();
            named.push(format!("{name} ({why})"));
        }
    }
    html! {
        @if !named.is_empty() {
            p.notice role="status" {
                (icon("alert")) " Could not be read now: " (named.join(", "))
                ". The other numbers are not affected."
            }
        }
    }
}

fn block_name(block: BoardBlock) -> &'static str {
    match block {
        BoardBlock::Vitals => "Web Vitals",
        BoardBlock::Performance => "performance",
        BoardBlock::Curves => "daily curves",
        BoardBlock::Movement => "who is new, back or gone",
        BoardBlock::FeatureMoves => "what changed in the features",
        BoardBlock::TopErrors => "the most frequent errors",
        BoardBlock::Lifecycle => "lifecycle",
        BoardBlock::Visitors => "visitors",
        BoardBlock::Mood => "how people feel",
        BoardBlock::Plans => "upgrades",
        BoardBlock::Server => "key actions and server requests",
        BoardBlock::CaptureCoverage => "share of the pages seen",
        BoardBlock::Churn => "churn rate",
        BoardBlock::FlagCohorts => "sessions with each flag",
        BoardBlock::AgentVisitors => "sessions by agents",
        BoardBlock::Detail => "what is computed on demand",
    }
}

/// When the numbers of `b` were computed, for a board that is behind its
/// data, and why it could not be computed since (D-313): never to someone
/// without an account.
pub(crate) fn behind_lines(b: &Board, tz: &str) -> Markup {
    html! {
        @if let Some(at) = b.computed_at { (computed_line(at, tz)) }
        @if let Some(why) = b.refresh_failed.filter(|_| !shared()) {
            p.notice role="status" {
                (icon("alert")) " These numbers could not be computed again: " (why.words())
                ". OpenLens tries again later."
            }
        }
    }
}

/// When the numbers were computed, in the reader's zone `tz`, for a board
/// that is behind its data (D-264).
fn computed_line(at: chrono::DateTime<chrono::Utc>, tz: &str) -> Markup {
    html! {
        p.muted.small { "Numbers from " (clock(at, tz)) ". Newer events are added in the background." }
    }
}

/// When the long numbers of a page were counted, in the reader's zone `tz`,
/// when that was before the others (D-266): those named in `which`, of which
/// `at` is the oldest, or all the page shows.
pub(crate) fn long_line(at: chrono::DateTime<chrono::Utc>, which: &[&str], tz: &str) -> Markup {
    html! {
        p.muted.small {
            "Numbers from " (clock(at, tz))
            @if !which.is_empty() { " or later for " (which.join(", ")) }
            ". Newer events are added within the hour."
        }
    }
}

/// The hour of `at` in `tz`. A shared page says which zone that is: its
/// reader did not choose it.
fn clock(at: chrono::DateTime<chrono::Utc>, tz: &str) -> Markup {
    let tz: chrono_tz::Tz = tz.parse().unwrap_or(chrono_tz::UTC);
    html! {
        time datetime=(at.to_rfc3339()) { (at.with_timezone(&tz).format("%H:%M")) }
        @if shared() { " " (tz.name()) }
    }
}

/// The long numbers this board shows, by the names it gives them. Its
/// active users are one without a window: those of the last 30 days.
fn long_numbers(b: &Board, revenue: bool) -> Vec<&'static str> {
    [
        ("active users", b.window.is_none()),
        ("known users", b.users.known > 0),
        ("visitors", b.visitors.is_some()),
        ("active accounts", b.accounts.is_some()),
        ("revenue", revenue),
        ("releases", !b.newest_releases.is_empty()),
    ]
    .into_iter()
    .filter_map(|(name, shown)| shown.then_some(name))
    .collect()
}

/// What a period block covers, in a sentence: the window's label
/// (D-373, D-060), or the block's fixed window `fixed` ("last 7 days").
pub(crate) fn period(b: &Board, fixed: &str) -> String {
    let Some(w) = &b.window else {
        return fixed.to_owned();
    };
    inside(&w.label)
}

/// `words` as they read inside a sentence: the first letter in lower case,
/// the rest (a release's name) as it is.
fn inside(words: &str) -> String {
    let mut c = words.chars();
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
/// with, if the data go back that far (D-373), and for a window of time
/// (not one release) how many releases went out in it, linked to the
/// Releases page; or what the board reads without a window. The numbers are in the outcomes and the
/// Trends card, not repeated here.
fn subtitle(pid: &str, b: &Board, f: &Filters, scope: &str) -> Markup {
    match &b.window {
        Some(w) => html! {
            p {
                (w.label) " in " strong { (f.environment) }
                @if w.previous.is_some() { ", compared with the " (days_before(w)) " before" } "."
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
/// (none on a share link): the releases marked on the daily curves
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

#[cfg(test)]
mod curves_tests;
#[cfg(test)]
mod features_tests;
#[cfg(test)]
mod findings_tests;
#[cfg(test)]
mod moved_tests;
#[cfg(test)]
mod outcomes_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod unread_tests;
