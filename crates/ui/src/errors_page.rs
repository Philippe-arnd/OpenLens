//! Quality › Errors (#1343): the share of the sessions that met an error,
//! day by day, the errors that still happen, and those not seen since the
//! newest release. A line opens in place with what helps to act on it. The
//! numbers come from `errors.list`.

use openlens_engine::commands::dependencies::Dependencies;
use openlens_engine::commands::routes::Routes;
use openlens_engine::errors::list::{ErrorList, ListedError, NewestRelease, Part, Sessions, Share};
use openlens_engine::goals::GoalStanding;
use openlens_engine::{Origin, ReleaseMarker};

use super::*;
use crate::draw::Tone;
use crate::list_cells::{Column, bar_cell, cell, fold, names, said_cell};
use crate::measure::{Chart, Day, GoalLine, Release, big_chart};
use crate::rows::{Choice, ListLine, copy_text, line_title, list_line, segmented};

/// What the Errors page shows.
#[derive(Clone, Copy)]
pub struct ErrorsView<'a> {
    /// `errors.list`.
    pub list: &'a ErrorList,
    /// The goal on the sessions with errors, and how the period stands
    /// against it.
    pub goal: Option<&'a GoalStanding>,
    /// The releases to mark on the curve.
    pub releases: &'a [ReleaseMarker],
    /// `routes.list`.
    pub routes: Option<&'a Routes>,
    /// `dependencies.list`.
    pub dependencies: Option<&'a Dependencies>,
    /// What else could not be read, in words: the page says it.
    pub unread: &'a [&'a str],
}

/// Where the errors are raised (#624), as the page's one own filter.
const ORIGINS: [(Origin, &str); 3] = [
    (Origin::All, "All"),
    (Origin::Browser, "Browser"),
    (Origin::Server, "Server"),
];

/// The page's own query for an origin.
fn own(origin: Origin) -> Vec<(&'static str, &'static str)> {
    if origin == Origin::All {
        Vec::new()
    } else {
        vec![("origin", origin.as_str())]
    }
}

/// The Errors page.
pub fn errors(p: &ProjectInfo<'_>, b: &Board, f: &Filters, v: &ErrorsView<'_>) -> Markup {
    let list = v.list;
    let origin = list.origin;
    let action = match origin {
        Origin::All => "/errors".to_owned(),
        o => format!("/errors?origin={}", o.as_str()),
    };
    let to = |o: Origin, f: &Filters| crate::explore::filtered_href(p.id, "/errors", f, &own(o));
    let hrefs = ORIGINS.map(|(o, _)| to(o, f));
    let origins: Vec<Choice<'_>> = ORIGINS
        .iter()
        .zip(&hrefs)
        .map(|((o, label), href)| Choice {
            label,
            count: None,
            href,
            on: *o == origin,
        })
        .collect();
    // A period of whole days ends yesterday: the way to the errors of today.
    let today = list.period.today().map(|d| {
        let window = openlens_engine::Window::Range { from: d, to: d };
        to(
            origin,
            &Filters {
                window,
                ..f.clone()
            },
        )
    });
    let unread = unread(v);
    layout_in(
        "Errors",
        Some(p),
        context_bar(p.id, b, f, &action, true),
        html! {
            (page_head(&PageHead {
                title: "Errors",
                about: Some(html! { "Errors that nobody caught, in the browser and on the server, grouped by cause and counted by the sessions that met them. One session can meet several." }),
                line: html! {
                    @if let Some(s) = &list.sessions {
                        strong { (compact(s.period.errored)) } " of " (sessions(s.period.sessions)) " met one, "
                    }
                    (days_read(&list.period.from, &list.period.to)) "."
                    @if let Some(href) = &today { " " a href=(href) { "See today" } }
                },
                actions: html! {},
            }))
            (curve(v))
            (groups(p, f, v, &segmented("Where the errors are raised", &origins)))
            @if !unread.is_empty() {
                p.alert role="alert" { "Could not be read now: " (unread.join(", ")) "." }
            }
            (beside(p, f, v))
            @if list.groups.iter().any(|g| !g.agent_text.is_empty()) { (crate::copy_button::script()) }
        },
    )
}

/// "1 session", "3,400 sessions".
fn sessions(n: i64) -> String {
    let noun = if n == 1 { "session" } else { "sessions" };
    format!("{} {noun}", compact(n))
}

