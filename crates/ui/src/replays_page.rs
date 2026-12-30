//! The list of the recorded sessions (#1390): who, what happened as a line
//! drawn by the server, what they used and how it ended. The player is in
//! `manage.rs`.

use openlens_engine::commands::replays::{End, Recording, Replays, Show, Used};
use openlens_replay::View;

use super::*;
use crate::draw::{percent, ratio};
use crate::list_cells::{Column, and_list, count_of, names, said_cell, search_box};
use crate::replay_story::when;
use crate::rows::{Choice, filter_pill, line_title, link_line, pills, show_more};

/// What the Replays page shows.
#[derive(Debug, Clone, Copy)]
pub struct ReplaysView<'a> {
    /// The recordings.
    pub read: &'a Replays,
    /// The choice of the address, none when it has none.
    pub show: Option<&'a str>,
    /// Only this person's.
    pub who: Option<&'a str>,
    /// Part of a person's id or of a page's address.
    pub search: &'a str,
    /// The order and the least activity asked for (#404).
    pub view: View,
    /// It starts after the latest ones.
    pub older: bool,
    /// Why this share of the sessions is recorded (#327).
    pub rate: &'a openlens_engine::ReplayRate,
}

/// The closest two dots of a line may be, as a share of the longest line.
/// Closer, they would touch: at most 26 dots are drawn.
const APART: f64 = 0.04;

/// A part of the address that can change.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Own {
    Who,
    Search,
    Sort,
    Active,
    Show,
}

impl ReplaysView<'_> {
    /// What the address holds beside the filters, without `less`.
    fn own(&self, less: &[Own]) -> Vec<(&'static str, String)> {
        let minutes = self.view.min_active_secs / 60;
        let all = [
            (Own::Who, "u", self.who.map(str::to_owned)),
            (
                Own::Search,
                "search",
                Some(self.search.to_owned()).filter(|s| !s.is_empty()),
            ),
            (
                Own::Sort,
                "sort",
                self.view.by_active.then(|| "active".to_owned()),
            ),
            (
                Own::Active,
                "active",
                (minutes > 0).then(|| minutes.to_string()),
            ),
            (Own::Show, "show", self.show.map(str::to_owned)),
        ];
        all.into_iter()
            .filter(|(own, ..)| !less.contains(own))
            .filter_map(|(_, k, v)| Some((k, v?)))
            .collect()
    }

    /// The page without `less`, with `more`.
    fn href(&self, pid: &str, f: &Filters, less: &[Own], more: &[(&str, &str)]) -> String {
        let own = self.own(less);
        let mut page: Vec<(&str, &str)> = own.iter().map(|(k, v)| (*k, v.as_str())).collect();
        page.extend_from_slice(more);
        crate::explore::filtered_href(pid, "/replays", f, &page)
    }
}

