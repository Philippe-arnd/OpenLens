//! The Releases page (#500, D-049): each release per environment, with its
//! state, when it was seen, its users, its time in staging and a link to
//! the board filtered on it. With the deploy hook (#504, D-053): each
//! release's deploy time and last deploy, failed deploys, and the hook's
//! URL, made or rotated here.

use super::*;
use crate::components::detail_url;
use crate::tables::Col;
use openlens_engine::delivery::Delivery;
use openlens_engine::deploys::Status;
use openlens_engine::releases::{Releases, State};

/// The deploy hook part of the Releases page.
pub struct HookView<'a> {
    /// The viewer may make or rotate the URL.
    pub admin: bool,
    /// A URL just made: shown once.
    pub new_url: Option<&'a str>,
    /// `?confirm=rotate`: the dialog rotating the URL (#681).
    pub confirm: Option<Confirm>,
}

/// A duration in seconds, short: `3 d 4 h`, `5 h 10 min`, `12 min`.
fn duration(secs: i64) -> String {
    let (d, h, m) = (secs / 86_400, secs % 86_400 / 3_600, secs % 3_600 / 60);
    if d > 0 {
        format!("{d} d {h} h")
    } else if h > 0 {
        format!("{h} h {m} min")
    } else {
        format!("{} min", m.max(1))
    }
}

/// A state as a tag: its tone, and an icon besides the colour when it is
/// bad.
fn state_tag(s: State) -> Markup {
    let (class, glyph) = match s {
        State::Live => ("tag tone-good", None),
        State::RollingOut | State::Deploying => ("tag tone-warn", None),
        State::RolledBack | State::Failed => ("tag tone-bad", Some("alert")),
        State::Superseded => ("tag", None),
    };
    html! { span class=(class) { @if let Some(g) = glyph { (icon(g)) } (s.label()) } }
}

fn deploy_label(s: Status) -> &'static str {
    match s {
        Status::Started => "started",
        Status::Succeeded => "succeeded",
        Status::Failed => "failed",
        Status::RolledBack => "rolled back",
    }
}

/// What the plain form looks like.
const PLAIN: &str =
    r#"{"status": "succeeded", "release": "v1.4", "commit": "…", "environment": "production"}"#;

/// The deploy hook: its URL once made, or how to make or rotate it.
fn hook_card(p: &ProjectInfo<'_>, r: &Releases, h: &HookView<'_>) -> Markup {
    let made = r.deploy_hook.is_some() || h.new_url.is_some();
    let page = format!("/p/{}/releases", p.id);
    let post = format!("{page}/hook");
    html! {
        section.card.wide id="deploy-hook" {
            h2 { "Deploy hook" }
            // The how-to is for making it; once it runs, one line is enough.
            @if !made || h.new_url.is_some() {
                p.muted.small { "One URL to paste in the platform's deploy notifications: Coolify, Vercel, Netlify, Render, GitHub Deployments, Argo CD, Flux, or any step that posts "
                    code { (PLAIN) }
                    ". Deploys then show here with their time, before the first user arrives, and failed ones too. Add "
                    code { "?env=staging" } " when the platform does not say the environment. See "
                    a href="/agents.md" { "the wiring guide" } "." }
            }
            @if let Some(url) = h.new_url {
                p { strong { "Copy it now: it is not shown again." } }
                pre.snippet { code { (url) } }
            } @else if let Some(since) = &r.deploy_hook {
                p.small { "Set up on " (since) ". The URL is kept secret: rotate it to see a new one." }
            } @else {
                p.small.muted { "No deploy hook yet." }
            }
            @if h.admin {
                @if made {
                    // Rotating is confirmed in the same dialog as every
                    // destructive action (#681).
                    a.btn.ghost href=(crate::detail::confirm_href(&page, Confirm::Rotate)) { "Rotate the URL…" }
                } @else {
                    form.inline method="post" action=(post) {
                        button.ghost type="submit" { "Make the URL" }
                    }
                }
            }
        }
        @if h.admin && made && h.confirm == Some(Confirm::Rotate) {
            (crate::detail::word_dialog("Rotate the deploy hook URL?",
                html! { "The old URL stops working at once: every platform that posts to it must get the new one." },
                &post, Confirm::Rotate, "Rotate the URL", &page))
        }
    }
}

