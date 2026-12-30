//! Quality › Routes (#622, #1387): the server routes of `routes.list`, the
//! slowest first. A line opens on what else is known of its route. Without
//! route stats, how to get them.
//!
//! A time is the upper bound of its bucket (`BOUNDS_MS`), so it is said as
//! "under 500 ms", and a change shows only when the engine says it is clear.

use openlens_engine::commands::routes::{Route, Routes};
use openlens_engine::routes::{Exemplar, RouteStat, StoreStat};

use super::*;
use crate::draw::Tone;
use crate::list_cells::{Column, bar_cell, names, said_cell, search_box};
use crate::rows::{Choice, ListLine, choice_menu, code_title, list_line, show_more, state};

/// Milliseconds as shown.
pub(crate) fn ms(v: f64) -> String {
    format!("{v:.0} ms")
}

/// A route's p95 over the trend days as a line; days without requests are
/// skipped. Its size is in SVG attributes (the CSP forbids `style`).
fn trend(series: &[Option<f64>], days: &[String]) -> Markup {
    let pts: Vec<(usize, f64)> = series
        .iter()
        .enumerate()
        .filter_map(|(i, v)| Some((i, (*v)?)))
        .collect();
    let (Some(first), Some(last)) = (pts.first(), pts.last()) else {
        return html! { span.muted { "—" } };
    };
    if pts.len() < 2 {
        return html! { span.muted { "—" } };
    }
    let max = pts.iter().map(|p| p.1).fold(1.0, f64::max);
    let step = 72.0 / (series.len().max(2) - 1) as f64;
    let points: Vec<(f64, f64)> = pts
        .iter()
        .map(|(i, v)| (*i as f64 * step, 18.0 - v / max * 16.0))
        .collect();
    let day = |i: usize| days.get(i).map_or("", String::as_str);
    let label = format!(
        "p95 per day: {} on {}, {} on {}, highest {}",
        ms(first.1),
        day(first.0),
        ms(last.1),
        day(last.0),
        ms(max)
    );
    html! {
        svg width="72" height="20" viewBox="0 0 72 20" role="img" aria-label=(label) focusable="false" {
            title { (label) }
            path.trend d=(crate::draw::smooth(&points)) fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" stroke-linecap="round" {}
        }
    }
}

/// A rate or a duration, with the earlier release's value next to it.
pub(crate) fn with_before(now: String, was: Option<String>, previous: Option<&str>) -> Markup {
    html! {
        (now)
        @if let Some(w) = was {
            " " span.muted.small { "was " (w) @if let Some(p) = previous { " in " (p) } }
        }
    }
}

/// A data-store kind as people read it (#772).
fn store_label(kind: &str) -> &str {
    match kind {
        "postgresql" => "Postgres",
        "http" => "Outgoing HTTP",
        k => k,
    }
}

/// What one call of a kind is called.
fn calls_word(kind: &str) -> &'static str {
    if kind == "http" { "calls" } else { "queries" }
}

/// A route's data-store use (#772): per kind, its share of the route's
/// time, its calls per request (and the most in one request), and its
/// share waiting for a free connection when there was any.
fn stores(list: &[StoreStat]) -> Markup {
    html! {
        @for (i, st) in list.iter().enumerate() {
            @if i > 0 { br; }
            span.tag title={ (st.kind) } { (store_label(&st.kind)) } " " (pct(st.time_share)) " of the time"
            br;
            span.muted.small {
                (format!("{:.1}", st.calls_per_request)) " " (calls_word(&st.kind)) " per request, up to " (st.calls_max)
                @if st.wait_ms > 0.0 {
                    " · " (pct(st.wait_share)) " waiting for a connection"
                }
            }
        }
    }
}

