//! The Live page (#228, #544, #1371): who is here now, three checks, what
//! they use and what just happened, as sentences.

use std::collections::BTreeMap;

use openlens_engine::commands::alerts::Uptime;
use openlens_engine::{Live, LiveMinute};

use super::*;
use crate::draw::{Tone, n1, percent, ratio, thin_bar};
use crate::tables::{day_and_time, day_label};

/// What the page shows.
#[derive(Debug, Clone, Copy)]
pub struct LiveView<'a> {
    /// Who is here and what they do.
    pub live: &'a Live,
    /// The checks of the app and its open alerts.
    pub uptime: &'a Uptime,
    /// The environments that the filter offers.
    pub bar: &'a Board,
    /// The features of the map: their name by key.
    pub names: &'a Names,
    /// The names of the people in the list.
    pub people: &'a crate::PeopleNames,
    /// *Roles and pages* is open. It is in the address: the page loads
    /// again every 10 seconds, which would close it.
    pub more: bool,
}

/// The name of each feature, by its key.
type Names = BTreeMap<String, String>;

/// The open alerts written one by one; the others are counted.
const ALERTS_SHOWN: usize = 5;

/// A UTC date of a row as `today at 13:58`, in the reader's time zone.
fn when_row(ts: &str, tz: &str) -> String {
    let t = ts.trim().trim_end_matches('Z').replace('T', " ");
    chrono::NaiveDateTime::parse_from_str(&t, "%Y-%m-%d %H:%M:%S%.f").map_or_else(
        |_| local_time(ts, tz, false),
        |n| crate::replay_story::when(n.and_utc(), tz),
    )
}

/// Unix seconds as `today at 13:58`, in the reader's time zone.
fn when_unix(at: i64, tz: &str) -> String {
    chrono::DateTime::from_timestamp(at, 0)
        .map_or_else(String::new, |t| crate::replay_story::when(t, tz))
}

/// "1 person", "12 people".
fn count(n: i64, one: &str, many: &str) -> String {
    format!("{} {}", compact(n), if n == 1 { one } else { many })
}

/// Who was there minute by minute: everyone pale, the users full. The last
/// minute is not over, so its column is only an outline.
fn curve(minutes: &[LiveMinute]) -> Markup {
    let most = minutes.iter().map(|m| m.all_visitors).max().unwrap_or(0);
    let now = minutes.last().map_or(0, |m| m.all_visitors);
    let width = 1.0 / minutes.len().max(1) as f64;
    let height = |n: i64| 104.0 * ratio(n as f64, most as f64);
    html! {
        svg.live-curve width="100%" height="136" role="img" aria-label={ "People per minute over " (minutes.len()) " minutes: " (compact(now)) " so far in this one, " (compact(most)) " at most" } {
            line.base x1="0" x2="100%" y1="112.5" y2="112.5" {}
            @for (i, m) in minutes.iter().enumerate() {
                @let x = percent(width * (i as f64 + 0.12));
                @let w = percent(width * 0.76);
                g class=(if m.over { "min" } else { "min now" }) {
                    title { (count(m.all_visitors, "person", "people")) ", " (compact(m.users)) " logged in" @if !m.over { ", so far" } }
                    rect.all x=(x) width=(w) y=(n1(112.0 - height(m.all_visitors))) height=(n1(height(m.all_visitors))) rx="2" {}
                    rect.known x=(x) width=(w) y=(n1(112.0 - height(m.users))) height=(n1(height(m.users))) rx="2" {}
                }
            }
            text x="0" y="130" { (minutes.len()) " minutes ago" }
            text x="100%" y="130" text-anchor="end" { "Now" }
        }
        p.live-key.muted.small aria-hidden="true" {
            span { svg width="12" height="12" { rect.known width="12" height="12" rx="2" {} } "Logged in" }
            span { svg width="12" height="12" { rect.all width="12" height="12" rx="2" {} } "Everyone" }
        }
    }
}

