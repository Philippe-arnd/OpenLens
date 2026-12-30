//! One person (#222, #1405): what they did in the last days, the features
//! they use, their latest session, and the rest folded. An admin takes their
//! data out or forgets them from the title.

use openlens_engine::person_period::{Day, PersonPeriod, Used};
use openlens_engine::person_story::FirstTouch;

use super::*;
use crate::detail::{confirm_dialog, confirm_href, typed_form};
use crate::draw::{Tone, ratio};
use crate::list_cells::{Column, and_list, bar_cell, cell, count_of, fold, names};
use crate::page_head::{PageHead, days_read, page_head};
use crate::person_story::{channel, latest_card, more_facts, session_when, short_day};
use crate::rows::{line_title, link_line};
use crate::shapes::{DayMark, day_squares};

/// How many of a person's latest events their page lists (#590): the
/// rest are one link away, on the Events page filtered on them.
pub(crate) const LATEST: usize = 30;

/// The features shown before the others are folded.
const FEATURES: usize = 8;

/// What a person's page shows (#673: grouped instead of a
/// `too_many_arguments` allow).
#[derive(Clone, Copy)]
pub struct PersonPage<'a> {
    /// Their distinct id.
    pub who: &'a str,
    /// The name that the app gives them (D-451).
    pub name: Option<&'a str>,
    /// Their profile, `None` for an anonymous visitor.
    pub person: Option<&'a openlens_meta::Person>,
    /// Roles over time: (role, since).
    pub roles: &'a [(String, String)],
    /// Their recordings.
    pub replays: &'a [openlens_replay::Summary],
    /// Their latest events, newest first.
    pub events: &'a [EventRow],
    /// Plans over time: (raw plan, since), oldest first.
    pub plans: &'a [(String, String)],
    /// At risk and why, stage, first touch, latest session, features
    /// (#1063); `None` when it could not be read.
    pub story: Option<&'a openlens_engine::person_story::Story>,
    /// Their days, sessions, errors and features of the last days (#1404);
    /// `None` when they could not be read.
    pub activity: Option<&'a PersonPeriod>,
    /// Their answers to the mood check, newest first (#1120): read for an
    /// admin only, and shown to one only.
    pub mood: &'a [openlens_engine::mood_score::PersonAnswer],
}

/// Who they are in one line: "Maintainer at Acme, since 3 Nov."
fn facts(x: Option<&openlens_meta::Person>, tz: &str) -> Markup {
    let Some(x) = x else {
        return html! { "Anonymous visitor, never logged in." };
    };
    html! {
        (x.role.as_deref().unwrap_or("No role sent"))
        @if let Some(a) = x.account.as_deref().filter(|a| !a.is_empty()) { " at " (a) }
        ", since " (short_day(x.signed_up.as_deref().unwrap_or(&x.first_seen), tz)) "."
    }
}

/// One number of the first card, what it counts above and a note under it.
fn number(label: &str, value: Markup, note: Markup) -> Markup {
    html! {
        div {
            dt { (label) }
            dd { strong.num { (value) } }
            @if !note.0.is_empty() { dd.muted.small { (note) } }
        }
    }
}

/// Where they first came from.
fn came_from(t: Option<&FirstTouch>) -> Markup {
    let Some(t) = t else {
        return number("Came from", html! { "Not known" }, html! {});
    };
    let site = t.host.as_ref().or(t.source.as_ref());
    number(
        "Came from",
        html! { span.p-word { (channel(&t.channel)) } },
        html! { @if let Some(h) = site { (h) } },
    )
}

/// Where their errors happened: "on Checkout and Search".
fn errors_on(a: &PersonPeriod) -> Markup {
    let on: Vec<Markup> = a
        .errors
        .iter()
        .take(3)
        .map(|e| html! { @match &e.name { Some(n) => (n), None => "no feature" } })
        .collect();
    html! {
        @if a.sessions_with_errors > 0 && !on.is_empty() {
            "on " (and_list(&on)) @if a.errors.len() > on.len() { " and others" }
        }
    }
}

