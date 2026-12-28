//! A release compared, by layer (#615, #623, #1145): the measures of
//! Browser, Backend and Features, each before and now with its interval
//! and its samples, beside the board's finding on it and on the Releases page; and on
//! the Releases page, what the owner or their agent concluded, and the
//! routes with their top server error and the browser sessions that made
//! the request (#593 C). Nothing here says a measure is better or worse.

use super::*;
use crate::routes_page::{exemplar, ms, with_before};
use crate::tables::Col;
use openlens_engine::board_verdict::Layer;
use openlens_engine::findings::Finding;
use openlens_engine::verdict_backend::{ComparedRoute, LatestCompared};

/// A conclusion as a tag: the word, a tone, and an icon so that the colour
/// is never the only signal.
pub(crate) fn conclusion_tag(word: &str) -> Markup {
    let (class, glyph) = match openlens_engine::analysed::tone(word) {
        "good" => ("tag tone-good", Some("task")),
        "bad" => ("tag tone-bad", Some("down")),
        "warn" => ("tag tone-warn", None),
        _ => ("tag", None),
    };
    html! { span class=(class) { @if let Some(g) = glyph { (icon(g)) } (word.replace('_', " ")) } }
}

/// What a finding concludes, with its reason, its author and its date; or
/// that nobody analysed it yet.
pub(crate) fn concluded(f: Option<&Finding>) -> Markup {
    html! {
        @match f {
            Some(f) => {
                (conclusion_tag(&f.latest.said.conclusion))
                " " span { (f.latest.said.reason) }
                " " span.muted.small { (f.byline()) }
                @if let Some(c) = &f.changed_since { " " span.muted.small { (c) } }
            }
            None => span.muted { (openlens_engine::verdict::NOT_ANALYSED) },
        }
    }
}

/// The measures by layer: each with its value before and now, its
/// interval and its samples, and a *Key* tag on a key action's route.
pub(crate) fn layers(layers: &[Layer]) -> Markup {
    html! {
        @if !layers.is_empty() {
            div.layers {
                @for g in layers {
                    div.layer {
                        h3 { (icon(match g.name { "Features" => "layers", "Backend" => "code", _ => "globe" })) (g.name) }
                        @for r in &g.rows {
                            div.check {
                                span.mark aria-hidden="true" { "·" }
                                span {
                                    (r.label)
                                    @if r.key { " " span.tag.tone-accent title="A key action in the feature map" { "Key" } }
                                    @if r.interval.is_some() || r.sample.is_some() {
                                        br;
                                        span.muted.small {
                                            @if let Some(i) = &r.interval { (i) }
                                            @if let Some(n) = &r.sample { @if r.interval.is_some() { ", " } "n " (n) }
                                        }
                                    }
                                }
                                span.fromto {
                                    @if let Some(p) = &r.from { (p) " → " }
                                    (r.to)
                                }
                            }
                        }
                        @if g.more > 0 { p.muted.small { (g.more) " more in the release report" } }
                    }
                }
            }
        }
    }
}

/// One route, before and now.
fn route_row(pid: &str, tz: &str, x: &ComparedRoute, previous: Option<&str>) -> Markup {
    html! {
        tr {
            th scope="row" {
                span.tag.mono { (x.method) } " " code { (x.route) }
                @if let Some(k) = x.key_names() {
                    " " span.tag.tone-accent title={ "Key action of " (k) } { "Key action" }
                }
            }
            td.num { (with_before(compact(x.requests), x.previous_requests.map(compact), None)) }
            td.num { (with_before(pct(x.error_rate), x.previous_error_rate.map(pct), previous)) }
            td.num {
                (with_before(ms(x.p95_ms), x.previous_p95_ms.map(ms), previous))
                // Its slowest request (#629).
                @if let Some(e) = &x.slowest { br; span.muted.small { "slowest: " } (exemplar(pid, e, tz)) }
            }
            td {
                @match &x.top_error {
                    Some(e) => {
                        code { (e.sample.chars().take(80).collect::<String>()) }
                        span.muted.small { " · " (e.count) " times" @if e.users > 0 { ", " (e.users) " users" } }
                    }
                    None => span.muted { "—" },
                }
            }
            td {
                @if x.sessions.is_empty() {
                    span.muted { "—" }
                } @else {
                    @for (i, s) in x.sessions.iter().enumerate() {
                        @if i > 0 { ", " }
                        @let short = s.session.get(..8).unwrap_or(&s.session);
                        @if s.replay {
                            a.small href={ "/p/" (pid) "/replays/" (url_enc(&s.session)) "?at=" (url_enc(&s.at)) } title="Replay this session" {
                                (icon("play")) " " (short)
                            }
                        } @else {
                            span.small.mono title="Not recorded" { (short) }
                        }
                    }
                }
            }
        }
    }
}

