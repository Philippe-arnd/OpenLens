//! Projects, heatmaps, the digest, the team, About and surveys.
//!
//! Moved out of `lib.rs` as is (#307).

use super::*;

/// One project in the switcher.
pub struct ProjectSummary {
    /// Project id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Events in the last 7 days, all environments.
    pub recent_events: i64,
    /// Latest event (UTC), if any.
    pub last_event: Option<String>,
    /// The app's state from its probe (#614): `up`, `down`,
    /// `maintenance`, `unknown` or `off` (no address).
    pub app_state: &'static str,
    /// Open incidents.
    pub incidents: usize,
}

/// All projects, busiest first.
/// `setup`: *Get started* while it is not done, for admins (#777).
/// *New project* opens *Connect an app* (#857): the same form, result
/// and next page as onboarding, for admins and App maintainers
/// (`can_create`, #860), whose new project joins theirs.
pub fn projects(
    list: &[ProjectSummary],
    admin: bool,
    can_create: bool,
    setup: Option<&openlens_engine::commands::setup::Status>,
) -> Markup {
    layout(
        "Projects",
        None,
        html! {
            div.heading {
                div { h1 { "Projects" } p.muted { "One per app. Pick one to open its Focus board." } }
                @if admin { a.btn href="/settings" { (icon("gear")) "Administration" } }
            }
            @if let Some(s) = setup { (crate::get_started_line(s)) }
            @if can_create {
                div.actions.new-project {
                    a.btn.primary href="/setup/app" { (icon("plus")) "New project" }
                    span.muted.small { "Agents: " code { "openlens-cli init --name <app>" } }
                }
            }
            ul.project-list {
                @for p in list {
                    li {
                        a.card href={ "/p/" (p.id) } {
                            h2.violet { img.picon src={ "/p/" (p.id) "/icon" } alt="" width="24" height="24"; (p.name) }
                            @if p.recent_events > 0 {
                                p { strong { (compact(p.recent_events)) } " events in the last 7 days" }
                            } @else {
                                p.muted { "No events in the last 7 days" }
                            }
                            @if let Some(t) = &p.last_event { p.muted.small { "Last event " (t.get(..16).unwrap_or(t)) " UTC" } }
                            // What the Focus board's strip says first, from
                            // the metadata only (no query): is it up, is
                            // anything open.
                            @let (tone, word) = match p.app_state {
                                "up" => ("good", "Up"),
                                "down" => ("bad", "Down"),
                                "maintenance" => ("warn", "Maintenance"),
                                _ => ("muted", ""),
                            };
                            @if !word.is_empty() || p.incidents > 0 {
                                p.project-state {
                                    @if !word.is_empty() { span class={ "tag tone-" (tone) } { (word) } }
                                    @if p.incidents > 0 {
                                        span.tag.tone-bad { (p.incidents) (if p.incidents == 1 { " open incident" } else { " open incidents" }) }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        },
    )
}

/// What the heatmap page shows around the map (#548).
pub struct HeatmapView<'a> {
    /// The asked mode: `clicks` (the default), `rage` or `scroll`.
    pub mode: &'a str,
    /// The most viewed pages: the picker's suggestions, and this page's
    /// most clicked labels and scroll depth when it is one of them.
    pub pages: &'a [openlens_engine::PageStats],
    /// The lists of the filter bar.
    pub bar: &'a Board,
    /// The filters of the map.
    pub filters: &'a Filters,
}

/// The click map as SVG dots, every click or the rage clicks only.
fn click_svg(map: &openlens_engine::ClickMap, rage_only: bool) -> Markup {
    let cols = openlens_engine::MAP_COLUMNS;
    let row = openlens_engine::MAP_ROW;
    let vw = if map.viewport > 0 { map.viewport } else { 1280 };
    let cells: Vec<(i64, i64, i64, i64)> = map
        .cells
        .iter()
        .copied()
        .filter(|c| !rage_only || c.3 > 0)
        .collect();
    let rows = cells.iter().map(|c| c.1).max().unwrap_or(0) + 2;
    let height = (rows * row).max(400);
    let weight = |c: (i64, i64, i64, i64)| if rage_only { c.3 } else { c.2 };
    let max = cells.iter().map(|c| weight(*c)).max().unwrap_or(1).max(1) as f64;
    let cw = vw as f64 / cols as f64;
    let what = if rage_only {
        "Rage clicks"
    } else {
        "Click density"
    };
    html! {
        svg.heatmap viewBox={ "0 0 " (vw) " " (height) } role="img" aria-label={ (what) " on " (map.path) } {
            rect.page x="0" y="0" width=(vw) height=(height) {}
            @for c in &cells {
                @let (cx, cy, n, rage) = *c;
                @let o = format!("{:.2}", (0.15 + 0.85 * (weight(*c) as f64 / max)).min(1.0));
                circle class=(if rage > 0 { "dot rage" } else { "dot" })
                    cx=(format!("{:.0}", (cx as f64 + 0.5) * cw)) cy=((cy * row) + row / 2)
                    r=(format!("{:.0}", (cw * 0.9).max(8.0))) fill-opacity=(o) {
                    title { (n) " clicks" @if rage > 0 { ", " (rage) " rage" } }
                }
            }
        }
    }
}

/// The most clicked labels (or the most rage-clicked), busiest first, as
/// a ranked list of bars.
fn ranked_labels(list: &[openlens_engine::Hotspot], rage: bool) -> Markup {
    let n = |h: &openlens_engine::Hotspot| if rage { h.rage } else { h.clicks };
    let mut v: Vec<&openlens_engine::Hotspot> = list.iter().filter(|h| n(h) > 0).collect();
    v.sort_by_key(|h| std::cmp::Reverse(n(h)));
    let max = v.first().map_or(1, |h| n(h)).max(1) as f64;
    let unit = if rage { " rage" } else { " clicks" };
    html! {
        @if v.is_empty() { p.muted.small { "No clicked element on this page in this window." } }
        @else {
            ol.ranked-bars aria-label=(if rage { "Most rage-clicked elements" } else { "Most clicked elements" }) {
                @for (i, h) in v.iter().enumerate() {
                    li {
                        span.rank { (format!("{:02}", i + 1)) }
                        span.label { (h.label) }
                        (crate::board::bar_with(n(h) as f64 / max, &format!("{}{unit}", compact(n(h)))))
                    }
                }
            }
        }
    }
}

/// How far visits of the page scroll, as bars.
fn scroll_bars(pg: &openlens_engine::PageStats) -> Markup {
    html! {
        ol.ranked-bars aria-label="Scroll depth" {
            li { span.label { "Reach half the page" } (crate::board::bar_with(pg.reach_half, &pct(pg.reach_half))) }
            li { span.label { "Reach the end" } (crate::board::bar_with(pg.reach_end, &pct(pg.reach_end))) }
        }
        p.muted.small { "Median deepest scroll: " (format!("{:.0}", pg.median_scroll)) "% of the page." }
    }
}

/// A page's heatmap (#548): a page picker, one tab per mode the data has
/// (clicks, rage clicks, scroll depth), the click map drawn in SVG (no
/// script), and a link to see it over the real page when a recording of
/// that page exists. Without one, the most clicked elements and the scroll
/// depth stand in for the page.
pub fn heatmap(
    p: &ProjectInfo<'_>,
    map: &openlens_engine::ClickMap,
    overlay: Option<&str>,
    v: &HeatmapView<'_>,
) -> Markup {
    let vw = if map.viewport > 0 { map.viewport } else { 1280 };
    let page = v.pages.iter().find(|x| x.path == map.path);
    let has_rage = map.cells.iter().any(|c| c.3 > 0)
        || page.is_some_and(|pg| pg.hotspots.iter().any(|h| h.rage > 0));
    let has_scroll = page.is_some_and(|pg| pg.median_scroll >= 0.0);
    let mode = match v.mode {
        "rage" if has_rage => "rage",
        "scroll" if has_scroll => "scroll",
        _ => "clicks",
    };
    let f = v.filters;
    let base = crate::manage::heatmap_href(p.id, &map.path, f);
    // The page and the mode stay when a filter changes.
    let mut own = Vec::new();
    if !map.path.is_empty() {
        own.push(("path", map.path.as_str()));
    }
    if mode != "clicks" {
        own.push(("mode", mode));
    }
    let mut modes = vec![("clicks", "Clicks")];
    if has_rage {
        modes.push(("rage", "Rage clicks"));
    }
    if has_scroll {
        modes.push(("scroll", "Scroll depth"));
    }
    let no_labels = html! { p.muted.small { "Clicked elements and scroll depth are kept for the most viewed pages; this page is not one of them." } };
    layout_in(
        "Heatmap",
        Some(p),
        crate::components::context_bar_kept(p.id, v.bar, f, "/heatmap", &own, false),
        html! {
            div.heading { div {
                h1 { "Heatmap" }
                @if map.path.is_empty() {
                    p.muted { "No page viewed in the last 30 days, " strong { (f.environment) } "." }
                } @else {
                    p.muted { span.mono { (map.path) } " · " strong { (f.environment) } " · " (compact(map.clicks)) " clicks with a position, last 30 days · median screen " (vw) " px wide" }
                }
            } }
            form.card.refine method="get" action={ "/p/" (p.id) "/heatmap" } aria-label="Pick a page" {
                label { "Page"
                    input type="text" name="path" value=(map.path) list="heat-pages" required spellcheck="false";
                }
                datalist #heat-pages { @for pg in v.pages { option value=(pg.path) {} } }
                @if mode != "clicks" { input type="hidden" name="mode" value=(mode); }
                @for (k, x) in crate::components::kept_filters(f, crate::components::Ctx::Period, &[]) {
                    input type="hidden" name=(k) value=(x);
                }
                button.primary type="submit" { "Show" }
            }
            @if map.path.is_empty() {
                // The Heatmap tab with no page view yet (#592): say so, no error.
                section.card.empty.heat-empty {
                    (crate::tables::empty_art())
                    div {
                        h2 { "No page to draw yet" }
                        p.muted { "The heatmap opens on the most viewed page once page views arrive. " a href={ "/p/" (p.id) "/pages" } { "Pages" } " lists every page with its own heatmap." }
                    }
                }
            } @else {
                @if modes.len() > 1 {
                    nav.section-tabs aria-label="Mode" {
                        @for (k, l) in &modes {
                            a href=(if *k == "clicks" { base.clone() } else { format!("{base}&mode={k}") }) aria-current=[(*k == mode).then_some("page")] { (l) }
                        }
                    }
                }
                @if let Some(href) = overlay {
                    p { a.btn href=(href) { (icon("play")) "See it over the real page" } }
                } @else {
                    p.muted.small.no-replay { (icon("play")) " No recorded visit of this page yet: with session replays on, the map is also drawn over the page as it was recorded." }
                }
                @match mode {
                    "scroll" => {
                        section.card.wide aria-label="Scroll depth" {
                            h2 { "How far people scroll" }
                            @if let Some(pg) = page { (scroll_bars(pg)) }
                        }
                    },
                    _ => {
                        @let rage = mode == "rage";
                        @if !map.cells.iter().any(|c| !rage || c.3 > 0) {
                            section.card { p.muted { @if rage { "No rage click with a position on this page." } @else { "No clicks with a position on this page yet (positions are recorded by SDK 0.1 builds from 2026-11-22 on)." } } }
                        } @else {
                            section.card.wide {
                                (click_svg(map, rage))
                                p.muted.small { "Each dot is a 2% × 20 px area; darker means more " (if rage { "rage clicks" } else { "clicks" }) ". Red marks rage clicks. Clicks from every screen width are drawn together at the median width: the engine keeps one width per page, not per click, so there is no Mobile, Tablet or Desktop view. Above about 2,000 active users a day, positions come from a sample of sessions (every click is still counted in the lists): the map shows where people click, not how many times." }
                            }
                        }
                        div.grid {
                            section.card aria-label="Most clicked" {
                                h2 { (if rage { "Most rage-clicked" } else { "Most clicked" }) }
                                @match page { Some(pg) => (ranked_labels(&pg.hotspots, rage)), None => (no_labels) }
                            }
                            @if overlay.is_none() && !rage {
                                section.card aria-label="Scroll depth" {
                                    h2 { "How far people scroll" }
                                    @match page.filter(|_| has_scroll) {
                                        Some(pg) => (scroll_bars(pg)),
                                        None => p.muted.small { "No scroll measured on this page." },
                                    }
                                }
                            }
                        }
                    },
                }
            }
        },
    )
}

/// Where the heatmap of `path` is drawn over a recorded visit, with the
/// filters of the map.
pub fn heatmap_overlay_href(pid: &str, path: &str, f: &Filters) -> String {
    crate::explore::filtered_href(pid, "/heatmap/overlay", f, &[("path", path)])
}

/// The heatmap drawn over a recorded visit of the page (player page).
pub fn heatmap_overlay(p: &ProjectInfo<'_>, path: &str, session: &str, f: &Filters) -> Markup {
    layout(
        "Heatmap",
        Some(p),
        html! {
            div.heading { div {
                h1 { "Click heatmap" }
                p.muted { span.mono { (path) } " · " strong { (f.environment) } " · drawn over a recorded visit of this page (text is masked as recorded)" }
            } }
            link rel="stylesheet" href=(crate::player_css_href());
            section.card.wide {
                div #ol-player
                    data-src={ "/p/" (p.id) "/replays/" (url_enc(session)) "/events.json" }
                    data-heatmap=(crate::explore::filtered_href(p.id, "/heatmap.json", f, &[("path", path)]))
                    data-path=(path) {
                    p.muted { "Loading the page…" }
                }
            }
            script src=(crate::player_js_src()) defer {}
        },
    )
}

/// A week's change as the board's delta (#551): an icon and the signed
/// change. Counts have no range, so an arrow and no colour (D-253).
fn digest_delta(change: Option<f64>) -> Markup {
    match change {
        None => html! { span.delta.flat title="nothing last week to compare with" { "—" } },
        Some(c) => {
            let (glyph, text) = if c.abs() < 0.005 {
                ("right", "same".to_owned())
            } else {
                (
                    if c > 0.0 { "up" } else { "down" },
                    format!("{:+.0}%", c * 100.0).replacen('-', "−", 1),
                )
            };
            html! { span.delta.flat { (icon(glyph)) (text) } }
        }
    }
}

/// One read-only KPI tile of the digest: this week, and the change
/// against last week.
fn digest_tile(label: &str, now: i64, before: i64, change: Option<f64>) -> Markup {
    html! {
        div.kpi-slot {
            div.card.kpi {
                div.kpi-head { span { (label) } }
                div.kpi-mid { div.kpi-value { (compact(now)) } }
                div.kpi-foot { (digest_delta(change)) span { "vs " (compact(before)) " last week" } }
            }
        }
    }
}

/// One completed task's row of the digest page. A map push inside the
/// two weeks (#1001) puts its note under the label; an added feature has
/// no change to show.
fn task_row(
    key: &str,
    x: &openlens_engine::Delta,
    map: Option<&openlens_engine::MapStatus>,
) -> Markup {
    let note = match map {
        Some(openlens_engine::MapStatus::Added { .. }) => Some("new in the map".to_owned()),
        Some(openlens_engine::MapStatus::Changed { on }) => Some(format!("map changed on {on}")),
        None => None,
    };
    let added = matches!(map, Some(openlens_engine::MapStatus::Added { .. }));
    html! {
        tr {
            th scope="row" {
                "Completed: " (key)
                @if let Some(n) = &note { br; span.small.muted { (n) } }
            }
            td.num { strong { (compact(x.now)) } }
            td.num.muted { (compact(x.before)) }
            td.num {
                @if added {
                    span.delta.flat title="not in the map last week" { "—" }
                } @else {
                    (digest_delta(x.change()))
                }
            }
        }
    }
}

/// The weekly digest page (#551): the board's parts, read-only. The week
/// in a few sentences (#1064), the key numbers as tiles, completed tasks
/// as a table, the findings of the week and when the app was last analysed
/// (#1148), the releases, the targets missed, the frictions, the Web
/// Vitals, the accounts, the feedback and the goals.
pub fn digest(p: &ProjectInfo<'_>, d: &openlens_engine::Digest, mailed: bool) -> Markup {
    layout(
        "Weekly digest",
        Some(p),
        html! {
            div.board.digest {
                div.page-head { div {
                    h1 { "This week vs last" }
                    p { "Last 7 days against the 7 before, production. "
                        @if mailed { "Emailed every Monday." } @else { "Set OPENLENS_SMTP_URL and OPENLENS_DIGEST_TO to receive it by email every Monday." } }
                    @if let Some(c) = &d.map_change {
                        p.muted { "Feature map updated on " (c.on) " ("
                            @if let Some(f) = c.from { "v" (f) } @else { "no map" }
                            " → v" (c.to) "): trends of the changed features are not comparable." }
                    }
                    @if let Some(p) = &d.population { (crate::population_note(&p.note)) }
                } }
                (crate::digest_story::decisions(p.id, d))
                (crate::digest_story::story(d))
                section.kpis aria-label="Key numbers" {
                    @let a_day = if d.population.is_some() { " a day" } else { "" };
                    @for (label, x) in [("Active users", &d.users), ("All visitors", &d.visitors)] {
                        (digest_tile(&format!("{label}{a_day}"), x.now, x.before, x.change()))
                    }
                    @for (label, x) in [("Sessions", &d.sessions), ("Errors", &d.errors)] {
                        (digest_tile(label, x.now, x.before, x.change()))
                    }
                }
                @if !d.tasks.is_empty() {
                    (crate::features::table_card(
                        "Completed tasks",
                        html! { h2 { (icon("task")) "Completed tasks" } },
                        html! { th scope="col" { span.sr-only { "Metric" } } (th_num("This week")) (th_num("Last week")) (th_num("Change")) },
                        html! { @for (k, t) in &d.tasks { (task_row(k, t, d.map_status.get(k))) } },
                        html! {},
                    ))
                }
                (crate::digest_story::findings(d))
                @if !d.releases.is_empty() {
                    (crate::features::table_card(
                        "Releases this week",
                        html! { h2 { (icon("release")) "Releases this week" } },
                        html! { th scope="col" { "Release" } th scope="col" { "Finding" } },
                        html! { @for (name, line) in &d.releases { tr { th scope="row" { code { (name) } } td { (line) } } } },
                        html! {},
                    ))
                }
                (crate::digest_story::parts(p.id, d))
                @if d.goals_unread {
                    section.card.pad {
                        h2 { (icon("star")) "Goals" }
                        p.muted { "The goals could not be read now." }
                    }
                }
                @if !d.goals.is_empty() {
                    section.card.pad {
                        h2 { (icon("star")) "Goals" }
                        ul.plain-list {
                            @for o in &d.objectives_missed { li { span.tag.tone-bad { (icon("alert")) "objective missed" } " " (o) } }
                            @for (line, st) in &d.goals { li { (line) " — " strong { (st) } } }
                        }
                    }
                }
            }
        },
    )
}

/// One row of the team page (#216).
pub struct UserRow<'a> {
    /// The user.
    pub user: &'a openlens_meta::User,
    /// `active`, `invited`, `expired` or `disabled`.
    pub status: &'a str,
    /// When the pending invitation expires (UTC), if one is open.
    pub expires: Option<String>,
    /// How many API tokens they hold (#807).
    pub tokens: usize,
    /// The most recent use of any of them (RFC 3339), if one was used.
    pub tokens_used: Option<String>,
}

/// The tag tone of a team role.
fn role_tone(role: &str) -> &'static str {
    match role {
        "admin" => "accent",
        "maintainer" => "good",
        _ => "info",
    }
}

/// A team role in words (#844).
fn role_name(role: &str) -> &str {
    if role == "maintainer" {
        "App maintainer"
    } else {
        role
    }
}

/// The tag tone of a team member's status.
fn member_tone(status: &str) -> &'static str {
    match status {
        "active" => "good",
        "disabled" => "bad",
        "expired" => "warn",
        _ => "info",
    }
}

/// The team (#216, #551): the *Invite someone* button and its dialog
/// (#1028 B2), then the people as a
/// table with role and status tags, its search in the table's head.
/// `e`: a failed invite's errors (#683), on the fields `invite-email`,
/// `invite-name`, `invite-role` and `invite-projects`.
pub fn users(
    rows: &[UserRow<'_>],
    projects: &[String],
    new_link: Option<(&str, &str)>,
    q: &str,
    notice: Option<&str>,
    e: &FormErrors,
) -> Markup {
    // A failed invite keeps the role picked (#683).
    let picked = e.value("invite-role", None).unwrap_or("viewer");
    layout(
        "Team",
        None,
        html! {
            div.heading { div {
                h1 { "Team" }
                p.muted { "Admins change everything (settings, alerts, team); App maintainers wire their projects (app address, host rules, feature map, releases, flags, surveys) with their own token; viewers look. The owner (admin token) always has access, so the last admin can't be removed or demoted." }
            } }
            @if let Some(n) = notice { (flash(n)) }
            @if let Some((email, link)) = new_link {
                section.card.wide {
                    h2.mint { (icon("task")) "Login link for " (email) }
                    p { "Send them this one-time link, with: “Open this link to create your sign-in (valid 7 days).” After a password reset it is valid 24 hours." }
                    pre.snippet { code { (link) } }
                }
            }
            (crate::components::action_dialog(
                &crate::components::ActionDialog {
                    id: "invite",
                    icon: "user-plus",
                    label: "Invite someone",
                    action: "/users",
                    submit: "Create the login link",
                    note: html! { "The one-time link shows up at the top of this page, for you to send." },
                    open: !e.is_empty(),
                },
                html! {
                    (e.summary())
                    div.form-grid {
                        label.field { "Email" (e.message("invite-email"))
                            input #invite-email type="email" name="email" required value=[e.value("invite-email", None)]
                                aria-invalid=[e.invalid("invite-email")] aria-describedby=[e.described_by("invite-email")]; }
                        label.field { "Name" (e.message("invite-name"))
                            input #invite-name type="text" name="name" maxlength="80" value=[e.value("invite-name", None)]
                                aria-invalid=[e.invalid("invite-name")] aria-describedby=[e.described_by("invite-name")]; }
                        fieldset.field aria-describedby=[e.described_by("invite-role")] {
                            legend { "Role" }
                            (e.message("invite-role"))
                            div.seg {
                                label { input #invite-role type="radio" name="role" value="viewer" checked[picked == "viewer"] aria-invalid=[e.invalid("invite-role")]; "viewer" }
                                label { input type="radio" name="role" value="maintainer" checked[picked == "maintainer"]; "App maintainer" }
                                label { input type="radio" name="role" value="admin" checked[picked == "admin"]; "admin" }
                            }
                        }
                        label.field { "Projects"
                            (e.message("invite-projects"))
                            input #invite-projects type="text" name="projects" placeholder="all" list="project-ids" value=[e.value("invite-projects", None)]
                                aria-invalid=[e.invalid("invite-projects")] aria-describedby=[e.described_by("invite-projects")];
                            small { "Comma-separated ids (" (projects.join(", ")) "), or empty for all. An App maintainer with none named sees only the apps they create." }
                        }
                    }
                    datalist #project-ids { @for p in projects { option value=(p) {} } }
                },
            ))
            (crate::tables::TableCard {
                label: "People",
                head: html! {
                    h2 { (icon("users")) "People" }
                    form.inline method="get" action="/users" role="search" {
                        label { "Find " input type="text" name="q" value=(q) placeholder="name or email"; }
                        button.ghost type="submit" { "Search" }
                    }
                },
                cols: &[
                    crate::tables::Col::Shown("User"), crate::tables::Col::Shown("Role"),
                    crate::tables::Col::Shown("Projects"), crate::tables::Col::Shown("Status"),
                    crate::tables::Col::Shown("Last sign-in"), crate::tables::Col::Shown("API tokens"),
                    crate::tables::Col::Hidden("Actions"),
                ],
                body: html! {
                    @if rows.is_empty() {
                        tr { td.muted colspan="7" { @if q.is_empty() { "Nobody invited yet." } @else { "Nobody matches." } } }
                    }
                    @for r in rows {
                        @let u = r.user;
                        tr {
                            td { @if let Some(n) = &u.name { strong { (n) } br; } span.small { (u.email) } }
                            td { span class={ "tag tone-" (role_tone(&u.role)) } { (role_name(&u.role)) } }
                            td.small { @match &u.projects { Some(p) if p.is_empty() => span.muted { "none" }, Some(p) => (p.join(", ")), None => span.muted { "all" } } }
                            td.small {
                                span class={ "tag tone-" (member_tone(r.status)) } { (r.status) }
                                @if let Some(e) = &r.expires { br; span.muted { "until " (e) } }
                            }
                            td.small.muted { (u.last_sign_in.as_deref().and_then(|t| t.get(..16)).map(|t| t.replace('T', " ")).unwrap_or_else(|| "never".into())) }
                            td.small.muted {
                                @if r.tokens == 0 { "none" } @else {
                                    (r.tokens) @if r.tokens == 1 { " token" } @else { " tokens" }
                                    br;
                                    (r.tokens_used.as_deref().and_then(|t| t.get(..16)).map(|t| format!("last used {}", t.replace('T', " "))).unwrap_or_else(|| "never used".into()))
                                }
                            }
                            td { a.btn href={ "/users/" (u.id) } { "Edit" } }
                        }
                    }
                },
                foot: html! {},
            }
            .render())
        },
    )
}

/// What removing a member does.
const GONE: &str = "Their account and sign-in links are deleted.";

/// Edit one user: profile, access, sign-in, invitation and removal (#216);
/// `confirm` opens the removal's dialog (#681).
pub fn user_edit(
    u: &openlens_meta::User,
    status: &str,
    projects: &[String],
    confirm: Option<Confirm>,
) -> Markup {
    use crate::detail::{confirm_dialog, confirm_href, danger_item, danger_zone, typed_form};
    let base = format!("/users/{}", u.id);
    let sees_none = u.projects.as_ref().is_some_and(Vec::is_empty);
    layout(
        "Team",
        None,
        html! {
            div.heading { div {
                h1 { (u.name.as_deref().unwrap_or(&u.email)) }
                p.muted { a href="/users" { "← Team" } " · " (status) }
            } }
            section.card.wide {
                h2.violet { (icon("users")) "Profile and access" }
                form.settings method="post" action=(base) {
                    label { "Name " input type="text" name="name" value=[u.name.as_deref()] maxlength="80"; }
                    label { "Email " input type="email" name="email" value=(u.email) required maxlength="200"; }
                    label { "Role " select name="role" {
                        option value="viewer" selected[u.role == "viewer"] { "viewer" }
                        option value="maintainer" selected[u.role == "maintainer"] { "App maintainer" }
                        option value="admin" selected[u.role == "admin"] { "admin" }
                    } }
                    label { "Projects " input type="text" name="projects" value=(u.projects.as_ref().map(|p| p.join(",")).unwrap_or_default()) placeholder=(if sees_none { "none" } else { "all" }) list="project-ids"; }
                    datalist #project-ids { @for p in projects { option value=(p) {} } }
                    button type="submit" { "Save" }
                }
                @if sees_none {
                    p.muted.small {
                        "They see no project now. Name the projects they may see"
                        // An App maintainer has a list, never all of them.
                        @if u.role != "maintainer" { ", or type " code { "*" } " for every project" }
                        "."
                    }
                }
                p.muted.small { "Changing the email keeps the user's sessions and history." }
            }
            section.card.wide {
                h2.sky { (icon("shield")) "Sign-in" }
                div.actions {
                    form.inline method="post" action={ (base) "/link" } { button type="submit" { (if status == "invited" || status == "expired" { "Resend the invitation" } else { "New login link" }) } }
                    @if !u.disabled && status != "invited" {
                        form.inline method="post" action={ (base) "/reset-password" } { button.ghost type="submit" { "Reset the password" } }
                    }
                    @if status == "invited" {
                        a.btn.ghost href=(confirm_href(&base, Confirm::Revoke)) { "Revoke the invitation…" }
                    }
                    @if u.disabled {
                        form.inline method="post" action={ (base) "/enable" } { button type="submit" { "Enable sign-in" } }
                    } @else {
                        form.inline method="post" action={ (base) "/disable" } { button.ghost type="submit" { "Disable sign-in" } }
                    }
                    @if u.oidc_sub.is_some() {
                        form.inline method="post" action={ (base) "/unlink" } { button.ghost type="submit" { "Unlink single sign-on" } }
                    }
                }
                p.muted.small { "Disabling ends their sessions at once and keeps the account; enabling lets them sign in again. Resetting the password ends their sessions and gives you a one-time link (24 h) for them to set a new one; no password is ever shown." }
                @if let Some(at) = &u.oidc_iss {
                    p.muted.small { "Linked to one account at " (at) ". Unlinking ends their sessions; the next single sign-on with this email links the account it comes from." }
                }
            }
            (danger_zone("user-danger", "Remove", danger_item("Remove from the team",
                html! { (GONE) },
                html! { a.btn.danger-btn href=(confirm_href(&base, Confirm::Delete)) { "Remove…" } })))
            @if confirm == Some(Confirm::Delete) {
                (confirm_dialog(&format!("Remove {} from the team?", u.email), html! { (GONE) },
                    typed_form(&format!("{base}/delete"), &u.email, "Remove from the team", &base)))
            }
            @if confirm == Some(Confirm::Revoke) && status == "invited" {
                (crate::detail::word_dialog(&format!("Revoke the invitation of {}?", u.email),
                    html! { "Their invitation link stops working. Resend the invitation to let them in later." },
                    &format!("{base}/revoke"), Confirm::Revoke, "Revoke the invitation", &base))
            }
        },
    )
}

/// Administration → About (#438, #551): the version, whether a newer
/// one is out (a tag says it besides the line), and where the docs are.
pub fn about() -> Markup {
    let update = crate::update_available();
    let (tone, word) = match &update {
        Some(u) if u.security => ("bad", "Security update"),
        Some(_) => ("warn", "Update available"),
        None => ("good", "Up to date"),
    };
    layout(
        "About",
        None,
        html! {
            div.heading { div {
                h1 { "Administration" }
                p.muted { "What runs here, for the whole install." }
            } }
            section.card.wide.about aria-labelledby="about-h" {
                div.section-head {
                    h2 #about-h { (icon("idea")) "About" }
                    span class={ "tag tone-" (tone) } { (icon(if tone == "good" { "task" } else { "alert" })) (word) }
                }
                dl.facts {
                    dt { "Version" } dd { "OpenLens " (env!("CARGO_PKG_VERSION")) }
                    dt { "Updates" } dd {
                        @match &update {
                            Some(u) => (crate::update_notice(u)),
                            None => "Up to date, as far as the last daily check knows.",
                        }
                    }
                }
                div.actions {
                    a.btn href="/agents.md" { "Wiring guide for agents" }
                    a.btn href="https://github.com/Philippe-arnd/OpenLens/tree/main/docs" { "Documentation" }
                    a.btn href="https://github.com/Philippe-arnd/OpenLens/blob/main/SECURITY.md" { "Security policy" }
                }
            }
        },
    )
}

/// Who a follow-up question asks (#1131), in words.
fn asks(t: &openlens_flags::survey::Target) -> Markup {
    let feature = t.feature.as_deref().unwrap_or("");
    html! {
        @match (t.cohort.as_str(), t.step.as_deref()) {
            ("abandoned", Some(step)) => { "people who stopped after " code { (step) } " in " code { (feature) } " without finishing" }
            ("abandoned", None) => { "people who left " code { (feature) } " unfinished" }
            ("at_risk", _) => {
                "the users of accounts"
                @if let Some(d) = t.idle_days { " without activity for " (d) " days or more" }
                @if t.idle_days.is_some() && t.min_drop.is_some() { " and" }
                @if let Some(p) = t.min_drop { " whose share of active users fell by " (p) " points or more" }
            }
            ("churned", _) => { "people who sent the churn event" }
            ("not_great", _) => { "people whose last mood answer was Not great" }
            (other, _) => { (other) }
        }
    }
}

/// Micro-surveys and their answers. A follow-up question (#1131, D-186)
/// says who it asks and how many people that is now (`sizes`); only an
/// admin switches one on. `may_change`: an admin or an App maintainer;
/// anyone else reads the page without its forms. `results`: the answers, or
/// why they could not be read.
pub fn surveys(
    p: &ProjectInfo<'_>,
    list: &[openlens_flags::survey::Survey],
    results: Result<&[openlens_engine::SurveyResults], &str>,
    sizes: &std::collections::BTreeMap<String, openlens_engine::cohorts::Size>,
    admin: bool,
    may_change: bool,
) -> Markup {
    layout(
        "Surveys",
        Some(p),
        html! {
            div.heading {
                div {
                    h1 { "Micro-surveys" }
                    p.muted { "One question, right after a moment of value, to a sample of users, once each. Create them here or let agents do it (" code { "set_survey" } "); answers are " code { "$survey" } " events." }
                }
                @if may_change { a.btn href={ "/p/" (p.id) "/surveys-edit" } { (icon("plus")) "New survey" } }
            }
            @if let (Err(e), false) = (results, list.is_empty()) {
                p.alert role="alert" { "The answers could not be read now: " (e) }
            }
            @if list.is_empty() {
                section.card.empty aria-labelledby="no-surveys" {
                    (crate::tables::empty_art())
                    div {
                        h2 #no-surveys { "No survey yet" }
                        p { "Ask your agent, in plain words, for example:" }
                        pre.snippet { code { "After entry_saved, ask 10% of users how useful writing felt, 1 to 5." } }
                        p { "It sets the survey up with " code { "set_survey" } ". Answers then arrive here, and in Events as " code { "$survey" } "." }
                        @if may_change { div.actions { a.btn.primary href={ "/p/" (p.id) "/surveys-edit" } { (icon("plus")) "New survey" } } }
                    }
                }
            }
            @for s in list {
                @let r = results.ok().and_then(|all| all.iter().find(|r| r.key == s.key));
                @let answered: i64 = r.map_or(0, |r| r.answers.iter().map(|a| a.1).sum());
                @let max = r.map_or(1, |r| r.answers.iter().map(|a| a.1).max().unwrap_or(1)).max(1) as f64;
                section.card.wide.survey {
                    div.section-head {
                        h2 { (icon("idea")) (s.question) }
                        @if may_change { a href={ "/p/" (p.id) "/surveys-edit?key=" (url_enc(&s.key)) } { "Edit" } }
                    }
                    p.meta {
                        @if s.enabled { span.tag.tone-good { (icon("task")) "on" } } @else { span.tag { (icon("ban")) "off" } }
                        span.tag.tone-info { (s.kind) }
                        span { "after " code { (s.trigger) } " · " (s.sample) "% of "
                            @if s.roles.is_empty() { "everyone" } @else { (s.roles.join(", ")) }
                            @if results.is_ok() { " · " (compact(answered)) " answers" }
                            @if let Some(r) = r { " · " (compact(r.dismissed)) " dismissed" } }
                    }
                    @if let Some(t) = &s.target {
                        @let size = sizes.get(&s.key);
                        p.small {
                            span.tag.tone-info { "follow-up" } " Asks only " (asks(t))
                            @if let Some(z) = size {
                                " · " strong { (compact(z.people as i64)) } " people now"
                                @if z.capped { " (the first " (compact(openlens_engine::cohorts::MAX_MEMBERS as i64)) ")" }
                            }
                            "."
                        }
                        @if let Some(note) = size.and_then(|z| z.note.as_deref()) { p.small.muted { (note) } }
                        @if !admin && !s.enabled { p.small.muted { "Only an admin switches a follow-up question on." } }
                    }
                    @let locked = s.target.is_some() && !s.enabled && !admin;
                    @if may_change { form.inline method="post" action={ "/p/" (p.id) "/surveys/" (url_enc(&s.key)) } {
                        label { input type="checkbox" role="switch" name="enabled" checked[s.enabled] disabled[locked]; " on" }
                        label { "sample " input type="number" name="sample" min="0" max="100" value=(s.sample); "%" }
                        button.soft type="submit" { "Save" }
                    } }
                    @if let Some(r) = r {
                        @if let Some(m) = r.mean { p { "Mean " strong { (format!("{m:.1}")) } " / 5" } }
                        @if s.kind != "text" && !r.answers.is_empty() {
                            table.bars { tbody { @for (a, n) in &r.answers {
                                tr { th scope="row" { (a) } td.meter { (meter(*n as f64 / max)) } td.num { (compact(*n)) } }
                            } } }
                        }
                        @if !r.by_role.is_empty() {
                            p.small { "By role: " @for (i, (role, m, n)) in r.by_role.iter().enumerate() { @if i > 0 { " · " } strong { (role) } " " (format!("{m:.1}")) span.muted { " (" (n) ")" } } }
                        }
                        @if !r.latest_text.is_empty() {
                            h3.small { "Latest answers" }
                            ul { @for t in &r.latest_text { li { q { (t) } } } }
                        }
                    }
                }
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(role: &str, projects: Option<Vec<String>>) -> String {
        let u = openlens_meta::User {
            id: "u_1".into(),
            email: "vic".into(),
            role: role.into(),
            projects,
            created_at: "2026-12-01T00:00:00Z".into(),
            name: None,
            timezone: None,
            disabled: false,
            last_sign_in: None,
            oidc_iss: None,
            oidc_sub: None,
        };
        user_edit(&u, "active", &["shop".to_owned()], None).into_string()
    }

    /// The page advises only what the server accepts: an App maintainer is
    /// never given every project (D-273).
    #[test]
    fn a_member_who_sees_no_project_is_told_what_their_role_accepts() {
        let every = "for every project";
        let none = r#"name="projects" value="" placeholder="none""#;
        for (role, star) in [("viewer", true), ("admin", true), ("maintainer", false)] {
            let html = member(role, Some(Vec::new()));
            assert!(html.contains("They see no project now"), "{role}: {html}");
            assert_eq!(html.contains(every), star, "{role}: {html}");
            assert!(html.contains(none), "{role}: {html}");
        }
        // No list at all is every project, and a list shows itself.
        let html = member("viewer", None);
        assert!(html.contains(r#"value="" placeholder="all""#), "{html}");
        assert!(!html.contains("They see no project now"), "{html}");
        let html = member("maintainer", Some(vec!["shop".to_owned()]));
        assert!(html.contains(r#"name="projects" value="shop""#), "{html}");
    }
}