/// "5:58", or "1:02:09" from an hour on.
pub(crate) fn clock(secs: i64) -> String {
    let (h, m, s) = (secs / 3600, secs % 3600 / 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// "5 min 58 s", for a reader who does not see the line.
fn spoken(secs: i64) -> String {
    let (h, m, s) = (secs / 3600, secs % 3600 / 60, secs % 60);
    let mut said = Vec::new();
    for (n, unit) in [(h, "h"), (m, "min"), (s, "s")] {
        if n > 0 {
            said.push(format!("{n} {unit}"));
        }
    }
    if said.is_empty() {
        "0 s".into()
    } else {
        said.join(" ")
    }
}

/// The dots of a session: each a place between 0 and 1, and whether an error
/// is there. `share` is its length against the longest one. Moments that
/// would touch are one dot, an error when one of them is.
fn dots(r: &Recording, share: f64) -> Vec<(f64, bool)> {
    let mut out: Vec<(f64, bool)> = Vec::new();
    for m in &r.moments {
        let at = ratio(m.ms as f64, r.secs as f64 * 1000.0) * share;
        match out.last_mut() {
            Some(last) if at - last.0 < APART => last.1 |= m.error,
            _ => out.push((at, m.error)),
        }
    }
    out
}

/// What happened in a session: a line as long as it lasted against the
/// longest one shown, with a dot at each moment. Its sentence counts them
/// all.
fn drawing(r: &Recording, longest: i64) -> Markup {
    let share = ratio(r.secs as f64, longest as f64);
    let (errors, struggles) = r.tally.map_or((0, 0), |t| (t.errors, t.frictions));
    let mut said = format!(
        "{}, {}",
        spoken(r.secs),
        count_of((errors + struggles) as i64, "moment", "moments")
    );
    if errors > 0 {
        said.push_str(&format!(", {}", count_of(errors as i64, "error", "errors")));
    }
    html! {
        span.ll-bar.rp-line {
            strong.num aria-hidden="true" { (clock(r.secs)) }
            svg width="100%" height="14" role="img" aria-label=(said) focusable="false" {
                line x1="0" x2=(percent(share)) y1="7" y2="7" {}
                @for (at, error) in dots(r, share) {
                    @if error { circle.err cx=(percent(at)) cy="7" r="5" {} }
                    @else { circle cx=(percent(at)) cy="7" r="3" {} }
                }
            }
        }
    }
}

/// A feature by its name in the map.
fn called(u: &Used) -> Markup {
    html! { (u.name.as_deref().unwrap_or(&u.feature)) }
}

/// The features a session used, the first three by name.
fn used(r: &Recording, unknown: bool) -> Markup {
    if r.used.is_empty() {
        let why = if unknown { "Not read" } else { "No feature" };
        return html! { span.muted { (why) } };
    }
    html! {
        @for (i, u) in r.used.iter().take(3).enumerate() { @if i > 0 { ", " } (called(u)) }
        @if r.used.len() > 3 { " and " (r.used.len() - 3) " more" }
    }
}

/// How a session ended for the features with a success event.
fn ended(r: &Recording) -> Markup {
    let of = |ends: &[End]| -> Vec<&Used> {
        let has = |u: &&Used| u.end.is_some_and(|e| ends.contains(&e));
        r.used.iter().filter(has).collect()
    };
    let not = of(&[End::NotFinished]);
    let done = of(&[End::Finished, End::FinishedAfterError]);
    match (done.is_empty(), not.is_empty()) {
        (true, true) => html! { span.muted { "Not known" } },
        (true, false) => html! { "Did not finish" },
        (false, true) if done.iter().any(|u| u.end == Some(End::FinishedAfterError)) => {
            html! { "Finished after an error" }
        }
        (false, true) => html! { "Finished" },
        (false, false) => {
            let left: Vec<Markup> = not.iter().map(|u| called(u)).collect();
            html! { "Did not finish " (and_list(&left)) }
        }
    }
}

pub(crate) const HAPPENED: Column<'static> = ("What happened", true);
pub(crate) const USED: Column<'static> = ("Used", true);
pub(crate) const ENDED: Column<'static> = ("In the end", true);

fn recording_line(pid: &str, tz: &str, r: &Recording, longest: i64, unknown: bool) -> Markup {
    let mut at = when(r.started, tz);
    if let Some(first) = at.get(..1).map(str::to_uppercase) {
        at.replace_range(..1, &first);
    }
    if let Some(b) = &r.browser {
        at = format!("{at}, {b}");
    }
    link_line(
        &format!("/p/{pid}/replays/{}", url_enc(&r.session)),
        html! {
            (line_title(&r.person, &at))
            @if r.read {
                (said_cell(HAPPENED, drawing(r, longest)))
            } @else {
                (said_cell(HAPPENED, html! { span.ll-bar { strong.num { (clock(r.secs)) } span.muted { "Not read yet" } } }))
            }
            (said_cell(USED, used(r, unknown)))
            (said_cell(ENDED, html! { span.muted { (ended(r)) } }))
        },
    )
}

/// The three choices, each with how many it holds.
fn choices(pid: &str, f: &Filters, v: &ReplaysView<'_>) -> Markup {
    let c = &v.read.counts;
    let all = [
        (
            "Something went wrong",
            "troubled",
            c.troubled,
            Show::Troubled,
        ),
        ("With an error", "errors", c.errors, Show::Errors),
        ("All", "all", c.all, Show::All),
    ]
    .map(|(label, name, n, show)| {
        let href = v.href(pid, f, &[Own::Show], &[("show", name)]);
        (label, compact(n as i64), href, v.read.show == show)
    });
    let all: Vec<Choice<'_>> = all
        .iter()
        .map(|(label, n, href, on)| Choice {
            label,
            count: Some(n),
            href,
            on: *on,
        })
        .collect();
    pills("Which sessions", &all)
}

/// What narrows the list beside its three choices, each with its cross.
fn in_use(pid: &str, f: &Filters, v: &ReplaysView<'_>) -> Markup {
    let minutes = v.view.min_active_secs / 60;
    if v.who.is_none() && v.view == View::default() {
        return html! {};
    }
    html! {
        div.pills {
            @if let Some(w) = v.who { (filter_pill(&format!("Only {w}"), &v.href(pid, f, &[Own::Who], &[]))) }
            @if v.view.by_active { (filter_pill("Most active first", &v.href(pid, f, &[Own::Sort], &[]))) }
            @if minutes > 0 { (filter_pill(&format!("More than {minutes} min active"), &v.href(pid, f, &[Own::Active], &[]))) }
        }
    }
}

/// Why nothing is listed.
fn nothing(pid: &str, f: &Filters, v: &ReplaysView<'_>) -> Markup {
    let c = &v.read.counts;
    let narrowed = v.who.is_some() || !v.search.is_empty() || v.view.min_active_secs > 0;
    if c.all > 0 {
        let word = if v.read.show == Show::Errors {
            "an error"
        } else {
            "a problem"
        };
        return html! { p.muted { "None of these sessions has " (word) " among those that were read." } };
    }
    if narrowed || f.environment != "production" {
        let every = format!("/p/{pid}/replays?show=all");
        return html! {
            p.muted { "No recorded session matches in these days. " a href=(every) { "Show every recording" } }
        };
    }
    let install = format!("/p/{pid}/settings/install");
    empty_state(
        "play",
        "No recordings yet: the SDK records sessions once a page has loaded, and they show up here within seconds.",
        Some(("Check the install", install.as_str())),
    )
}

/// The recorded sessions, newest first.
pub fn replays(p: &ProjectInfo<'_>, b: &Board, f: &Filters, v: &ReplaysView<'_>) -> Markup {
    let list = &v.read.recordings;
    let longest = list.iter().map(|r| r.secs).max().unwrap_or(0);
    let own = v.own(&[]);
    let own: Vec<(&str, &str)> = own.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let kept = v.own(&[Own::Search]);
    let kept: Vec<(&str, &str)> = kept.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let unread = v.read.unread;
    layout_in(
        "Replays",
        Some(p),
        crate::components::context_bar_kept(p.id, b, f, "/replays", &own, false),
        html! {
            (page_head(&PageHead {
                title: "Replays",
                about: Some(html! {
                    "Recorded sessions. What people type is masked. Of the filters, only the environment applies. " (rate_reason(v.rate))
                }),
                line: html! {
                    (count_of(v.read.counts.all as i64, "session", "sessions")) " recorded, last " (v.read.days) " days."
                },
                actions: crate::page_parts::more_menu("replays-more", "Order and length", html! {
                    a href=(v.href(p.id, f, &[Own::Sort], &[("sort", "active")])) { "Most active first" }
                    a href=(v.href(p.id, f, &[Own::Active], &[("active", "5")])) { "More than 5 min active" }
                }),
            }))
            section.card.rp-list {
                div.title-row {
                    h2 { "Sessions" }
                    (crate::glossary::bubble("replays-list", "this list", html! {
                        "The line is the length of the session. A dot is a moment: a click without effect, fast clicks, a correction, a step back, a search without a result, a click on the help, or an error. "
                        "How it ended is known for the features whose success event is in the map."
                    }))
                    @if !list.is_empty() {
                        p.rp-key.small.muted {
                            svg width="12" height="12" aria-hidden="true" focusable="false" { circle.err cx="6" cy="6" r="5" {} } "Error"
                            svg width="12" height="12" aria-hidden="true" focusable="false" { circle cx="6" cy="6" r="3" {} } "Struggle"
                        }
                    }
                }
                div.list-head {
                    (search_box(&format!("/p/{}/replays", p.id), "search", "Find a person or a page", v.search, f, &kept))
                    (choices(p.id, f, v))
                }
                (in_use(p.id, f, v))
                @if v.view != View::default() {
                    p.muted.small { "How long a session was active is known for the " (openlens_replay::LIST_LIMIT) " latest recordings at most: only those are in this list and in its numbers." }
                }
                @if unread > 0 {
                    p.muted.small {
                        (count_of(unread as i64, "session is", "sessions are")) " not read yet: what happened there comes once the session is over."
                    }
                }
                @if list.is_empty() {
                    (nothing(p.id, f, v))
                } @else {
                    (names("Who", &[HAPPENED, USED, ENDED]))
                    @for r in list { (recording_line(p.id, &f.tz, r, longest, !v.read.missing.is_empty())) }
                    @if let Some(next) = &v.read.next { (show_more(&v.href(p.id, f, &[], &[("cursor", next)]), "Show more")) }
                }
                @if v.older { p.small { a href=(v.href(p.id, f, &[], &[])) { "Back to the latest" } } }
            }
        },
    )
}

/// Why sessions are recorded at the current rate (#327, D-035).
fn rate_reason(r: &openlens_engine::ReplayRate) -> String {
    let budget = r.budget;
    let triggers = "plus every session with an error or a rage click";
    if r.rate < 1.0 {
        let share = pct(r.rate);
        format!(
            "{budget} recordings a day budget: {share} of yesterday's {} active people, {triggers}.",
            crate::compact(r.active_users)
        )
    } else if r.day.is_empty() {
        format!(
            "Every session is recorded until a day of activity is counted. Above {budget} active people a day, a share is recorded, {triggers}."
        )
    } else {
        format!(
            "Every session is recorded: yesterday's {} active people fit the {budget} recordings a day budget. Above it, a share is recorded, {triggers}.",
            crate::compact(r.active_users)
        )
    }
}

#[cfg(test)]
#[path = "replays_page_tests.rs"]
mod tests;