/// The newest release compared by layer, with its finding and its routes,
/// times in `tz`. Without server stats, one line says how to get them.
pub(crate) fn latest(pid: &str, l: &LatestCompared, tz: &str) -> Markup {
    let previous = l.previous_release.as_deref();
    html! {
        section.card.wide aria-labelledby="ver-h" {
            h2 id="ver-h" { "Release " code { (l.release) } " compared" }
            p.muted.small {
                @match previous {
                    Some(p) => { "With " (p) ", in " (l.environment) ". The interval is where the difference lies 95 times in 100, however often you look; n is the sample before and now." }
                    None => { "In " (l.environment) ", with nothing before it to compare with." }
                }
            }
            p { (concluded(l.finding.as_ref())) }
            (layers(&l.layers))
            // Runtime (#631): its line, or how to get one.
            // No server stats at all: one line for both, not two.
            @match (&l.runtime, l.backend) {
                (Some(rt), _) => (crate::release_runtime::line(rt, previous)),
                (None, true) => (crate::release_runtime::missing()),
                (None, false) => {}
            }
            @if !l.backend {
                @if l.runtime.is_some() {
                    p.muted.small { "No server route stats for this release. The Node SDK sends them (Quality › Routes)." }
                } @else {
                    p.muted.small { "No server stats for this release: its backend is not compared. The Node SDK sends them (Quality › Routes); a server without its middleware calls " code { "ol.captureRuntime()" } " once at start-up." }
                }
            }
            @if let Some(n) = &l.note { p.muted.small { (n) } }
        }
        @if !l.routes.is_empty() {
            (crate::tables::TableCard {
                label: "Routes of the release",
                head: html! {
                    h2 { "Routes of the release" }
                    a href={ "/p/" (pid) "/routes?env=" (url_enc(&l.environment)) } { "All routes" }
                },
                cols: &[
                    Col::Shown("Route"), Col::Num("Requests"), Col::Num("5xx"), Col::Num("p95"),
                    Col::Shown("Top server error"), Col::Shown("Sessions"),
                ],
                body: html! { @for x in &l.routes { (route_row(pid, tz, x, previous)) } },
                foot: html! {},
            }
            .render())
        }
    }
}