/// The parts that are not on the page, in words. The curve and the lists say
/// it in their own place.
fn unread<'a>(v: &ErrorsView<'a>) -> Vec<&'a str> {
    let word = |part: Part| match part {
        Part::Groups | Part::Sessions => None,
        Part::NewestRelease => Some("the newest release"),
        Part::FirstSeen => Some("when each error began"),
        Part::GroupsTotal => Some("how many errors there are"),
        Part::FailedRequests => Some("failed requests"),
        Part::Days => Some("the days of each error"),
        Part::Browsers => Some("browsers"),
        Part::Watch => Some("recordings"),
        Part::Action => Some("next actions"),
    };
    let parts = v.list.unread.iter().filter_map(|u| word(u.part));
    parts.chain(v.unread.iter().copied()).collect()
}

/// A card whose numbers could not be read.
fn not_read(title: &str) -> Markup {
    html! { section.card { h2 { (title) } p.muted { "Could not be read now. Reload to try again." } } }
}

/// The share of the sessions with an error, point by point.
fn curve(v: &ErrorsView<'_>) -> Markup {
    let Some(s) = &v.list.sessions else {
        return not_read("Sessions with errors");
    };
    let by_week = s.series.iter().any(|x| x.from != x.to);
    let words = v.goal.map(goal_words);
    html! {
        section.card aria-labelledby="err-curve" {
            div.title-row {
                h2 id="err-curve" { "Sessions with errors, per " (if by_week { "week" } else { "day" }) }
                (crate::glossary::bubble("err-curve-about", "this curve", html! {
                    "Share of the sessions that met at least one error, in the browser or on the server."
                    @if let Some(w) = &words { " Goal: " (w) "." }
                    @if let Some(rate) = s.period.error_rate {
                        " Over the period: " (pct(rate))
                        @if let Some(r) = s.period.error_range { ", between " (pct(r.low)) " and " (pct(r.high)) }
                        "."
                    }
                }))
            }
            (chart(s, v, words.as_deref()))
        }
    }
}

/// A goal on a share, in words: "3% or less".
fn goal_words(g: &GoalStanding) -> String {
    let side = if g.higher_is_better { "more" } else { "less" };
    format!("{} or {side}", crate::goals::kpi_limit(g.target, true))
}

fn chart(s: &Sessions, v: &ErrorsView<'_>, goal: Option<&str>) -> Markup {
    let before = |i: usize| s.previous_series.get(i).and_then(|x| x.error_rate);
    let days: Vec<Day<'_>> = s
        .series
        .iter()
        .enumerate()
        .map(|(i, x)| Day {
            day: &x.from,
            value: x.error_rate,
            before: before(i),
        })
        .collect();
    // A release is on the point that holds its first day.
    let at = |m: &ReleaseMarker| {
        let day = m.first_seen.get(..10)?;
        let holds = |x: &&Share| x.from.as_str() <= day && day <= x.to.as_str();
        s.series.iter().find(holds).map(|x| x.from.as_str())
    };
    let releases: Vec<Release<'_>> = v
        .releases
        .iter()
        .filter_map(|m| {
            Some(Release {
                day: at(m)?,
                name: &m.release,
            })
        })
        .collect();
    let days_before = match v.list.period.days {
        1 => "The day before".to_owned(),
        n => format!("{n} days before"),
    };
    big_chart(&Chart {
        name: "Sessions with errors",
        days: &days,
        before: &days_before,
        show: &pct,
        whole: false,
        goal: v.goal.zip(goal).map(|(g, words)| GoalLine {
            target: g.target,
            words,
        }),
        standing: v.goal.map(|g| g.standing).unwrap_or_default(),
        releases: &releases,
    })
}

/// The columns of the errors that still happen, and of the others.
const SESSIONS: Column<'static> = ("Sessions", true);
const PER_DAY: Column<'static> = ("Per day", true);
const WHEN: Column<'static> = ("When", true);
const LAST_SEEN: Column<'static> = ("Last seen", true);

