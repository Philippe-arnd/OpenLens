//! Home (#1294): what the app is worth to its people, on one page.
//!
//! `measures`: the four measures and the chart of the one chosen;
//! `features`: what people use; `states`: what a part says when it has no
//! number; `notices`: what needs someone now, and the last line. Its other blocks went to the pages that own them (#1317), which
//! still draw them with the functions here.

use crate::page_head::{PageHead, page_head};
use crate::*;
use openlens_engine::BoardBlock;

mod agent_visitors;
mod charts;
mod features;
mod findings;
mod friction;
mod in_flight;
mod lifecycle;
mod measures;
mod notices;
mod now;
mod seen;
mod since;
mod states;
mod tasks;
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
    crate::waiting::waiting_shell("Home", p, "Computing the board…", wait, &bar)
}

/// Home (#1294): the head with the days read, then four measures and their
/// chart ([`measures`]). `open` is the measure asked for in the address
/// (`?m=`).
pub fn board(
    p: &ProjectInfo<'_>,
    b: &Board,
    f: &Filters,
    host: &str,
    open: Option<&str>,
) -> Markup {
    // A share link's reader has no app to connect, and no key to do it.
    if b.total_events == 0 && shared() {
        return layout(
            "Home",
            Some(p),
            html! {
                h1 { "Home" }
                (empty_state("board", "No data yet: this app has not sent an event.", None))
            },
        );
    }
    if b.total_events == 0 {
        return layout(
            "Home",
            Some(p),
            html! { (crate::get_started::get_started_counts(b.get_started)) (empty(p, host)) },
        );
    }
    layout_in(
        "Home",
        Some(p),
        context_bar(p.id, b, f, "", true),
        html! {
            div.board {
                (crate::get_started::get_started_counts(b.get_started))
                div {
                    (head(b, f))
                    @if let Some(e) = b.window.as_ref().and_then(|w| w.estimate.as_ref()) {
                        (crate::cost::cost_line(e))
                    }
                    (crate::cost::unavailable_note(&b.unavailable_days))
                    @if let Some(p) = &b.population { (crate::population_note(&p.note)) }
                    (notices::compares_from(b))
                    (behind_lines(b, &f.tz))
                    @if let Some(at) = b.long_computed_at.filter(|_| b.window.is_none()) {
                        (long_line(at, &["active people"], &f.tz))
                    }
                }
                @if let Some(s) = &b.since_visit { (since::strip(p.id, f, s)) }
                (notices::notices(p.id, b))
                (now::strip(p.id, f, b))
                (measures::measures(p.id, f, b, open))
                (seen::seen(b))
                (findings::findings(p.id, f, b))
                (features::features(p, f, b))
                (notices::last_line(p.id, f, b, crate::shell::waiting_in(p.id)))
                (friction::frictions(p.id, f, b))
                (in_flight::in_flight(p.id, b))
                (lifecycle::lifecycle(b))
                (visitors::visitors(b))
                (agent_visitors::agent_visitors(b))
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

/// The head: the title, how much OpenLens sees behind the ⓘ, and the days
/// read. The numbers are in the card under it.
fn head(b: &Board, f: &Filters) -> Markup {
    page_head(&PageHead {
        title: "Home",
        about: match &b.capture_coverage {
            Some(c) => Some(sees(c)),
            None => b
                .is_unread(BoardBlock::CaptureCoverage)
                .then(|| html! { "How much of the app OpenLens sees could not be read now." }),
        },
        line: html! { (line(b, f)) },
        actions: html! {},
    })
}

/// How much of the app OpenLens sees (#1099, D-241): every number of the
/// page shares it.
fn sees(c: &openlens_engine::capture_coverage::CaptureCoverage) -> Markup {
    let Some(share) = c.seen.share else {
        let why = c.why.as_deref().unwrap_or_default();
        return html! { "OpenLens cannot say how much of the app it sees. " (why) };
    };
    html! {
        "OpenLens sees about " (ranged(share, c.seen.share_range)) " of the page loads"
        @if let Some(p) = c.previous.as_ref().and_then(|p| p.share) { ", " (pct(p)) " in the period before" }
        ". The rest: blocked scripts, robots, refused consent. The numbers are as received, not corrected."
    }
}

/// "1 to 28 December. 41 people so far today." What a filter leaves out is
/// said too: a share link has no filter bar to say it.
fn line(b: &Board, f: &Filters) -> String {
    let mut said = vec![match &b.window {
        // A release is not a number of days: its label has both.
        Some(w) if w.release.is_some() => w.label.clone(),
        // With anonymous users the days are those of UTC (D-322).
        Some(w) if b.population.is_some() => days_of(w, "UTC"),
        Some(w) => days_of(w, &f.tz),
        None => "People over the last 30 days, the rest over the last 7".to_owned(),
    }];
    if shared() && f.environment != "production" {
        said.push(format!("Environment: {}", f.environment));
    }
    let only: Vec<&str> = [&f.role, &f.release]
        .into_iter()
        .filter_map(|x| x.as_deref())
        .collect();
    if !only.is_empty() {
        said.push(format!("Only {}", only.join(", ")));
    }
    if let Some(t) = &b.today {
        said.push(format!("{} so far today", measures::people(t.users)));
    }
    said.push(String::new());
    said.join(". ").trim_end().to_owned()
}

/// The days of a window in the reader's zone: "1 to 28 December".
fn days_of(w: &openlens_engine::BoardWindow, tz: &str) -> String {
    let tz: chrono_tz::Tz = tz.parse().unwrap_or(chrono_tz::UTC);
    let read = |t: &str| chrono::NaiveDateTime::parse_from_str(t, "%Y-%m-%d %H:%M").ok();
    let Some(from) = read(&w.since) else {
        return w.label.clone();
    };
    // The end is the first moment after the period, or now.
    let to = w
        .until
        .as_deref()
        .and_then(read)
        .map_or_else(chrono::Utc::now, |t| {
            (t - chrono::Duration::seconds(1)).and_utc()
        });
    let day = |t: chrono::DateTime<chrono::Utc>| t.with_timezone(&tz).date_naive().to_string();
    crate::page_head::days_read(&day(from.and_utc()), &day(to))
}

#[cfg(test)]
mod features_tests;
#[cfg(test)]
mod findings_tests;
#[cfg(test)]
mod measures_tests;
#[cfg(test)]
mod moved_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod unread_tests;
