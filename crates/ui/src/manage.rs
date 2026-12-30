//! Errors and the replay player.
//!
//! Moved out of `lib.rs` as is (#307).

use super::*;
use crate::tables::Col;

/// Where an error group was raised (#624): a tag.
fn origin_tag(server: bool) -> Markup {
    html! {
        @if server {
            span.tag.tone-accent title="Raised on a server, sent by a server SDK" { (icon("code")) "Server" }
        } @else {
            span.tag.tone-info title="Raised in the browser" { (icon("globe")) "Browser" }
        }
    }
}

/// The browser sessions of a server error group (#624): a replay link
/// when the session was recorded, else its user; or why there are none.
fn linked_sessions(pid: &str, g: &openlens_engine::ErrorGroup) -> Markup {
    html! {
        @if g.linked.is_empty() {
            span.muted.small { "No browser session linked: the requests carried no OpenLens session and no trace id the browser also sent." }
        } @else {
            span.small { "Browser sessions: " }
            @for (i, s) in g.linked.iter().enumerate() {
                @if i > 0 { ", " }
                @if s.replay {
                    a.small href={ "/p/" (pid) "/replays/" (url_enc(&s.session)) "?at=" (url_enc(&s.last_seen)) } title="Replay this session" {
                        (icon("play")) " " (s.user.as_deref().unwrap_or("Replay"))
                    }
                } @else {
                    span.small.mono title="Not recorded" { (s.user.as_deref().unwrap_or(s.session.get(..8).unwrap_or(&s.session))) }
                }
                @if s.interrupted {
                    span.small.muted title="Linked only through requests the visitor interrupted: the page was hidden or the request aborted" { " (interrupted by the visitor)" }
                }
            }
        }
    }
}