/// One real request behind a route's numbers (#607, #629): its duration
/// and time, then its session's replay at that time when it was recorded,
/// else its trace id as text to copy, else its session, not linked.
/// Nothing else of the request: no body, header, query string or user.
pub(crate) fn exemplar(pid: &str, e: &Exemplar, tz: &str) -> Markup {
    html! {
        (ms(e.ms)) " " span.muted.small { "at " (local_time(&e.time, tz, true)) }
        @match (&e.session_id, &e.trace_id) {
            (Some(s), _) if e.replay => {
                br;
                a.small href={ "/p/" (pid) "/replays/" (url_enc(s)) "?at=" (url_enc(&e.time)) } title="Replay the session that made this request, at that moment" {
                    (icon("play")) " Replay"
                }
            }
            (_, Some(t)) => { br; code.small title="Trace id: select it to copy" { (t) } }
            (Some(s), None) => { br; span.small.mono title="Session not recorded" { (s.get(..8).unwrap_or(s)) } }
            (None, None) => {}
        }
        // Its own data-store use (#772).
        @for u in &e.stores {
            br;
            span.muted.small {
                (store_label(&u.kind)) ": " (u.calls) " " (calls_word(&u.kind)) ", " (ms(u.time_ms))
                @if u.wait_ms > 0.0 { ", " (ms(u.wait_ms)) " waiting" }
            }
        }
    }
}

/// A route's requests by the label its app gives them (#1239): the route's
/// own numbers hold them all.
fn labels(s: &RouteStat) -> Markup {
    let named: i64 = s.labels.iter().map(|l| l.requests).sum();
    let rest = s.requests.saturating_sub(named);
    html! {
        ul.plain-list {
            @for l in &s.labels {
                li {
                    code { (l.label) } " " (compact(l.requests)) " requests, "
                    (pct(l.error_rate)) " 5xx, 95% under " (ms(l.p95_ms))
                }
            }
            @if rest > 0 { li.muted { (compact(rest)) " requests without a label" } }
        }
    }
}

/// What a route's line opens on.
fn facts<'a>(
    pid: &str,
    tz: &str,
    x: &'a Route,
    previous: Option<&str>,
    days: &[String],
) -> Vec<(&'a str, Markup)> {
    let s = &x.stat;
    let c = x.change.as_ref();
    let mut out = Vec::new();
    if let Some(k) = s.key_names() {
        out.push(("Key action", html! { "of " (k) }));
    }
    if s.requests == 0 {
        return out;
    }
    out.push(("Half under", html! { (ms(x.p50_ms)) }));
    out.push((
        "95% under",
        with_before(ms(x.p95_ms), c.map(|c| ms(c.previous_p95_ms)), previous),
    ));
    out.push(("Ten days", trend(&x.trend_p95_ms, days)));
    out.push((
        "Failed",
        html! {
            (with_before(pct(x.error_rate), c.map(|c| pct(c.previous_error_rate)), previous))
            @if let Some(e) = s.first_5xx.as_ref().filter(|_| s.errors > 0) {
                br; span.muted.small { "first: " } (exemplar(pid, e, tz))
            }
        },
    ));
    // The browser's failures on this route, by whether the server saw them
    // (#959).
    if let Some(b) = x
        .browser_failed
        .as_ref()
        .filter(|b| b.received + b.not_received + b.unknown > 0)
    {
        out.push(("In browsers", html! {
            span title="The browser's failed requests on this route that carried a trace id, checked against the server's trace filters" {
                (b.received) " received, " (b.not_received) " never reached the server"
                @if b.unknown > 0 { ", " (b.unknown) " unknown" }
            }
        }));
    }
    if let Some(e) = &s.slowest {
        out.push(("Slowest", exemplar(pid, e, tz)));
    }
    if !s.stores.is_empty() {
        out.push(("Data stores", stores(&s.stores)));
    }
    if !s.labels.is_empty() {
        out.push(("By label", labels(s)));
    }
    out
}

/// How the route moved since the release before, in words. An exact
/// difference is not known: both times are bounds.
fn moved(x: &Route, previous: Option<&str>) -> Markup {
    let Some(c) = x.change.as_ref() else {
        return html! { span.muted { "Nothing to compare" } };
    };
    let faster = c.p95_ms < c.previous_p95_ms;
    if !c.p95_clear || c.p95_ms == c.previous_p95_ms {
        return html! { span.muted { "No clear change" } };
    }
    let (word, tone) = if faster {
        ("Faster", Tone::Better)
    } else {
        ("Slower", Tone::Worse)
    };
    html! {
        (state(word, tone))
        " " span.muted.small { "was under " (ms(c.previous_p95_ms)) @if let Some(p) = previous { " in " (p) } }
    }
}