/// The errors, in two lists when the app has a release. `origins` chooses
/// where they are raised.
fn groups(p: &ProjectInfo<'_>, f: &Filters, v: &ErrorsView<'_>, origins: &Markup) -> Markup {
    let list = v.list;
    if list.unread.iter().any(|u| u.part == Part::Groups) {
        return html! { div.list-tools { (origins) } (not_read("Errors")) };
    }
    if list.groups.is_empty() {
        let none = match list.origin {
            Origin::All => "No errors in this period.",
            Origin::Browser => "No browser errors in this period.",
            Origin::Server => {
                "No server errors in this period. A server SDK sends them (see sdk/SERVER.md)."
            }
        };
        return html! { div.list-tools { (origins) } (empty_state("alert", none, None)) };
    }
    let release = list.newest_release.as_ref();
    let quiet = |g: &&ListedError| g.seen_since_release == Some(false);
    let (gone, still): (Vec<&ListedError>, Vec<&ListedError>) = list.groups.iter().partition(quiet);
    let most = list.groups.iter().map(|g| g.group.sessions).max();
    let most = most.unwrap_or(1).max(1);
    let shown = |of: &[&ListedError], gone: bool| {
        let key = if gone { "gone" } else { "still" };
        let columns: &[Column<'_>] = if gone {
            &[SESSIONS, LAST_SEEN]
        } else {
            &[SESSIONS, PER_DAY, WHEN]
        };
        html! {
            div.err-list {
                (names("Error", columns))
                @for (i, g) in of.iter().enumerate() {
                    (line(p, f, release, g, most, (format!("err-{key}-{}", i + 1).as_str(), gone)))
                }
            }
        }
    };
    let listed = list.groups.len() as i64;
    html! {
        section.card aria-labelledby="err-still" {
            div.title-row {
                h2 id="err-still" { (if release.is_some() { "Still happening" } else { "Errors" }) }
                (crate::glossary::bubble("err-list-about", "this list", html! {
                    "The errors met by the most sessions come first. The small bars are the days of an error, drawn against its worst day."
                }))
            }
            div.list-head { (origins) }
            @if let Some(n) = list.groups_total.filter(|n| *n > listed) {
                p.muted.small { "Of " (compact(n)) " errors, the " (listed) " with the most sessions are on this page." }
            }
            @if still.is_empty() {
                p { "None of these errors came back since the newest release." }
            } @else {
                (shown(&still, false))
            }
        }
        @if let Some(r) = release.filter(|_| !gone.is_empty()) {
            section.card aria-labelledby="err-gone" {
                h2 id="err-gone" { "Not seen since " (r.release) }
                p.muted.small {
                    (r.release) " came out on " (local_time(&r.first_seen, &f.tz, false)) " and had "
                    (sessions(r.sessions)) " since. An error that happens again goes back above."
                }
                (shown(&gone, true))
            }
        }
    }
}

/// `t` to the second, in one form, so that two times compare as texts.
fn second(t: &str) -> String {
    t.get(..19).unwrap_or(t).replace(' ', "T")
}

/// A word on when an error began. The red says the same as "New".
fn began(g: &ListedError, release: Option<&NewestRelease>, tz: &str) -> Markup {
    let first = local_time(&g.group.first_seen, tz, false);
    let day = first.get(..10).unwrap_or(&first);
    let day = days_read(day, day);
    match release {
        Some(r) if second(&g.group.first_seen) >= second(&r.first_seen) => {
            html! { span.tone-text.tone-worse { "New since " (r.release) } }
        }
        _ if g.first_seen_before => html! { "Before " (day) },
        _ => html! { "Since " (day) },
    }
}

/// Where the code of an error is: its place in the source, or in the bundle.
fn in_the_code(g: &ListedError) -> Option<Markup> {
    if let Some(o) = &g.original {
        return Some(html! {
            code title="Resolved with the release's source map" { (o.source) ":" (o.line) }
            @if let Some(n) = &o.name { " " span.muted { (n) } }
        });
    }
    let place = g.group.fingerprint.rsplit(" @ ").next()?;
    (place != "?").then(|| html! { code { (place) } })
}

/// Values with their numbers: "owner 12, member 3".
fn counts(v: &[(String, i64)]) -> String {
    let each: Vec<String> = v.iter().map(|(k, n)| format!("{k} {n}")).collect();
    each.join(", ")
}