/// Error groups, most users first, of one origin or all (#624).
pub fn errors(
    p: &ProjectInfo<'_>,
    b: &Board,
    groups: &[openlens_engine::ErrorGroup],
    original: &[Option<openlens_errors::Original>],
    f: &Filters,
    origin: openlens_engine::Origin,
    backend: ErrorsBackend<'_>,
) -> Markup {
    use openlens_engine::Origin;
    let list = |v: &[(String, i64)]| {
        v.iter()
            .map(|(k, n)| format!("{k} ({n})"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let action = match origin {
        Origin::All => "/errors".to_owned(),
        o => format!("/errors?origin={}", o.as_str()),
    };
    let origin_href = |o: Origin| match o {
        Origin::All => crate::explore::filtered_href(p.id, "/errors", f, &[]),
        o => crate::explore::filtered_href(p.id, "/errors", f, &[("origin", o.as_str())]),
    };
    let period = backend.period;
    // A period of whole days ends yesterday: the way to the errors of today.
    let today = period.today().map(|d| {
        let on_today = Filters {
            window: openlens_engine::Window::Range { from: d, to: d },
            ..f.clone()
        };
        let own = [("origin", origin.as_str())];
        let own: &[(&str, &str)] = if origin == Origin::All { &[] } else { &own };
        crate::explore::filtered_href(p.id, "/errors", &on_today, own)
    });
    let none = match origin {
        Origin::All => "No errors in this period.",
        Origin::Browser => "No browser errors in this period.",
        Origin::Server => {
            "No server errors in this period. A server SDK sends them (see sdk/SERVER.md)."
        }
    };
    layout_in(
        "Errors",
        Some(p),
        context_bar(p.id, b, f, &action, true),
        html! {
            (crate::page_head(&crate::PageHead {
                title: "Errors",
                about: Some(html! { "Errors nobody caught, in the browser and on the server, grouped by cause, most users first. A server error links to the browser sessions that made the request." }),
                line: html! {
                    (crate::days_read(&period.from, &period.to)) "."
                    @if let Some(href) = &today { " Today is not in it: " a href=(href) { "see today" } "." }
                },
                actions: html! {},
            }))
            nav.section-tabs aria-label="Origin" {
                @for (o, label) in [(Origin::All, "All"), (Origin::Browser, "Browser"), (Origin::Server, "Server")] {
                    a href=(origin_href(o)) aria-current=[(o == origin).then_some("page")] { (label) }
                }
            }
            @if groups.is_empty() {
                (empty_state("alert", none, None))
            } @else {
                (crate::tables::TableCard {
                    label: "Error groups",
                    head: html! {},
                    cols: &[
                        Col::Shown("Error"), Col::Num("Users"), Col::Num("Sessions"), Col::Num("Times"),
                        Col::Shown("Roles"), Col::Shown("Releases"), Col::Shown("Where"), Col::Shown("Last seen"),
                        Col::Shown("Last user"), Col::Hidden("Replay"),
                    ],
                    body: html! { @for (i, g) in groups.iter().enumerate() {
                        tr {
                            th scope="row" {
                                span.ev.ev-error title="Error" { (icon("alert")) span.sr-only { "Error: " } (g.sample.chars().take(160).collect::<String>()) }
                                " " (origin_tag(g.server))
                                br;
                                @if g.server { (linked_sessions(p.id, g)) br; }
                                @if let Some(Some(o)) = original.get(i) {
                                    span.small.mono title="Resolved with the release's source map" {
                                        (icon("route")) " " (o.source) ":" (o.line) @if let Some(n) = &o.name { " · " (n) }
                                    }
                                } @else {
                                    @let place = g.fingerprint.rsplit(" @ ").next().unwrap_or("");
                                    @if place != "?" { span.muted.small.mono { (place) } }
                                }
                            }
                            td.num { strong { (compact(g.users)) } }
                            td.num { (compact(g.sessions)) }
                            td.num.muted { (compact(g.count)) }
                            td.small { (list(&g.roles)) }
                            td.small { (list(&g.releases)) }
                            td.path { (list(&g.places)) }
                            td.when.muted { (local_time(&g.last_seen, &f.tz, false)) }
                            td { @if let Some(u) = &g.last_user { (crate::tables::user_cell(p.id, u)) } }
                            td { @if let Some(s) = &g.last_session {
                                a.icon-link href={ "/p/" (p.id) "/replays/" (url_enc(s)) "?at=" (url_enc(&g.last_seen)) } title="Replay the latest occurrence" aria-label="Replay the latest occurrence" { (icon("play")) }
                            } }
                        }
                    } },
                    foot: html! { div.pager { span { (groups.len()) (if groups.len() == 1 { " group" } else { " groups" }) " · most users first · times in " (f.tz) } } },
                }
                .render())
            }
            @if !backend.unread.is_empty() {
                p.alert role="alert" { "Could not be read now: " (backend.unread.join(", ")) "." }
            }
            @if let Some(r) = backend.failed.filter(|r| origin != Origin::Server && r.failed + r.interrupted > 0) {
                (failed_requests(r, &f.tz))
            }
            @if let Some(r) = backend.routes.filter(|r| !r.routes.is_empty()) {
                (server_routes(p.id, r))
            }
            @if let Some(d) = backend.dependencies {
                (crate::dependencies_table::dependencies(d))
            }
        },
    )
}

/// The browser's failed requests on the Errors page (#971): the real
/// failures, and apart those the visitor interrupted, which are not errors.
/// The real ones split by whether the server saw them (#959), with the
/// latest traced ones.
fn failed_requests(r: &openlens_engine::FailedRequests, tz: &str) -> Markup {
    html! {
        section.card { p {
            (icon("globe")) " Browser: " strong { (compact(r.failed)) }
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
        @if !r.recent.is_empty() {
            (reach_split(&r.reach, &r.recent, tz))
        } }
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
        table.small {
            thead { tr { th { "When" } th { "Request" } th { "Browser got" } th { "Server" } } }
            tbody {
                @for c in recent {
                    tr {
                        td.when.muted { (local_time(&c.time, tz, true)) }
                        td.path { (c.method.as_deref().unwrap_or("")) " " (c.path.as_deref().unwrap_or("?")) }
                        td.num { @if c.status == 0 { "no response" } @else { (c.status) } }
                        td {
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
                            br; code.small title="Trace id: select it to copy" { (c.trace_id) }
                        }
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
        section.card { p {
            (icon("route")) " Server: " strong { (pct(r.errors as f64 / r.requests.max(1) as f64)) }
            " of " (compact(r.requests)) " requests answered 5xx over the last " (r.days) " days"
            ". " a href={ "/p/" (pid) "/routes" } { "Routes →" }
        } }
    }
}

/// The replay player page. The player script (rrweb Replayer, MIT) is the
/// only script the dashboard serves (D-011). `comments` is none when they
/// cannot be read.
pub fn player(
    p: &ProjectInfo<'_>,
    session: &str,
    at: Option<&str>,
    t: Option<u64>,
    comments: Option<&[openlens_meta::ReplayComment]>,
    viewer: RowActions<'_>,
    view: &crate::ReplayView<'_>,
) -> Markup {
    use crate::replay_story as story;
    let (unread, comments) = (comments.is_none(), comments.unwrap_or_default());
    let who = view
        .recordings
        .iter()
        .find(|r| r.session_id == session)
        .map(|r| r.distinct_id.as_str());
    let base = format!("/p/{}/replays/{}", p.id, url_enc(session));
    let may_delete = |c: &openlens_meta::ReplayComment| {
        viewer
            .me
            .is_some_and(|(id, admin)| admin || id == c.user_id)
    };
    // `?confirm=delete&item=<id>`: the dialog deleting that comment (#681).
    let deleting = comments.iter().find(|c| {
        may_delete(c) && Pending::asks(viewer.pending, Confirm::Delete, &c.id.to_string())
    });
    // A link to a comment holds its moment: it opens the fold, with or
    // without a script.
    let pinned = unread
        || deleting.is_some()
        || t.is_some_and(|t| comments.iter().any(|c| u64::try_from(c.at_ms) == Ok(t)));
    let data: Vec<serde_json::Value> = comments
        .iter()
        .map(|c| serde_json::json!({ "id": c.id, "ms": c.at_ms, "body": c.body, "author": c.author }))
        .collect();
    let data = serde_json::Value::Array(data).to_string();
    // The trail ends on the person (#1061): `… › Replays › u276`.
    let mut crumbs = crate::shell::Crumbs::of("Replays", Some(p));
    if let Some(last) = crumbs.0.last_mut() {
        last.1 = Some(format!("/p/{}/replays", p.id));
    }
    crumbs.0.push((who.unwrap_or(session).to_owned(), None));
    crate::shell::layout_with(
        "Replay",
        Some(p),
        &crumbs,
        html! {
            (story::header(p, who.unwrap_or("A visitor"), view, session))
            link rel="stylesheet" href=(crate::player_css_href());
            div.replay-grid {
                section.card.replay-main aria-label="Recording (masked inputs)" {
                    div #ol-player data-src={ (base) "/events.json" } data-timeline={ (base) "/timeline.json" } data-at=[at] data-t=[t] data-comments=(data) data-frictions=[story::markers(view)] {
                        p.muted.ol-loading { "Loading the recording…" }
                        noscript { p { "The video needs JavaScript. What happened is told beside it, or below it on a phone." } }
                    }
                }
                (story::panel(&base, view))
            }
            section.card.wide.comments aria-label="Comments" {
                details open[pinned] {
                    summary { "Comments (" (if unread { "not read".to_owned() } else { comments.len().to_string() }) ")" }
                    @if unread { p.muted.small { "The comments cannot be read right now." } }
                    @else if comments.is_empty() { p.muted.small { "None yet. Pause where something happens and say what you see." } }
                    @else {
                        ol.comment-list {
                            @for c in comments {
                                li id={ "c" (c.id) } {
                                    a.ol-c-at href={ (base) "?t=" (c.at_ms) "#c" (c.id) } data-t=(c.at_ms) { (duration(c.at_ms as f64 / 1000.0)) }
                                    " "
                                    span.comment-body { (c.body) }
                                    span.muted.small { " — " (c.author) " · " (local_time(&c.created_at, view.tz, false)) }
                                    @if may_delete(c) {
                                        " "
                                        a.btn.ghost href=(crate::detail::confirm_item_href(&base, Confirm::Delete, &c.id.to_string())) aria-label="Delete this comment" { "Delete…" }
                                    }
                                }
                            }
                        }
                    }
                    form #ol-comment.comment-form method="post" action={ (base) "/comments" } {
                        input type="hidden" name="at" value=(t.unwrap_or(0));
                        label for="ol-comment-body" { "Comment at the current moment" }
                        textarea #ol-comment-body name="body" required maxlength="2000" rows="2" placeholder="The form error shows here" {}
                        button type="submit" { "Add" }
                    }
                }
            }
            (story::same_error(p, view))
            script src=(crate::player_js_src()) defer {}
            @if let Some(c) = deleting {
                (crate::detail::word_dialog("Delete this comment?", html! { "“" (c.body) "” leaves the recording." },
                    &format!("{base}/comments/{}/delete", c.id), Confirm::Delete, "Delete", &base))
            }
        },
    )
}

#[cfg(test)]
mod tests {
    /// Just before midnight UTC is the next day in Paris.
    #[test]
    fn a_comment_has_the_day_of_the_reader() {
        let c = openlens_meta::ReplayComment {
            id: 1,
            session: "s1".into(),
            at_ms: 0,
            user_id: "owner".into(),
            author: "owner".into(),
            body: "Here".into(),
            created_at: "2026-11-01T23:30:00.5+00:00".into(),
        };
        let page = |tz: &str, comments: Option<&[openlens_meta::ReplayComment]>| {
            let view = crate::ReplayView {
                recordings: &[],
                digest: Err("not read"),
                tz,
            };
            let p = crate::ProjectInfo {
                id: "d",
                name: "D",
                key: "k",
            };
            let viewer = crate::RowActions {
                me: None,
                pending: None,
            };
            super::player(&p, "s1", None, None, comments, viewer, &view).into_string()
        };
        let one = Some(std::slice::from_ref(&c));
        assert!(page("UTC", one).contains("2026-11-01"));
        // The player writes its own clock from it.
        assert!(page("UTC", one).contains("data-t=\"0\""));
        assert!(page("Europe/Paris", one).contains("2026-11-02"));
        // Folded, with the count, until a link leads to one of them.
        assert!(page("UTC", one).contains("<details><summary>Comments (1)"));
        // Comments that cannot be read are not "none".
        assert!(page("UTC", Some(&[])).contains("None yet"));
        assert!(!page("UTC", None).contains("None yet"));
    }
}