const UNDER: Column<'static> = ("95% under", true);
const CHANGE: Column<'static> = ("Change", true);
const FAILED: Column<'static> = ("Failed", false);

/// "POST /api/login".
fn name(s: &RouteStat) -> String {
    format!("{} {}", s.method, s.route)
}

fn line(
    pid: &str,
    tz: &str,
    x: &Route,
    previous: Option<&str>,
    days: &[String],
    longest: f64,
) -> Markup {
    let s = &x.stat;
    let requests = if s.requests == 1 {
        "request"
    } else {
        "requests"
    };
    let requests = format!("{} {requests}", compact(s.requests));
    let note = match s.key_names() {
        Some(k) => format!("Key action of {k}, {requests}"),
        None => requests,
    };
    list_line(&ListLine {
        id: None,
        cells: html! {
            (code_title(&name(s), &note))
            @if s.requests == 0 {
                (said_cell(UNDER, html! { span.muted { "No request" } }))
                (said_cell(CHANGE, html! { span.muted { "—" } }))
                (said_cell(FAILED, html! { span.muted { "—" } }))
            } @else {
                (bar_cell(UNDER.0, &ms(x.p95_ms), x.p95_ms / longest, Tone::Ink))
                (said_cell(CHANGE, moved(x, previous)))
                (said_cell(FAILED, html! {
                    @if s.errors > 0 { span.tone-text.tone-worse { (pct(x.error_rate)) " failed" } } @else { span.muted { "None failed" } }
                }))
            }
        },
        facts: facts(pid, tz, x, previous, days),
        actions: html! {},
        open: false,
    })
}

/// What a project without route stats sees: how to send them.
fn empty(pid: &str) -> Markup {
    html! {
        section.card.empty aria-labelledby="no-routes" {
            svg.art viewBox="0 0 96 72" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true" focusable="false" {
                rect x="8" y="14" width="80" height="16" rx="4" opacity=".5" {}
                rect x="8" y="40" width="80" height="16" rx="4" opacity=".3" {}
                circle cx="20" cy="22" r="2" fill="currentColor" {}
                circle cx="20" cy="48" r="2" fill="currentColor" opacity=".5" {}
            }
            div {
                h2 id="no-routes" { "No server routes yet" }
                p {
                    "Routes come from your backend. Install " code { "@openlens-obs/node" }
                    " and mount its Express middleware before your routes: every route template then gets its requests, "
                    "its share answered 5xx and its p95 here, sent as one small summary per route every 10 minutes, never one call per request. "
                    "Release comparisons then cover the backend, the key actions declared in the feature map first."
                }
                p { "Another Node framework can record each request itself with " code { "recordRequest" } ". The other server SDKs do not send route stats yet." }
                pre { code { "import { OpenLens } from \"@openlens-obs/node\";\nconst ol = new OpenLens({ host, key });\napp.use(ol.express()); // first, before the routes" } }
                div.actions { a.btn.sm href={ "/p/" (pid) "/settings/install" } { "Install guide" } }
            }
        }
    }
}

/// What the address asks of the list of routes.
#[derive(Debug, Clone, Copy, Default)]
pub struct RoutesAsk<'a> {
    /// Part of a method, a path or the feature of a key action.
    pub search: &'a str,
    /// The most failures first, instead of the slowest.
    pub failures: bool,
    /// Lines shown; the default when absent.
    pub limit: Option<usize>,
}

/// Lines shown first, and those *Show more* adds.
const LINES: usize = 25;

/// The routes that `ask` keeps, in its order: those without a request last.
fn asked<'a>(all: &'a [Route], ask: &RoutesAsk<'_>) -> Vec<&'a Route> {
    let wanted = ask.search.trim().to_lowercase();
    let mut kept: Vec<&Route> = all
        .iter()
        .filter(|x| {
            let key = x.stat.key_names().unwrap_or_default();
            let text = format!("{} {key}", name(&x.stat)).to_lowercase();
            text.contains(&wanted)
        })
        .collect();
    let slow = |a: &Route, b: &Route| b.p95_ms.total_cmp(&a.p95_ms);
    kept.sort_by(|a, b| {
        let none = (a.stat.requests == 0).cmp(&(b.stat.requests == 0));
        let first = if ask.failures {
            b.error_rate.total_cmp(&a.error_rate)
        } else {
            slow(a, b)
        };
        none.then(first)
            .then(slow(a, b))
            .then(b.stat.requests.cmp(&a.stat.requests))
    });
    kept
}