/// What happened on a day, in words.
fn day_word(d: &Day) -> &'static str {
    match d.active {
        Some(true) => "came",
        Some(false) => "did not come",
        None => "not known any more",
    }
}

/// One mark per day, and the same days as a table.
fn squares(days: &[Day], said: &str) -> Markup {
    let marks: Vec<DayMark> = days
        .iter()
        .map(|d| match d.active {
            Some(true) => DayMark::Came,
            Some(false) => DayMark::Away,
            None => DayMark::NoData,
        })
        .collect();
    let (Some(first), Some(last)) = (days.first(), days.last()) else {
        return html! {};
    };
    html! {
        div.p-days {
            (day_squares(&format!("Active on {said}"), &marks))
            p.small.muted aria-hidden="true" {
                span { (days_read(&first.day, &first.day)) }
                @if days.len() > 1 { span { (days_read(&last.day, &last.day)) } }
            }
        }
        details.as-table {
            summary.small.muted { "Show as a table" }
            ul { @for d in days { li { strong { (days_read(&d.day, &d.day)) } ": " (day_word(d)) } } }
        }
    }
}

/// The first card: how often they came, and how it went.
fn in_short(v: &PersonPage<'_>) -> Markup {
    let touch = v.story.and_then(|s| s.first_touch.as_ref());
    html! {
        section.card aria-labelledby="p-short" {
            h2 #p-short { "In short" }
            @match v.activity {
                None => {
                    p.muted { "Their days could not be read now: try again in a moment." }
                    @if v.story.is_some() { dl.p-facts { (came_from(touch)) } }
                }
                Some(a) => {
                    @let came = a.days.iter().filter(|d| d.active == Some(true)).count();
                    @let of = count_of(a.days.len() as i64, "day", "days");
                    @if let Some(why) = a.one_day { p.muted { (why) } }
                    dl.p-facts {
                        (number("Days active", html! { (came) }, html! { "of " (of) }))
                        (number("Sessions", html! { (compact(a.sessions)) }, html! {}))
                        (number("Sessions with errors", html! { (compact(a.sessions_with_errors)) }, errors_on(a)))
                        (came_from(touch))
                    }
                    (squares(&a.days, &format!("{came} of {of}")))
                }
            }
        }
    }
}

const BEFORE: Column<'static> = ("Before", false);

/// One feature: its uses now with a bar, and in as many days before.
fn feature_line(pid: &str, u: &Used, most: i64) -> Markup {
    let note = u
        .not_since
        .as_ref()
        .map(|r| format!("Not since {r}"))
        .unwrap_or_default();
    let href = format!("/p/{pid}/features/{}", url_enc(&u.key));
    let share = ratio(u.uses as f64, most as f64);
    link_line(
        &href,
        html! {
            (line_title(&u.name, &note))
            (bar_cell("Times used", &compact(u.uses), share, Tone::Use))
            (cell(BEFORE, html! { @match u.before { Some(n) => span.num { (compact(n)) }, None => span.muted { "Not known" } } }))
        },
    )
}

/// The second card: what they use, most used first.
fn what_they_use(pid: &str, activity: Option<&PersonPeriod>) -> Markup {
    let used = activity.map(|a| a.features.as_slice()).unwrap_or_default();
    let most = used.iter().map(|u| u.uses).max().unwrap_or(0);
    let (shown, rest) = used.split_at(used.len().min(FEATURES));
    html! {
        section.card aria-labelledby="p-features" {
            div.title-row {
                h2 #p-features { "What this person uses" }
                @if let Some(a) = activity.filter(|_| !used.is_empty()) {
                    (crate::glossary::bubble("p-features-about", "this list", html! {
                        "Times used, " (days_read(&a.period.from, &a.period.to)) ", and in as many days before."
                    }))
                }
            }
            @match activity {
                None => p.muted { "Their features could not be read now." },
                Some(_) if used.is_empty() => p.muted { "No feature used in these days, or no feature map yet." },
                Some(a) => {
                    (names("Feature", &[("Times used", true), BEFORE]))
                    @for u in shown { (feature_line(pid, u, most)) }
                    @if !rest.is_empty() {
                        details.p-rest {
                            summary { (count_of(rest.len() as i64, "other feature", "other features")) }
                            @for u in rest { (feature_line(pid, u, most)) }
                        }
                    }
                    @if a.releases_unread { p.muted.small { "The releases could not be read now." } }
                    @if !a.unavailable_days.is_empty() {
                        p.muted.small { (count_of(a.unavailable_days.len() as i64, "day is", "days are")) " not counted here: the events are gone, and they were counted with another feature map." }
                    }
                }
            }
        }
    }
}