/// *Now*: how many people, then the curve.
fn now_card(p: &ProjectInfo<'_>, f: &Filters, l: &Live) -> Markup {
    let since = l
        .events
        .iter()
        .find(|e| e.distinct_id != "$server")
        .map(|e| when_row(&e.timestamp, &f.tz));
    html! {
        section.card.wide.live-now aria-labelledby="now-h" {
            h2 #now-h { "Now" (glossary::bubble("live-now-i", "Now", html! {
                "People are everyone who came, logged in or not. Someone there for several minutes counts in each of them. Today starts at midnight in your time zone, or at midnight UTC when some people are measured without being known."
            })) }
            div.live-who {
                div {
                    // Nobody in the last 30 minutes: the events are those of
                    // the last 24 hours, so the newest says since when.
                    @if l.all_visitors_30m == 0 {
                        p.live-n.none { @match &since {
                            Some(t) => { "Nobody since " (t) },
                            None => "Nobody in the last 24 hours",
                        } }
                        p { a href={ "/p/" (p.id) "/settings/install" } { "Check the install" } }
                    } @else {
                        p.live-n { strong { (compact(l.all_visitors_5m)) } " " (if l.all_visitors_5m == 1 { "person" } else { "people" }) " in the last 5 minutes" }
                        p.muted.small { (compact(l.users_5m)) " logged in" }
                    }
                    p.muted.small {
                        (compact(l.all_visitors_30m)) " in the last 30 minutes (" (compact(l.users_30m)) " logged in), "
                        @match &l.today {
                            Some(t) => { (compact(t.all_visitors)) " today (" (compact(t.users)) " logged in)" },
                            None => "today cannot be counted now",
                        }
                    }
                }
                @if !l.minutes.is_empty() { div { (curve(&l.minutes)) } }
            }
        }
    }
}

/// One check: an icon and a title that say the same, and a line under them.
fn check(tone: Tone, icon_name: &str, title: Markup, line: Markup) -> Markup {
    html! {
        li class=(tone.class()) {
            (icon(icon_name))
            div { strong { (title) } @if !line.0.is_empty() { " " div.line.muted.small { (line) } } }
        }
    }
}

/// The app answers, or why nobody knows.
fn answers(pid: &str, tz: &str, u: &Uptime) -> Markup {
    let link = |to: &str, words: &str| html! { a href={ "/p/" (pid) (to) } { (words) } };
    if !u.unread.is_empty() {
        let line = html! { "Nobody knows whether it answers." };
        return check(
            Tone::Quiet,
            "minus",
            html! { "The checks of the app cannot be read now" },
            line,
        );
    }
    let since = u.status.since.map(|t| when_unix(t, tz));
    let since = html! { @if let Some(t) = &since { "since " (t) } };
    match u.status.state {
        "down" => check(
            Tone::Worse,
            "circle-alert",
            html! { "The app does not answer" },
            html! { (since) " " (link("/uptime", "Open Uptime")) },
        ),
        "maintenance" => check(Tone::Quiet, "clock", html! { "Planned maintenance" }, since),
        "off" => check(
            Tone::Quiet,
            "minus",
            html! { "Nobody asks the app whether it answers" },
            html! { "OpenLens needs its address. " (link("/settings#project", "Set the address")) },
        ),
        "unknown" if u.url.is_none() => check(
            Tone::Quiet,
            "minus",
            html! { "The app is not checked" },
            html! { "The check is off. " (link("/settings/alerts", "Open the alert settings")) },
        ),
        "unknown" => check(
            Tone::Quiet,
            "clock",
            html! { "Waiting for the first check" },
            html! {},
        ),
        _ => match u.last.first() {
            Some((_, false, ..)) => check(
                Tone::Worse,
                "circle-alert",
                html! { "The last check got no good answer" },
                html! { "OpenLens asks again every minute. " (link("/uptime", "Open Uptime")) },
            ),
            last => check(
                Tone::Better,
                "circle-check",
                html! { "The app answers" },
                html! {
                    @if let Some(ms) = last.and_then(|c| c.3) { "in " (ms) " ms" }
                    @if let Some(t) = u.up_since() { ". Up since " (when_unix(t, tz)) }
                },
            ),
        },
    }
}

/// The sessions with an error, and where.
fn errors(p: &ProjectInfo<'_>, f: &Filters, l: &Live, names: &Names) -> Markup {
    let on = l
        .errors_by_feature
        .iter()
        .map(|e| (e.feature.as_deref(), e.sessions))
        .collect::<Vec<_>>();
    let line = html! {
        "in 30 minutes"
        @match on.as_slice() {
            [] => {},
            [(Some(k), _)] => { ", all on " (feature_name(p.id, k, names)) },
            [(None, _)] => { ", on no feature of the map" },
            many => {
                ": "
                @for (i, (k, n)) in many.iter().enumerate() {
                    @if i > 0 { ", " }
                    (compact(*n)) " on " @match k { Some(k) => (feature_name(p.id, k, names)), None => "no feature" }
                }
            },
        }
        ". " a href=(detail_url(p.id, "/errors", f)) { "Open Errors" }
    };
    match (l.error_sessions_30m, l.errors_30m) {
        (0, 0) => check(
            Tone::Better,
            "circle-check",
            html! { "No session with an error" },
            html! { "in 30 minutes" },
        ),
        (0, n) => check(
            Tone::Worse,
            "circle-alert",
            html! { (count(n, "error", "errors")) " outside any session" },
            line,
        ),
        (n, _) => check(
            Tone::Worse,
            "circle-alert",
            html! { (count(n, "session", "sessions")) " with an error" },
            line,
        ),
    }
}