/// The row of `release` on the Releases page of `project`.
pub(crate) fn link(project: &str, release: &str) -> String {
    format!("/p/{project}/releases#release-{}", url_enc(release))
}

/// [`link`], for the server: a timeline entry opens its release (#1380).
#[must_use]
pub fn release_link(project: &str, release: &str) -> String {
    link(project, release)
}

/// Releases (#500, #549): `releases.list`, one row per release with its
/// users compared with the release before it in the environment (as on
/// the board: arrow, sign and colour) and the finding on it (#1145), the
/// delivery metrics (`releases.delivery`, #523) when they could be
/// computed, and the deploy hook.
pub fn releases(
    p: &ProjectInfo<'_>,
    r: &Releases,
    delivery: Option<&Delivery>,
    hook: &HookView<'_>,
) -> Markup {
    // Newest first within an environment: the one before is the next row
    // of the same environment.
    let before = |i: usize| {
        let x = r.releases.get(i)?;
        r.releases
            .iter()
            .skip(i + 1)
            .find(|y| y.environment == x.environment)
    };
    // One anchor per name: its newest row, whatever the environment.
    let anchor = |i: usize| {
        let name = &r.releases.get(i)?.release;
        let first = r.releases.iter().position(|y| y.release == *name) == Some(i);
        first.then(|| format!("release-{name}"))
    };
    layout(
        "Releases",
        Some(p),
        html! {
            div.heading { div {
                h1 { "Releases" }
                p.muted { "Last " (r.days) " days, times in " (r.timezone) ". The newest release is compared with the 7 days before it in its environment: production, unless one is picked. What a release did is a finding, written by you or your agent." }
                @if let Some(day) = &r.read_from { p.muted.small { "The days before " (day) " were not read: there are more releases and days than one read returns. States and shares rest on the days since." } }
                @if let Some(n) = r.kept_per_day { p.muted.small { "There are more releases and days than one read returns: states and shares rest on " (n) " releases a day at most, those with the most people first, with a part kept for every environment." } }
            } }
            @if r.releases.is_empty() {
                (empty_state("release", "No release seen yet: pass one to the SDK or let the browser SDK name builds, and deploys from the hook below show up too.", None))
            } @else {
                (crate::tables::TableCard {
                    label: "Releases",
                    head: html! {},
                    cols: &[
                        Col::Shown("Release"), Col::Shown("Environment"), Col::Shown("State"), Col::Num("Share"),
                        Col::Num("Users"), Col::Num("All visitors"), Col::Signal("Finding"), Col::Shown("First seen"), Col::Shown("Last seen"),
                        Col::Shown("Deployed"), Col::Shown("Time in staging"), Col::Shown("Board"),
                    ],
                    body: html! { @for (i, x) in r.releases.iter().enumerate() {
                        tr id=[anchor(i)] {
                            th scope="row" { code { (x.release) } }
                            td { (x.environment) }
                            td { (state_tag(x.state)) }
                            td.num { (pct(x.share)) }
                            td.num {
                                (x.users)
                                @if let Some(prev) = before(i) {
                                    // The change of the averages when they are ones: not of
                                    // the whole numbers shown.
                                    @if let Some(d) = x.users_change.map(crate::board::relative).or_else(|| crate::board::delta(x.users as f64, prev.users as f64)) {
                                        br; (crate::board::delta_mark(&d)) span.muted.small { " vs " (prev.release) }
                                    }
                                }
                            }
                            td.num { (x.all_visitors) }
                            td.small {
                                (crate::release_verdict::concluded(x.finding.as_ref()))
                                (crate::release_runtime::compact_line(x.runtime.as_ref()))
                            }
                            td.when.muted { (x.first_seen) }
                            td.when.muted { (x.last_seen) }
                            td.small {
                                @match (&x.deployed_at, x.deploy) {
                                    (Some(t), Some(Status::Succeeded) | None) => { span.mono { (t) } }
                                    (Some(t), Some(s)) => { span.mono { (t) } span.muted { ", then " (deploy_label(s)) } }
                                    (None, Some(s)) => { span.muted { (deploy_label(s)) } }
                                    (None, None) => { span.muted { "—" } }
                                }
                            }
                            td.small {
                                @match (x.staging_secs, &x.staged_as) {
                                    (Some(s), Some(n)) if *n != x.release => { (duration(s)) span.muted { " as " code { (n) } } }
                                    (Some(s), _) => { (duration(s)) }
                                    _ => { span.muted { "—" } }
                                }
                            }
                            td {
                                @if x.events > 0 {
                                    a href=(detail_url(p.id, "", &Filters {
                                        environment: x.environment.clone(),
                                        release: Some(x.release.clone()),
                                        ..Filters::default()
                                    })) title={ "Focus board on " (x.release) } { "Board →" }
                                } @else {
                                    span.muted { "—" }
                                }
                            }
                        }
                    } },
                    foot: html! {},
                }
                .render())
            }
            @if let Some(l) = &r.latest {
                (crate::release_verdict::latest(p.id, l, &r.timezone))
            }
            (crate::release_impact::card(&r.armed))
            details.card.disclose {
                summary { h2 { "How releases are compared" } (icon("chev")) }
                div.body {
                    p.muted.small { "A release's share is its part of the environment's distinct visitors per day, logged in or not, without the team (unless nobody else came, as in staging). Users are the people its numbers count. "
                        strong { "Live" } ": at least 95 % on the latest day. "
                        strong { "Rolling out" } ": below that, not overtaken. "
                        strong { "Superseded" } ": a newer release took the majority. "
                        strong { "Rolled back" } ": it had the majority, then an older release took it back. "
                        strong { "Failed" } " and " strong { "deploying" } ": a deploy the hook reported, with no traffic. "
                        "With deploy records, the release of the latest succeeded deploy is " strong { "live" } " and every release before it " strong { "superseded" } ", with traffic or not: an old release still seen is open tabs, shown in its share. "
                        "Time in staging runs from the build's first event in staging to its first in production. " }
                    p.muted.small { strong { "Numbers" } ": the newest release is compared with the 7 days before it as soon as it has a session. Each measure gives its value before and now, the difference with its 95% interval, and both samples: a wide interval says how little a few sessions tell. A release report can compare any release with another period or another release. "
                        strong { "Finding" } ": OpenLens writes no verdict. You or your agent read the numbers and record a conclusion, shown with its author and date; until then a release is not analysed yet. Users are compared with the release before it in the same environment." }
                }
            }
            @if let Some(d) = delivery {
                (crate::delivery::delivery_card(d))
            }
            (crate::release_notes::notes_card(&r.notes))
            (hook_card(p, r, hook))
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ticket_says_where_it_comes_from_and_links_to_its_release() {
        let p = ProjectInfo {
            id: "demo",
            name: "Demo",
            key: "k",
        };
        let row = |kind: &str, shipped_in: Option<&str>| crate::TicketRow {
            title: "Fix it".into(),
            kind: kind.into(),
            created: "2026-11-20".into(),
            url: None,
            metric: None,
            shipped_in: shipped_in.map(str::to_owned),
            dropped: kind == "map",
            outcome: None,
            by: None,
            memory: None,
        };
        let rows = [
            row("retire", Some("v2 <b>")),
            row("route", None),
            row("later <kind>", None),
            row("map", None),
        ];
        let html = crate::tickets(&p, &rows, &[], ("", false), false).into_string();
        assert!(html.contains(">A feature to retire<"), "{html}");
        assert!(html.contains(">A slow route<"), "{html}");
        assert!(html.contains(">later &lt;kind&gt;<"), "{html}");
        // An issue closed without being done waits for no release (D-278).
        assert!(html.contains("closed, not done"), "{html}");
        assert!(
            html.contains(
                r##"<a href="/p/demo/releases#release-v2%20%3Cb%3E"><code>v2 &lt;b&gt;</code></a>"##
            ),
            "{html}"
        );
    }
    use crate::release_verdict::finding;
    use openlens_engine::releases::Release;

    #[test]
    fn each_release_links_to_the_board_filtered_on_it() {
        let p = ProjectInfo {
            id: "demo",
            name: "Demo",
            key: "k",
        };
        let row = Release {
            release: "v2 <b>".into(),
            environment: "production".into(),
            state: State::RolledBack,
            share: 0.1,
            first_seen: "2026-11-20 10:00".into(),
            last_seen: "2026-11-21 10:00".into(),
            users: 8,
            users_change: None,
            all_visitors: 12,
            events: 8,
            staging_secs: Some(90_000),
            staged_as: Some("2026-11-19.1".into()),
            deployed_at: Some("2026-11-20 09:58".into()),
            deploy: Some(Status::Succeeded),
            finding: Some(finding("v2", "regressed", "New error: TypeError <x>")),
            runtime: None,
            changes: None,
        };
        let failed = Release {
            release: "v3".into(),
            state: State::Failed,
            users: 0,
            users_change: None,
            all_visitors: 0,
            events: 0,
            deployed_at: None,
            deploy: Some(Status::Failed),
            ..row.clone()
        };
        // The same name in staging: the link to it still has one target.
        let staged = Release {
            environment: "staging".into(),
            ..row.clone()
        };
        let r = Releases {
            audience: None,
            days: 90,
            timezone: "UTC".into(),
            measure: "distinct visitors per day, logged in or not",
            releases: vec![row, staged, failed],
            deploys: Vec::new(),
            deploy_hook: None,
            notes: Default::default(),
            armed: Vec::new(),
            changes_left_out: 0,
            latest: None,
            read_from: Some("2026-11-02".into()),
            kept_per_day: Some(100),
            daily: Default::default(),
        };
        let hook = HookView {
            admin: true,
            new_url: None,
            confirm: None,
        };
        let html = releases(&p, &r, None, &hook).into_string();
        assert!(html.contains("The days before 2026-11-02 were not read"));
        assert!(html.contains("rest on 100 releases a day at most"));
        assert!(
            html.contains("/p/demo?env=production&amp;release=v2%20%3Cb%3E"),
            "{html}"
        );
        let id = r#"id="release-v2 &lt;b&gt;""#;
        assert_eq!(html.matches(id).count(), 1, "{html}");
        assert!(html.contains("rolled back"));
        assert!(html.contains("1 d 1 h"));
        assert!(!html.contains("v2 <b>"), "escaped");
        assert!(html.contains("2026-11-20 09:58"), "the deploy time");
        assert!(
            !html.contains("release=v3"),
            "no board link for a deploy with no traffic"
        );
        assert!(html.contains("Make the URL"));
        assert!(html.contains("regressed"), "the finding");
        assert!(html.contains("TypeError &lt;x&gt;"), "its reason, escaped");
    }

    #[test]
    fn a_regressed_release_is_marked_beyond_colour_and_compared_with_the_one_before() {
        let p = ProjectInfo {
            id: "demo",
            name: "Demo",
            key: "k",
        };
        let old = Release {
            release: "v1".into(),
            environment: "production".into(),
            state: State::Superseded,
            share: 0.0,
            first_seen: "2026-11-10 10:00".into(),
            last_seen: "2026-11-20 10:00".into(),
            users: 10,
            users_change: None,
            all_visitors: 15,
            events: 50,
            staging_secs: None,
            staged_as: None,
            deployed_at: None,
            deploy: None,
            finding: None,
            runtime: None,
            changes: None,
        };
        let new = Release {
            release: "v2".into(),
            state: State::Live,
            share: 1.0,
            users: 20,
            finding: Some(finding("v2", "regressed", "Bounce went up")),
            ..old.clone()
        };
        let r = Releases {
            audience: None,
            days: 90,
            timezone: "UTC".into(),
            measure: "distinct visitors per day, logged in or not",
            releases: vec![new.clone(), old.clone()],
            deploys: Vec::new(),
            deploy_hook: None,
            notes: Default::default(),
            armed: Vec::new(),
            changes_left_out: 0,
            latest: None,
            read_from: Some("2026-11-02".into()),
            kept_per_day: None,
            daily: Default::default(),
        };
        let hook = HookView {
            admin: false,
            new_url: None,
            confirm: None,
        };
        let html = releases(&p, &r, None, &hook).into_string();
        let row = |name: &str| {
            html.split("<tr")
                .find(|r| r.contains(&format!("<code>{name}</code>")))
                .unwrap_or_default()
                .to_owned()
        };
        let (v2, v1) = (row("v2"), row("v1"));
        // Without colour, the finding still shows: an icon and the word.
        let regressed = crate::release_verdict::conclusion_tag("regressed").into_string();
        assert!(v2.contains(&regressed), "{v2}");
        assert!(regressed.contains("<svg") && regressed.contains("regressed"));
        assert!(v2.contains("by claude"), "its author: {v2}");
        assert!(
            !v1.contains(&regressed) && v1.contains("Not analysed yet"),
            "{v1}"
        );
        // The newer release is compared with the one before in its
        // environment; the oldest has nothing to compare with.
        assert!(
            v2.contains("class=\"delta ") && v2.contains(" vs v1"),
            "{v2}"
        );
        assert!(!v1.contains("class=\"delta "), "{v1}");
        // Averages of days: the change made before they were rounded.
        let averages = Releases {
            releases: vec![
                Release {
                    users_change: Some(-0.42),
                    ..new
                },
                old,
            ],
            ..r
        };
        let averages = releases(&p, &averages, None, &hook).into_string();
        assert!(averages.contains("−42%") && html.contains("+100%"));
        assert!(
            !html.contains("style=")
                && !crate::palette_script::without_palette(&html).contains("<script")
        );
    }

    #[test]
    fn without_runtime_stats_no_runtime_line_and_one_explanation_on_the_release_page_only() {
        use openlens_engine::runtime::RuntimeShown;
        use openlens_engine::verdict_backend::LatestCompared;
        let p = ProjectInfo {
            id: "demo",
            name: "Demo",
            key: "k",
        };
        let old = Release {
            release: "v1".into(),
            environment: "production".into(),
            state: State::Superseded,
            share: 0.0,
            first_seen: "2026-11-10 10:00".into(),
            last_seen: "2026-11-20 10:00".into(),
            users: 10,
            users_change: None,
            all_visitors: 15,
            events: 50,
            staging_secs: None,
            staged_as: None,
            deployed_at: None,
            deploy: None,
            finding: None,
            runtime: None,
            changes: None,
        };
        let rt = RuntimeShown {
            restarts: 210,
            restarts_per_day: Some(70.0),
            previous_restarts_per_day: Some(0.5),
            rss_max_bytes: Some(300 << 20),
            previous_rss_max_bytes: Some(200 << 20),
            rss_growth: Some(0.5),
            loop_delay_p99_ms: Some(40.0),
            previous_loop_delay_p99_ms: Some(20.0),
        };
        let new = Release {
            release: "v2".into(),
            state: State::Live,
            runtime: Some(rt.clone()),
            ..old.clone()
        };
        let page = |runtime: Option<RuntimeShown>| {
            let r = Releases {
                audience: None,
                days: 90,
                timezone: "UTC".into(),
                measure: "distinct visitors per day, logged in or not",
                releases: vec![new.clone(), old.clone()],
                deploys: Vec::new(),
                deploy_hook: None,
                notes: Default::default(),
                armed: Vec::new(),
                changes_left_out: 0,
                read_from: None,
                kept_per_day: None,
                daily: Default::default(),
                latest: Some(LatestCompared {
                    release: "v2".into(),
                    environment: "production".into(),
                    previous_release: Some("v1".into()),
                    finding: None,
                    layers: Vec::new(),
                    backend: false,
                    routes: Vec::new(),
                    runtime,
                    note: None,
                }),
            };
            let hook = HookView {
                admin: false,
                new_url: None,
                confirm: None,
            };
            releases(&p, &r, None, &hook).into_string()
        };
        let row = |html: &str, name: &str| {
            html.split("<tr")
                .find(|r| r.contains(&format!("<code>{name}</code>")))
                .and_then(|r| r.split("</tr>").next())
                .unwrap_or_default()
                .to_owned()
        };
        // The list: a line for the release with stats, none for the other,
        // and never the explanation.
        let html = page(None);
        assert!(row(&html, "v2").contains("Runtime"), "{html}");
        assert!(!row(&html, "v1").contains("Runtime"), "{html}");
        let table_end = html.find("</table>").unwrap_or(0);
        assert!(!html[..table_end].contains("captureRuntime"));
        // The Release page: one line says how to get them, and no numbers.
        let card = &html[html.find("ver-h").unwrap_or(0)..];
        assert_eq!(card.matches("captureRuntime()").count(), 1, "{card}");
        assert!(!card.contains("Largest RSS"), "{card}");
        // With stats: the line, each number next to v1, no explanation.
        let html = page(Some(rt));
        let card = &html[html.find("ver-h").unwrap_or(0)..];
        assert!(
            card.contains("Largest RSS") && card.contains("on v1"),
            "{card}"
        );
        assert!(!card.contains("captureRuntime"), "{card}");
        assert!(
            !html.contains("style=")
                && !crate::palette_script::without_palette(&html).contains("<script")
        );
    }
}