/// The third card: their latest recorded session.
fn latest_session(pid: &str, v: &PersonPage<'_>, tz: &str) -> Markup {
    let recordings = v.replays.len();
    let latest = v.story.and_then(|s| s.latest.as_ref());
    // Beside the button that watches the session, or alone under the text.
    let all = html! {
        @if recordings > 0 {
            a.btn.ghost href={ "/p/" (pid) "/replays?u=" (url_enc(v.who)) } aria-label={ "All " (count_of(recordings as i64, "recording", "recordings")) } { "All " (recordings) }
        }
    };
    html! {
        section.card aria-labelledby="p-latest" {
            div.flow-top {
                h2 #p-latest { "Latest session" }
                @if let Some(l) = latest { span.muted { (session_when(l, tz)) } }
            }
            @match latest {
                Some(l) => (latest_card(pid, l, tz, &all)),
                None => {
                    p.muted { (if v.story.is_some() { "No recorded session in the last 14 days. Recordings are kept 30 days." } else { "Their latest session could not be read now." }) }
                    (all)
                }
            }
        }
    }
}

/// The rest: plan and stage, roles, recordings, errors, their answers to the
/// mood check for an admin, and their latest events.
fn more(pid: &str, v: &PersonPage<'_>, tz: &str, admin: bool) -> Markup {
    let PersonPage {
        who,
        person,
        roles,
        replays,
        events,
        plans,
        story,
        mood,
        ..
    } = *v;
    let errors: Vec<&EventRow> = events
        .iter()
        .filter(|e| openlens_engine::family(&e.event) == "error")
        .collect();
    let tf = |t: &str| local_time(t, tz, false);
    let all_events = format!("/p/{pid}/events?person={}&days=90", url_enc(who));
    html! {
        (more_facts(story, plans, person.and_then(|x| x.plan.as_deref()), tz))
        div.kpis {
                section.card.mini aria-labelledby="p-role" {
                    h2 #p-role { (icon("users")) "Role over time" }
                    @if roles.is_empty() { p.empty-line { "No role sent yet." } }
                    @else { ul { @for (r, since) in roles { li { span.tag.tone-accent { (r) } " since " (tf(since)) } } } }
                }
                section.card.mini aria-labelledby="p-rec" {
                    h2 #p-rec { (icon("play")) "Recordings" @if !replays.is_empty() { " " span.tag.tone-info { (replays.len()) } } }
                    @if replays.is_empty() { p.empty-line { "No recorded session." } }
                    @else { ul { @for r in replays.iter().take(20) {
                        li { a href={ "/p/" (pid) "/replays/" (url_enc(&r.session_id)) } { (icon("play")) " " (local_time(&r.started.format("%Y-%m-%d %H:%M:%S").to_string(), tz, false)) } " · " (duration((r.updated - r.started).num_seconds().max(0) as f64)) }
                    } } }
                }
                section.card.mini aria-labelledby="p-err" {
                    h2 #p-err { (icon("alert")) "Errors" @if !errors.is_empty() { " " span.tag.tone-bad { (errors.len()) } } }
                    @if errors.is_empty() { p.empty-line { "None in their latest events." } }
                    @else { ul { @for e in errors.iter().take(10) {
                        li { span.num { (tf(&e.timestamp)) } " " span.path { (e.path.as_deref().unwrap_or("—")) } @if let Some(r) = &e.release { " " span.muted { "· " (r) } }
                            @if let Some(s) = &e.session_id { " " a.icon-link href={ "/p/" (pid) "/replays/" (url_enc(s)) "?at=" (url_enc(&e.timestamp)) } aria-label="Replay this moment" { (icon("play")) } } }
                    } } }
                    a href={ "/p/" (pid) "/errors" } { "All errors" }
                }
                // Their own answers, for an admin only (#1120).
                @if admin && !mood.is_empty() {
                    section.card.mini aria-labelledby="p-mood" {
                        h2 #p-mood { (icon("spark")) "Mood check" }
                        ul { @for a in mood {
                            @let tone = match a.level { 1 => "tag tone-warn", 3 => "tag tone-good", _ => "tag" };
                            li {
                                span class=(tone) { (openlens_engine::mood_score::level_word(a.level)) }
                                " " span.num { (tf(&a.at)) }
                                @if let Some(f) = &a.feature { " " span.muted { "· " (f) } }
                                @if let Some(t) = &a.text { br; q { (t) } }
                            }
                        } }
                        p.muted.small { "Only admins see a person's answers." }
                    }
                }
            }
            @if events.is_empty() {
                section.card.wide { h2.mint { (icon("events")) "Latest events" } p.muted { "No event in 90 days." } }
            } @else {
                (crate::tables::event_table(
                    pid,
                    "Latest events",
                    html! {
                        h2 { (icon("events")) "Latest events" }
                        a href=(all_events) { "All their events" }
                    },
                    &events[..events.len().min(LATEST)],
                    tz,
                    crate::tables::EventCols { user: false, role: false, groups: true },
                    html! {},
                ))
            }
    }
}