/// A finding on `release`, for the tests.
#[cfg(test)]
pub(crate) fn finding(release: &str, conclusion: &str, reason: &str) -> Finding {
    use openlens_engine::findings::{Kind, Said, Version};
    Finding {
        id: 7,
        kind: Kind::Release,
        subject: release.into(),
        name: release.into(),
        environment: "production".into(),
        latest: Version {
            at: "2026-12-27T10:00:00Z".into(),
            author: "claude".into(),
            said: Said {
                conclusion: conclusion.into(),
                reason: reason.into(),
                priority: None,
                next_step: None,
                numbers: Vec::new(),
                numbers_more: 0,
            },
        },
        versions_count: 1,
        versions: Vec::new(),
        changed_since: None,
        closed: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openlens_engine::board_verdict::Row;
    use openlens_engine::routes::Exemplar;
    use openlens_engine::verdict_backend::{RouteSession, TopError};

    fn compared(backend: bool, routes: Vec<ComparedRoute>) -> LatestCompared {
        let mut layers = vec![Layer {
            name: "Browser",
            rows: vec![Row {
                label: "Sessions with errors".into(),
                from: Some("2.0%".into()),
                to: "2.1%".into(),
                interval: Some("-1.9 to +2.3 points".into()),
                sample: Some("500 → 400".into()),
                key: false,
            }],
            more: 0,
        }];
        if backend {
            layers.push(Layer {
                name: "Backend",
                rows: vec![Row {
                    label: "POST /api/auth/sign-in 5xx".into(),
                    from: Some("0.0%".into()),
                    to: "100.0%".into(),
                    key: true,
                    ..Row::default()
                }],
                more: 4,
            });
        }
        LatestCompared {
            release: "v2".into(),
            environment: "production".into(),
            previous_release: Some("the 7 days before".into()),
            verdict: None,
            finding: None,
            layers,
            backend,
            routes,
            runtime: None,
            note: None,
        }
    }

    fn sign_in() -> ComparedRoute {
        ComparedRoute {
            method: "POST".into(),
            route: "/api/auth/sign-in".into(),
            key_of: Some("sign-in".into()),
            shared_with: Vec::new(),
            requests: 300,
            previous_requests: Some(280),
            error_rate: 1.0,
            previous_error_rate: Some(0.0),
            interval: Some((0.98, 1.0)),
            p95_ms: 50.0,
            previous_p95_ms: Some(50.0),
            top_error: Some(TopError {
                fingerprint: "Error: pool @ db.js".into(),
                sample: "Error: pool <exhausted>".into(),
                users: 3,
                count: 9,
            }),
            sessions: vec![
                RouteSession {
                    session: "recorded-session".into(),
                    at: "2026-11-20T10:00:00Z".into(),
                    replay: true,
                },
                RouteSession {
                    session: "plain-session".into(),
                    at: "2026-11-20T10:01:00Z".into(),
                    replay: false,
                },
            ],
            slowest: None,
        }
    }

    #[test]
    fn a_release_shows_its_numbers_by_layer_and_its_routes_and_no_verdict() {
        let html = latest("p1", &compared(true, vec![sign_in()]), "UTC").into_string();
        let browser = html.split("<h3>").nth(1).unwrap_or_default();
        assert!(
            browser.contains("-1.9 to +2.3 points") && browser.contains("n 500 → 400"),
            "{browser}"
        );
        let backend = html
            .split("<h3>")
            .find(|g| g.contains("Backend"))
            .unwrap_or_default();
        assert!(
            backend.contains("/api/auth/sign-in") && backend.contains(">Key<"),
            "{backend}"
        );
        assert!(backend.contains("4 more"), "{backend}");
        // Nobody concluded: said, and no word on what the numbers mean.
        assert!(html.contains("Not analysed yet"), "{html}");
        for word in ["regressed", "healthy", "worse", "better"] {
            assert!(!html.contains(word), "{word}: {html}");
        }
        let table = &html[html.find("Routes of the release").unwrap_or(0)..];
        assert!(
            table.contains("Error: pool &lt;exhausted&gt;"),
            "escaped: {table}"
        );
        // A recorded session opens its replay at the time; another is named only.
        assert!(
            table.contains("/p/p1/replays/recorded-session?at="),
            "{table}"
        );
        assert!(!table.contains("/replays/plain-session"), "{table}");
        assert!(
            !html.contains("style=")
                && !crate::palette_script::without_palette(&html).contains("<script")
        );
    }

    #[test]
    fn a_finding_is_shown_with_its_author_and_date_and_escaped() {
        let mut l = compared(false, Vec::new());
        l.finding = Some(finding("v2", "regressed", "<b>Checkout</b> fails"));
        let html = latest("p1", &l, "UTC").into_string();
        assert!(html.contains("regressed") && html.contains("by claude"));
        assert!(html.contains("27 Dec 2026"), "{html}");
        assert!(html.contains("&lt;b&gt;Checkout"), "{html}");
        assert!(!html.contains("Not analysed yet"), "{html}");
    }

    #[test]
    fn without_server_stats_one_line_says_so_and_no_backend_or_table_shows() {
        let html = latest("p1", &compared(false, Vec::new()), "UTC").into_string();
        assert!(html.contains("backend is not compared"), "{html}");
        assert!(!html.contains("Backend") && !html.contains("Routes of the release"));
        assert!(!html.contains("5xx"), "no empty numbers: {html}");
    }

    /// #629: a route names its slowest request, which opens the replay at
    /// its time when recorded.
    #[test]
    fn a_route_names_its_slowest_request_opening_its_replay() {
        let time = "2026-11-20T10:02:03.000Z";
        let mut slow = sign_in();
        slow.route = "/api/export".into();
        slow.sessions.clear();
        slow.slowest = Some(Exemplar {
            ms: 2400.0,
            time: time.into(),
            session_id: Some("slow-session".into()),
            replay: true,
            ..Exemplar::default()
        });
        let html = latest("p1", &compared(true, vec![slow, sign_in()]), "UTC").into_string();
        let table = &html[html.find("Routes of the release").unwrap_or(0)..];
        let rows: Vec<&str> = table.split("<tr>").collect();
        let row = |r: &str| {
            rows.iter()
                .find(|x| x.contains(r))
                .copied()
                .unwrap_or_default()
        };
        let at = format!("/p/p1/replays/slow-session?at={}", url_enc(time));
        assert!(row("/api/export").contains(&at), "{table}");
        assert!(!row("/api/auth/sign-in").contains("slowest"), "{table}");
        assert!(!crate::tests::has_iso_time(&html), "{html}");
    }
}