/// One error: its message, its place, its sessions and when, then what helps
/// to act on it. `most` is the largest number of sessions of the page, `id`
/// its element's, `gone` for one of the second list.
fn line(
    p: &ProjectInfo<'_>,
    f: &Filters,
    release: Option<&NewestRelease>,
    l: &ListedError,
    most: i64,
    (id, gone): (&str, bool),
) -> Markup {
    let g = &l.group;
    let place = g.places.first().map_or("", |x| x.0.as_str());
    let message: String = g.sample.chars().take(160).collect();
    let last = local_time(&g.last_seen, &f.tz, false);
    let points: Vec<Option<f64>> = l.days.iter().flatten().map(|n| Some(*n as f64)).collect();
    let met = sessions(g.sessions);
    let cells = html! {
        (line_title(&message, place))
        (bar_cell(SESSIONS.0, &compact(g.sessions), g.sessions as f64 / most as f64, Tone::Ink))
        @if gone {
            (cell(LAST_SEEN, html! { (last) }))
        } @else {
            (said_cell(PER_DAY, html! {
                @if !points.is_empty() { (crate::shapes::day_bars(&format!("{met} over the period"), &points, Tone::Worse)) }
            }))
            (said_cell(WHEN, began(l, release, &f.tz)))
        }
    };
    let mut facts = vec![
        (
            "First seen",
            html! { (local_time(&g.first_seen, &f.tz, false)) @if l.first_seen_before { ", or before" } },
        ),
        ("Last seen", html! { (last) }),
        (
            "People",
            html! {
                (compact(g.users)) ", in " (met) ", "
                (compact(g.count)) (if g.count == 1 { " time" } else { " times" })
            },
        ),
        (
            "Raised",
            html! { (if g.server { "On a server" } else { "In the browser" }) },
        ),
    ];
    if let Some(all) = l.browsers.as_ref().filter(|b| !b.is_empty()) {
        let name = |b: Option<&str>| b.unwrap_or("Not known").to_owned();
        let all: Vec<(String, i64)> = all
            .iter()
            .map(|b| (name(b.browser.as_deref()), b.sessions))
            .collect();
        facts.push(("Browsers", html! { (counts(&all)) }));
    }
    for (label, values) in [
        ("Roles", &g.roles),
        ("Releases", &g.releases),
        ("Where", &g.places),
    ] {
        if !values.is_empty() {
            facts.push((label, html! { (counts(values)) }));
        }
    }
    if let Some(code) = in_the_code(l) {
        facts.push(("In the code", code));
    }
    // A person and a session are for a reader of the project, never for the
    // holder of a share link.
    let known = !shared();
    if let Some(u) = g.last_user.as_ref().filter(|_| known) {
        facts.push(("Last person", crate::tables::user_cell(p.id, u)));
    }
    if g.server && known {
        facts.push(("Its sessions", linked_sessions(p.id, g)));
    }
    let actions = html! {
        @if known {
            @for (i, w) in l.watch.iter().enumerate() {
                a.btn.sm href={ "/p/" (p.id) "/replays/" (url_enc(&w.session)) "?at=" (url_enc(&w.at)) } {
                    (icon("play")) "Watch session " (i + 1)
                }
            }
        }
        @if let Some(a) = &l.action {
            a.btn.sm href={ "/p/" (p.id) "/actions" } title=(a.title) { (icon("spark")) "1 next action waits" }
        }
        @if !l.agent_text.is_empty() {
            details.err-agent {
                summary { "Text for your agent" }
                (copy_text(&format!("{id}-text"), "What to give your coding agent", &l.agent_text))
            }
        }
    };
    list_line(&ListLine {
        id: Some(id),
        cells,
        facts,
        actions,
        open: false,
    })
}

/// The browser sessions of a server error group (#624): a replay link
/// when the session was recorded, else its user; or why there are none.
fn linked_sessions(pid: &str, g: &openlens_engine::ErrorGroup) -> Markup {
    html! {
        @if g.linked.is_empty() {
            span.muted { "No browser session linked: the requests carried no OpenLens session and no trace id the browser also sent." }
        }
        @for (i, s) in g.linked.iter().enumerate() {
            @if i > 0 { ", " }
            @if s.replay {
                a href={ "/p/" (pid) "/replays/" (url_enc(&s.session)) "?at=" (url_enc(&s.last_seen)) } title="Replay this session" {
                    (icon("play")) " " (s.user.as_deref().unwrap_or("Replay"))
                }
            } @else {
                span.mono title="Not recorded" { (s.user.as_deref().unwrap_or(s.session.get(..8).unwrap_or(&s.session))) }
            }
            @if s.interrupted {
                span.small.muted title="Linked only through requests the visitor interrupted: the page was hidden or the request aborted" { " (interrupted by the visitor)" }
            }
        }
    }
}

/// What is about errors and is not one (#1344), folded: the browser's failed
/// requests, the server's routes, the services it calls. The summary has the
/// counts, so nobody has to open it to know whether there is something.
fn beside(p: &ProjectInfo<'_>, f: &Filters, v: &ErrorsView<'_>) -> Markup {
    let failed = v.list.failed_requests.as_ref();
    let failed = failed.filter(|_| v.list.origin != Origin::Server);
    let routes = v.routes.filter(|r| !r.routes.is_empty());
    let services = v.dependencies.filter(|d| !d.hosts.is_empty());
    let mut said = Vec::new();
    if let Some(r) = failed {
        said.push(format!("{} in the browser", compact(r.failed)));
    }
    if let Some(r) = routes {
        said.push(format!("{} answered 5xx by the server", compact(r.errors)));
    }
    if let Some(d) = services {
        said.push(format!("{} to other services", compact(d.errors)));
    }
    if said.is_empty() && v.dependencies.is_none() {
        return html! {};
    }
    let note = if said.is_empty() {
        "None measured".to_owned()
    } else {
        said.join(", ")
    };
    let body = html! {
        div.err-beside {
            @if let Some(r) = failed.filter(|r| r.failed + r.interrupted > 0) { (failed_requests(r, &f.tz)) }
            @if let Some(r) = routes { (server_routes(p.id, r)) }
            @if let Some(d) = v.dependencies { (crate::dependencies_table::dependencies(d)) }
        }
    };
    fold("Requests that failed", &note, body, false)
}