/// A person's page. For an admin, `confirm` opens the dialog that forgets
/// them (#545); nobody else sees the two buttons.
pub fn person(
    p: &ProjectInfo<'_>,
    view: PersonPage<'_>,
    tz: &str,
    admin: bool,
    confirm: Option<Confirm>,
) -> Markup {
    let who = view.who;
    let page = format!("/p/{}/people/{}", p.id, url_enc(who));
    // The trail ends on the person (#590): `… › Audience › u276`.
    let mut crumbs = Crumbs::of("Person", Some(p));
    if let Some(last) = crumbs.0.last_mut() {
        last.1 = Some(format!("/p/{}/audience", p.id));
    }
    let title = view.name.unwrap_or(who);
    crumbs.0.push((title.to_owned(), None));
    layout_with(
        "Person",
        Some(p),
        &crumbs,
        html! {
            div.p-head {
                (page_head(&PageHead {
                    title,
                    about: None,
                    line: html! { (facts(view.person, tz)) @if view.name.is_some() { " Id: " code { (who) } "." } },
                    actions: html! {
                        @if admin {
                            a.btn href={ (page) "/export.json" } { (icon("download")) "Take out the data" }
                            a.btn.danger-btn href=(confirm_href(&page, Confirm::Forget)) { "Forget this person…" }
                        }
                    },
                }))
            }
            (in_short(&view))
            div.fv-pair { (what_they_use(p.id, view.activity)) (latest_session(p.id, &view, tz)) }
            div.p-more {
                (fold("More about this person", "Plan, role, recordings, errors and events", more(p.id, &view, tz, admin), false))
            }
            @if admin && confirm == Some(Confirm::Forget) {
                (confirm_dialog(&format!("Forget {who}?"),
                    html! { "Their events (and those of the anonymous ids linked to them), their recordings and their profile are deleted now. Anything they send later is dropped. There is no undo." },
                    typed_form(&format!("{page}/forget"), who, "Forget forever", &page)))
            }
        },
    )
}

#[cfg(test)]
#[path = "person_page_tests.rs"]
mod tests;