/// A feature by its name, or its key when the map has it no more: it opens
/// its page.
fn feature_name(pid: &str, key: &str, names: &Names) -> Markup {
    let name = names.get(key).map_or(key, String::as_str);
    html! { a href={ "/p/" (pid) "/features/" (url_enc(key)) } { (name) } }
}

/// The open alerts: one of a rule opens the rule, any other opens Uptime.
fn alerts(pid: &str, tz: &str, u: &Uptime) -> Markup {
    if u.unread.contains(&"incidents") {
        return check(
            Tone::Quiet,
            "minus",
            html! { "The open alerts cannot be read now" },
            html! {},
        );
    }
    let open = &u.status.open;
    if open.is_empty() {
        return check(
            Tone::Better,
            "circle-check",
            html! { "No alert is open" },
            html! {},
        );
    }
    let n = open.len();
    check(
        Tone::Worse,
        "circle-alert",
        html! { (n) @if n == 1 { " alert is open" } @else { " alerts are open" } },
        html! {
            ul { @for (rule, at, cause) in open.iter().take(ALERTS_SHOWN) {
                @let to = openlens_engine::rules::key_of(rule)
                    .map_or_else(|| format!("/p/{pid}/uptime"), |k| format!("/p/{pid}/rules#rule-{k}"));
                li { a href=(to) { (cause) } " since " (when_unix(*at, tz)) }
            } }
            @if n > ALERTS_SHOWN { "and " (n - ALERTS_SHOWN) " more in " a href={ "/p/" (pid) "/uptime" } { "Uptime" } }
        },
    )
}

/// What one event says, in words. Pages and names are values: escaped.
fn did(pid: &str, e: &EventRow, names: &Names) -> Markup {
    let on = html! { @if let Some(p) = &e.path { " on " code { (p) } } };
    let words = |w: &str| html! { (w) (on) };
    match e.event.as_str() {
        "$pageview" => match &e.path {
            Some(p) => html! { "Opened " code { (p) } },
            None => html! { "Opened a page" },
        },
        "$scroll" => words("Scrolled"),
        "$click" => words("Clicked"),
        "$rage" => words("Clicked many times fast"),
        "$submit" => words("Sent a form"),
        "$feature" => match &e.feature {
            Some(k) => html! { "Used " (feature_name(pid, k, names)) },
            None => words("Used a feature"),
        },
        "$identify" => words("Logged in"),
        "$error" => words("Met an error"),
        "$request_failed" => words("A request failed"),
        "$vital" => words("Speed measured"),
        "$survey" => words("Saw or answered a survey"),
        "$mood_shown" => words("Saw the mood check"),
        "$mood" => words("Answered the mood check"),
        name => html! { "Sent " code { (name) } (on) },
    }
}

/// The latest events, newest first, each as a sentence.
fn latest(p: &ProjectInfo<'_>, f: &Filters, v: &LiveView<'_>) -> Markup {
    let (l, names) = (v.live, v.names);
    let z: chrono_tz::Tz = f.tz.parse().unwrap_or(chrono_tz::UTC);
    let today = chrono::Utc::now()
        .with_timezone(&z)
        .date_naive()
        .to_string();
    html! {
        section.card.wide aria-labelledby="latest-h" {
            div.section-head {
                h2 #latest-h { "Latest" }
                a.small href=(detail_url(p.id, "/events", f)) { "All events" }
            }
            @if l.events.is_empty() { p.muted { "No event in the last 24 hours." } }
            ul.live-last { @for e in &l.events {
                @let (day, time) = day_and_time(&e.timestamp, &f.tz);
                li {
                    time.num.muted datetime=(e.timestamp) { @if day != today { (day_label(&day)) " " } (time) }
                    span.who { @if e.distinct_id == "$server" { "Server" } @else { (crate::tables::person_cell(p.id, &e.distinct_id, v.people)) } }
                    span.did.worse[e.event == "$error"] { (did(p.id, e, names)) }
                    @if let Some(s) = &e.session_id {
                        a.icon-link href={ "/p/" (p.id) "/replays/" (url_enc(s)) "?at=" (url_enc(&e.timestamp)) } title="Replay this moment" aria-label="Replay this moment" { (icon("play")) }
                    }
                }
            } }
        }
    }
}