/// The browser's failed requests on the Errors page (#971): the real
/// failures, and apart those the visitor interrupted, which are not errors.
/// The real ones split by whether the server saw them (#959), with the
/// latest traced ones.
fn failed_requests(r: &openlens_engine::FailedRequests, tz: &str) -> Markup {
    html! {
        section {
            h3 { "In the browser" }
            p {
                strong { (compact(r.failed)) }
                (if r.failed == 1 { " failed request" } else { " failed requests" })
                " (" (compact(r.failed_users)) (if r.failed_users == 1 { " user" } else { " users" }) ") in this period."
                @if r.interrupted > 0 {
                    " " span.muted {
                        (compact(r.interrupted)) " more interrupted by the visitor ("
                        (compact(r.interrupted_users)) (if r.interrupted_users == 1 { " user" } else { " users" })
                        "): the page was hidden or the request aborted. Not counted as errors."
                    }
                }
            }
            @if !r.recent.is_empty() { (reach_split(&r.reach, &r.recent, tz)) }
        }
    }
}

/// Whether the server saw the browser's failed requests (#959, D-157):
/// never received (the network or the device), received, unknown; then
/// the latest traced ones with the server's side when it kept one.
fn reach_split(
    s: &openlens_engine::ReachSplit,
    recent: &[openlens_engine::reach::read::Classified],
    tz: &str,
) -> Markup {
    use openlens_engine::reach::{Reach, Why};
    let why = |w: Option<Why>| match w {
        Some(Why::NoTrace) => "unknown: no trace id",
        Some(Why::NotARoute) => "unknown: not a route the server SDK counts",
        Some(Why::NoFilter) => "unknown: no server filter for that time",
        Some(Why::Saturated) => "unknown: the server's filter was full",
        Some(Why::Restart) => "unknown: a server process restarted then",
        Some(Why::TooRecent) => "unknown: too recent, check again in a few minutes",
        None => "unknown",
    };
    html! {
        p {
            "Did the server see them? "
            strong { (compact(s.not_received)) } " never reached it ("
            (compact(s.not_received_users)) (if s.not_received_users == 1 { " user" } else { " users" })
            "): the network or the device, not the app. "
            strong { (compact(s.received)) } " reached it (probably). "
            span.muted { (compact(s.unknown)) " unknown." }
            @if s.capped { " " span.muted { "Only the latest traced requests were checked." } }
        }
        ul.err-requests {
            @for c in recent {
                li {
                    span.when.muted { (local_time(&c.time, tz, true)) }
                    span.path {
                        (c.method.as_deref().unwrap_or("")) " " (c.path.as_deref().unwrap_or("?"))
                        " " span.muted { @if c.status == 0 { "no response" } @else { (c.status) } }
                    }
                    span {
                        @match c.reach {
                            Reach::NotReceived => strong { "never reached the server" },
                            Reach::Received => {
                                "received (probably)"
                                @if let Some(x) = &c.server {
                                    span.muted { ": " (x.route) " answered " (x.status) " in " (format!("{:.0} ms", x.ms)) }
                                }
                            },
                            Reach::Unknown => span.muted { (why(c.why)) },
                        }
                        " " code.small title="Trace id: select it to copy" { (c.trace_id) }
                    }
                }
            }
        }
    }
}

/// The server routes on the Errors page (#594): one line and a link, the
/// table lives on Quality › Routes (#622).
fn server_routes(pid: &str, r: &openlens_engine::commands::routes::Routes) -> Markup {
    html! {
        section {
            h3 { "On the server" }
            p {
                strong { (pct(r.errors as f64 / r.requests.max(1) as f64)) }
                " of " (compact(r.requests)) " requests answered 5xx over the last " (r.days) " days. "
                a href={ "/p/" (pid) "/routes" } { "Routes →" }
            }
        }
    }
}