/// The slowest route against the next one: nothing when both are in the same
/// bucket, since which of them is slower is then not known.
fn slowest(all: &[Route]) -> Markup {
    let ranked = asked(all, &RoutesAsk::default());
    let mut busy = ranked.iter().filter(|x| x.stat.requests > 0);
    let (Some(a), Some(b)) = (busy.next(), busy.next()) else {
        return html! {};
    };
    if a.p95_ms <= b.p95_ms {
        return html! {};
    }
    list_sentence(html! {
        code { (name(&a.stat)) } " is the slowest: 95% of its requests are answered under " (ms(a.p95_ms))
        ". Next is " code { (name(&b.stat)) } ", under " (ms(b.p95_ms)) "."
    })
}

/// Quality › Routes.
pub fn routes_page(
    p: &ProjectInfo<'_>,
    b: &Board,
    f: &Filters,
    r: &Routes,
    ask: &RoutesAsk<'_>,
) -> Markup {
    let previous = r.previous_release.as_deref();
    let kept = asked(&r.routes, ask);
    let limit = ask.limit.unwrap_or(LINES).max(1);
    let longest = r.routes.iter().map(|x| x.p95_ms).fold(1.0, f64::max);
    let own = |failures: bool| -> Vec<(&str, &str)> {
        [
            ("search", Some(ask.search).filter(|s| !s.is_empty())),
            ("sort", failures.then_some("failures")),
        ]
        .into_iter()
        .filter_map(|(k, v)| Some((k, v?)))
        .collect()
    };
    let href = |page: &[(&str, &str)]| crate::explore::filtered_href(p.id, "/routes", f, page);
    let (slow, fails) = (href(&own(false)), href(&own(true)));
    let orders = [
        ("Slowest first", &slow, !ask.failures),
        ("Most failures first", &fails, ask.failures),
    ]
    .map(|(label, href, on)| Choice {
        label,
        count: None,
        href,
        on,
    });
    let sort: &[(&str, &str)] = if ask.failures {
        &[("sort", "failures")]
    } else {
        &[]
    };
    let more = (limit + LINES).to_string();
    let mut wider = own(ask.failures);
    wider.push(("limit", &more));
    layout_in(
        "Routes",
        Some(p),
        crate::components::context_bar_kept(p.id, b, f, "/routes", &own(ask.failures), false),
        html! {
            (page_head(&PageHead {
                title: "Routes",
                about: Some(html! {
                    "What your server answers, from the route stats your server SDK sends every 10 minutes. They carry no user, so only the environment applies. "
                    "When the SDK sends exemplars, the slowest request and the first failure open the replay of the session that made them, or show their trace id."
                }),
                line: html! {
                    @if !r.routes.is_empty() {
                        (shown_of(kept.len().min(limit), r.routes.len(), "routes", &format!("last {} days", r.days))) ". "
                        (compact(r.requests)) " requests, " (pct(r.errors as f64 / r.requests.max(1) as f64)) " answered 5xx."
                    }
                },
                actions: html! {
                    @if !r.routes.is_empty() {
                        (crate::page_parts::more_menu("routes-more", "More actions", html! { a href={ "/p/" (p.id) "/map" } { "Declare key actions" } }))
                    }
                },
            }))
            @if r.routes.is_empty() {
                (empty(p.id))
            } @else {
                section.card {
                    div.title-row {
                        h2 { "Server time" }
                        (crate::glossary::bubble("routes-list", "this list", html! {
                            "The time under which 95% of the requests are answered. It is the upper bound of a range of times, not an exact measure. The change is against the release before, and shows only when it is clear."
                            @if r.routes.iter().all(|x| x.stat.stores.is_empty()) {
                                " The time spent in data stores is not measured. With the Node SDK, call "
                                code { "ol.instrumentPg(pool)" } " for each Postgres pool, and "
                                code { "ol.captureOutgoing()" } " for outgoing HTTP calls."
                            }
                        }))
                    }
                    (slowest(&r.routes))
                    div.list-head {
                        (search_box(&format!("/p/{}/routes", p.id), "search", "Find a route", ask.search, f, sort))
                        (choice_menu("routes-order", "Order", &orders))
                    }
                    @if kept.is_empty() {
                        p.muted { "No route has “" (ask.search) "” in its method, its path or its feature." }
                    } @else {
                        (names("Route", &[UNDER, CHANGE, FAILED]))
                        @for x in kept.iter().take(limit) { (line(p.id, &f.tz, x, previous, &r.trend_days, longest)) }
                        @if kept.len() > limit { (show_more(&href(&wider), "Show more")) }
                    }
                }
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use openlens_engine::routes::{BUCKETS, LabelStat};

    fn info() -> ProjectInfo<'static> {
        ProjectInfo {
            id: "app",
            name: "App",
            key: "k",
        }
    }

    fn routes(list: Vec<Route>) -> Routes {
        Routes {
            environment: "production".into(),
            days: 10,
            requests: list.iter().map(|r| r.stat.requests).sum(),
            errors: 0,
            release: None,
            previous_release: None,
            trend_days: Vec::new(),
            routes: list,
            note: None,
        }
    }

    #[test]
    fn without_route_stats_the_page_explains_the_node_sdk_instead_of_zeros() {
        let html = routes_page(
            &info(),
            &Board::default(),
            &Filters::default(),
            &routes(Vec::new()),
            &RoutesAsk::default(),
        )
        .into_string();
        assert!(html.contains("@openlens-obs/node") && !html.contains("<table"));
    }

    #[test]
    fn a_route_draws_its_trend_and_names_its_key_action() {
        let days: Vec<String> = (1..=4).map(|d| format!("2026-11-0{d}")).collect();
        let route = Route {
            stat: RouteStat {
                method: "POST".into(),
                route: "/api/login".into(),
                requests: 40,
                buckets: vec![0; BUCKETS],
                key_of: Some("sign-in".into()),
                ..RouteStat::default()
            },
            error_rate: 0.0,
            p50_ms: 10.0,
            p95_ms: 50.0,
            trend_p95_ms: vec![Some(25.0), None, Some(50.0), Some(250.0)],
            change: None,
            p95_range: None,
            browser_failed: None,
        };
        let mut r = routes(vec![route]);
        r.trend_days = days;
        let ask = RoutesAsk::default();
        let html =
            routes_page(&info(), &Board::default(), &Filters::default(), &r, &ask).into_string();
        assert!(html.contains("<path class=\"trend\"") && html.contains("Key action"));
        assert!(!html.contains("style="), "sizes are SVG attributes (CSP)");
    }

    fn route(path: &str, errors: i64, slowest: Option<Exemplar>, first: Option<Exemplar>) -> Route {
        Route {
            stat: RouteStat {
                method: "GET".into(),
                route: path.into(),
                requests: 40,
                errors,
                buckets: vec![0; BUCKETS],
                slowest,
                first_5xx: first,
                ..RouteStat::default()
            },
            error_rate: errors as f64 / 40.0,
            p50_ms: 10.0,
            p95_ms: 50.0,
            trend_p95_ms: Vec::new(),
            change: None,
            p95_range: None,
            browser_failed: None,
        }
    }

    fn page(list: Vec<Route>) -> String {
        page_of(list, &RoutesAsk::default())
    }

    fn page_of(list: Vec<Route>, ask: &RoutesAsk<'_>) -> String {
        let f = Filters::default();
        routes_page(&info(), &Board::default(), &f, &routes(list), ask).into_string()
    }

    /// The routes of the page, in its order.
    fn order(html: &str) -> Vec<&str> {
        html.split("<strong><code>GET ")
            .skip(1)
            .filter_map(|x| x.split('<').next())
            .collect()
    }

    #[test]
    fn the_slowest_route_comes_first_or_the_one_that_fails_most() {
        let of = |path: &str, p95_ms: f64, errors: i64| Route {
            p95_ms,
            ..route(path, errors, None, None)
        };
        let mut silent = of("/silent", 0.0, 0);
        silent.stat.requests = 0;
        silent.stat.key_of = Some("sign-in".into());
        let list = vec![
            silent,
            of("/a", 50.0, 9),
            of("/b", 500.0, 1),
            of("/c", 100.0, 0),
        ];
        assert_eq!(order(&page(list.clone())), ["/b", "/c", "/a", "/silent"]);
        let failures = RoutesAsk {
            failures: true,
            ..RoutesAsk::default()
        };
        assert_eq!(
            order(&page_of(list.clone(), &failures)),
            ["/a", "/b", "/c", "/silent"]
        );
        // By its method, its path or the feature of its key action.
        for (search, found) in [
            ("get /B", vec!["/b"]),
            ("SIGN-in", vec!["/silent"]),
            ("zz", vec![]),
        ] {
            let ask = RoutesAsk {
                search,
                ..RoutesAsk::default()
            };
            assert_eq!(order(&page_of(list.clone(), &ask)), found, "{search}");
        }
        // Every order keeps the mark of a key action.
        assert!(row_of(&page(list), "/silent").contains("Key action of sign-in"));
    }

    /// Two routes in the same bucket have no order between them.
    #[test]
    fn the_sentence_names_the_two_slowest_with_their_bounds_or_nothing() {
        let of = |path: &str, p95_ms: f64| Route {
            p95_ms,
            ..route(path, 0, None, None)
        };
        let html = page(vec![of("/a", 100.0), of("/b", 1000.0), of("/c", 500.0)]);
        let said = html.split("list-sentence").nth(1).unwrap();
        let said = said.split("</p>").next().unwrap();
        assert!(
            said.contains("GET /b") && said.contains("under 1000 ms"),
            "{said}"
        );
        assert!(
            said.contains("GET /c") && said.contains("under 500 ms"),
            "{said}"
        );
        for same in [
            vec![of("/a", 500.0), of("/b", 500.0)],
            vec![of("/a", 500.0)],
        ] {
            assert!(!page(same).contains("list-sentence"));
        }
    }

    /// Only a change the engine calls clear has a word and a colour.
    #[test]
    fn a_change_is_said_only_when_it_is_clear() {
        let row = |before: f64, now: f64, p95_clear: bool| {
            let mut x = route("/a", 0, None, None);
            x.change = Some(openlens_engine::routes::Change {
                p95_ms: now,
                previous_p95_ms: before,
                p95_clear,
                ..Default::default()
            });
            page(vec![x])
        };
        let (faster, slower) = (row(500.0, 100.0, true), row(100.0, 500.0, true));
        assert!(faster.contains("Faster") && faster.contains("tone-better"));
        assert!(!faster.contains("tone-worse"), "{faster}");
        assert!(slower.contains("Slower") && slower.contains("tone-worse"));
        let unclear = row(500.0, 100.0, false);
        assert!(unclear.contains("No clear change"), "{unclear}");
        for word in ["Faster", "Slower", "tone-better", "tone-worse"] {
            assert!(!unclear.contains(word), "{word}: {unclear}");
        }
    }

    /// #772: a route shows each kind's share of the time and its calls per
    /// request; a page where no route measures it says how to get it.
    #[test]
    fn data_stores_show_their_share_only_where_measured() {
        let mut db = route("/api/tasks", 0, None, None);
        db.stat.stores = vec![StoreStat {
            kind: "postgresql".into(),
            calls: 120,
            calls_max: 9,
            calls_per_request: 3.0,
            time_share: 0.6,
            wait_share: 0.1,
            wait_ms: 400.0,
            ..StoreStat::default()
        }];
        let html = page(vec![db, route("/api/other", 0, None, None)]);
        assert!(html.contains("Data stores"));
        let tasks = row_of(&html, "/api/tasks");
        assert!(
            tasks.contains("Postgres") && tasks.contains("waiting for a connection"),
            "{tasks}"
        );
        assert!(!row_of(&html, "/api/other").contains("Postgres"));
        assert!(!html.contains("is not measured"));
        let bare = page(vec![route("/api/other", 0, None, None)]);
        assert!(!bare.contains("Data stores") && bare.contains("instrumentPg"));
    }

    /// #1239: a route opens on its labels, and on what has none.
    #[test]
    fn a_route_shows_its_requests_by_label_only_when_the_app_gives_one() {
        let mut mcp = route("/mcp", 0, None, None);
        let label = |label: &str, requests: i64| LabelStat {
            label: label.into(),
            requests,
            p95_ms: 250.0,
            ..LabelStat::default()
        };
        mcp.stat.labels = vec![label("mcp:list_tasks", 25), label("mcp:<b>", 5)];
        let html = page(vec![mcp, route("/api/other", 0, None, None)]);
        let row = row_of(&html, "/mcp");
        assert!(row.contains("<code>mcp:list_tasks</code>"), "{row}");
        assert!(row.contains("10 requests without a label"), "{row}");
        assert!(!row.contains("mcp:<b>"), "escaped: {row}");
        assert!(!row_of(&html, "/api/other").contains("By label"));
    }

    /// The line of the route `path`, with what it opens on.
    fn row_of<'a>(html: &'a str, path: &str) -> &'a str {
        html.split("<details class=\"lline\"")
            .find(|r| r.contains(&format!(" {path}</code></strong>")))
            .and_then(|r| r.split("</details>").next())
            .unwrap_or_default()
    }

    /// #629: a slow request from a recorded session opens that replay at
    /// its time; one from a session without a recording shows its trace id
    /// instead, never a replay link.
    #[test]
    fn a_recorded_slow_request_opens_its_replay_at_its_time_otherwise_its_trace_id() {
        let time = "2026-11-20T10:02:03.000Z";
        let ex = |session: &str, replay: bool| Exemplar {
            ms: 2400.0,
            time: time.into(),
            status: 200,
            trace_id: Some("4bf92f3577b34da6a3ce929d0e0e4736".into()),
            session_id: Some(session.into()),
            replay,
            stores: Vec::new(),
        };
        let html = page(vec![
            route("/recorded", 0, Some(ex("rec-session", true)), None),
            route("/plain", 0, Some(ex("plain-session", false)), None),
        ]);
        let at = format!("/p/app/replays/rec-session?at={}", url_enc(time));
        assert!(row_of(&html, "/recorded").contains(&at), "{html}");
        let plain = row_of(&html, "/plain");
        assert!(
            !plain.contains("/replays/") && plain.contains("4bf92f3577b34da6a3ce929d0e0e4736"),
            "{plain}"
        );
        assert!(
            !crate::tests::has_iso_time(&html),
            "times as the reader reads them: {html}"
        );
    }

    /// #629: the first 5xx shows in the line of a route that answered
    /// any; a route without exemplars shows no link and no made-up value.
    #[test]
    fn the_first_5xx_shows_only_where_one_was_kept_and_no_exemplar_means_no_link() {
        let first = Exemplar {
            ms: 30.0,
            time: "2026-11-20T10:00:00.000Z".into(),
            status: 503,
            session_id: Some("fail-session".into()),
            replay: true,
            ..Exemplar::default()
        };
        let html = page(vec![
            route("/failing", 4, None, Some(first)),
            route("/bare", 4, None, None),
        ]);
        let failing = row_of(&html, "/failing");
        assert!(
            failing.contains("first:") && failing.contains("/replays/fail-session?at="),
            "{failing}"
        );
        let bare = row_of(&html, "/bare");
        assert!(!bare.is_empty(), "{html}");
        assert!(
            !bare.contains("<a") && !bare.contains("first:") && !bare.contains(" at "),
            "nothing made up: {bare}"
        );
    }

    #[test]
    fn a_route_says_how_many_browser_failures_never_reached_the_server() {
        let mut hit = route("/api/tasks/:id", 0, None, None);
        hit.browser_failed = Some(openlens_engine::reach::read::RouteReach {
            received: 1,
            not_received: 3,
            unknown: 0,
        });
        let quiet = route("/api/quiet", 0, None, None);
        let html = page(vec![hit, quiet]);
        assert!(row_of(&html, "/api/tasks/:id").contains("3 never reached the server"));
        assert!(!row_of(&html, "/api/quiet").contains("never reached"));
    }
}