/// People of the last 30 minutes per value, with a bar.
fn used(rows: &[(String, i64, i64)], name: &dyn Fn(&str) -> Markup) -> Markup {
    let most = rows.iter().map(|r| r.2).max().unwrap_or(0);
    html! {
        ul.live-used { @for (v, users, all) in rows {
            li {
                span.name { (name(v)) }
                span.num { strong { (compact(*all)) } span.muted.small { " (" (compact(*users)) " logged in)" } }
                (thin_bar(ratio(*all as f64, most as f64), Tone::Use))
            }
        } }
    }
}

/// *What they use*: the features, the releases behind the ⓘ.
fn what_they_use(p: &ProjectInfo<'_>, l: &Live, names: &Names) -> Markup {
    html! {
        section.card aria-labelledby="used-h" {
            h2 #used-h { "What they use" (glossary::bubble("live-used-i", "What they use", html! {
                "People in the last 30 minutes, by feature. "
                @if l.releases.is_empty() { "No release is known for them." } @else {
                    "Their releases: "
                    @for (i, (r, _, all)) in l.releases.iter().enumerate() { @if i > 0 { ", " } (r) " (" (count(*all, "person", "people")) ")" }
                    "."
                }
            })) }
            @if l.features.is_empty() {
                p.muted { "No feature of the map was used in the last 30 minutes." }
            } @else { (used(&l.features, &|k| feature_name(p.id, k, names))) }
        }
    }
}

/// *Roles and pages*, folded: a link opens and closes it, so that the next
/// load of the page keeps it as it is.
fn roles_and_pages(p: &ProjectInfo<'_>, f: &Filters, l: &Live, open: bool) -> Markup {
    let to = if open { "/live" } else { "/live?more=1" };
    let plain = |v: &str| html! { span.mono { (v) } };
    html! {
        section.card.wide.live-more #more aria-label="Roles and pages" {
            (crate::page_parts::fold_link(&format!("{}#more", detail_url(p.id, to, f)), "Roles and pages", open))
            @if open {
                div.grid {
                    div { h3 { "Roles" } @if l.roles.is_empty() { p.muted { "Nobody in the last 30 minutes." } } (used(&l.roles, &plain)) }
                    div { h3 { "Pages" } @if l.pages.is_empty() { p.muted { "Nobody in the last 30 minutes." } } (used(&l.pages, &plain)) }
                }
            }
        }
    }
}

/// Right now (#228): the browser loads it again every 10 seconds (a
/// `Refresh` header: no script).
#[must_use]
pub fn live(p: &ProjectInfo<'_>, f: &Filters, v: &LiveView<'_>) -> Markup {
    let l = v.live;
    let quiet = l.all_visitors_30m == 0;
    let own: &[(&str, &str)] = if v.more { &[("more", "1")] } else { &[] };
    layout_in(
        "Live",
        Some(p),
        crate::components::environment_bar(p.id, v.bar, f, "/live", own),
        html! {
            (crate::page_head(&crate::PageHead {
                title: "Live",
                about: Some(html! { "What happens now in the environment you picked. An event shows after a few seconds." }),
                line: html! {
                    span class=(if quiet { "live-dot off" } else { "live-dot" }) aria-hidden="true" {}
                    " Refreshes every 10 s"
                },
                actions: html! {},
            }))
            div.grid.live {
                (now_card(p, f, l))
                section.card aria-labelledby="fine-h" {
                    h2 #fine-h { "Is everything fine?" (glossary::bubble("live-fine-i", "Is everything fine?", html! {
                        "OpenLens asks production every minute whether it answers. The alerts are those of the project, whatever the filters."
                    })) }
                    ul.live-checks {
                        (answers(p.id, &f.tz, v.uptime))
                        (errors(p, f, l, v.names))
                        (alerts(p.id, &f.tz, v.uptime))
                    }
                }
                (what_they_use(p, l, v.names))
                (latest(p, f, v))
                (roles_and_pages(p, f, l, v.more))
            }
        },
    )
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
