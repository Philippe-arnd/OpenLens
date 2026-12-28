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
use openlens_engine::releases::{Release, Releases, State};
use openlens_engine::verdict::Verdict;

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

/// A verdict as a tag: the word, a tone, and an icon so that the colour
/// is never the only signal (down for regressed, a tick for healthy).
fn verdict_tag(v: Verdict) -> Markup {
    let (class, glyph) = match v {
        Verdict::Healthy => ("tag tone-good", Some("task")),
        Verdict::Regressed => ("tag tone-bad", Some("down")),
        Verdict::Inconclusive | Verdict::NoRegressionSeenLowConfidence => ("tag", None),
        Verdict::RegressedLowConfidence => ("tag tone-warn", Some("down")),
    };
    html! { span class=(class) { @if let Some(g) = glyph { (icon(g)) } (v.shown()) } }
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
        section.card.wide {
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

/// The batch a release was judged in and what it was compared with
/// (#1031, D-162): one line, nothing when it was not judged.
fn batch_line(x: &Release) -> Markup {
    html! {
        @if let Some(b) = x.batch.as_ref().filter(|b| b.releases.len() > 1) {
            p.muted.small {
                "Judged with " (b.releases.len()) " releases: " code { (b.first) } " to " code { (b.last) }
                @if !b.candidates.is_empty() {
                    "; candidates: "
                    @for (i, c) in b.candidates.iter().enumerate() {
                        @if i > 0 { ", " }
                        code { (c) }
                    }
                }
            }
        }
        @if let Some(base) = &x.baseline {
            p.muted.small {
                "Against the " (base.days) " days before (" (base.from) " to " (base.to) "): " (base.sessions) " sessions"
            }
        }
    }
}

/// Releases (#500, #549): `releases.list`, one row per release with its
/// users compared with the release before it in the environment (as on
/// the board: arrow, sign and colour) and its verdict as a tag, the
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
    layout(
        "Releases",
        Some(p),
        html! {
            div.heading { div {
                h1 { "Releases" }
                p.muted { "Last " (r.days) " days, times in " (r.timezone) ". Each release is compared with the 7 days before it in its environment (28 when those are quiet); releases too short to judge alone are judged together, in a batch. Production is judged unless one environment is picked." }
            } }
            @if r.releases.is_empty() {
                (empty_state("release", "No release seen yet: pass one to the SDK or let the browser SDK name builds, and deploys from the hook below show up too.", None))
            } @else {
                (crate::tables::TableCard {
                    label: "Releases",
                    head: html! {},
                    cols: &[
                        Col::Shown("Release"), Col::Shown("Environment"), Col::Shown("State"), Col::Num("Share"),
                        Col::Num("Users"), Col::Num("All visitors"), Col::Signal("Verdict"), Col::Shown("First seen"), Col::Shown("Last seen"),
                        Col::Shown("Deployed"), Col::Shown("Time in staging"), Col::Shown("Board"),
                    ],
                    body: html! { @for (i, x) in r.releases.iter().enumerate() {
                        tr {
                            th scope="row" { code { (x.release) } }
                            td { (x.environment) }
                            td { (state_tag(x.state)) }
                            td.num { (pct(x.share)) }
                            td.num {
                                (x.users)
                                @if let Some(prev) = before(i) {
                                    @if let Some(d) = crate::board::delta(x.users as f64, prev.users as f64, true, false) {
                                        br; (crate::board::delta_mark(&d)) span.muted.small { " vs " (prev.release) }
                                    }
                                }
                            }
                            td.num { (x.all_visitors) }
                            td.small {
                                @match x.verdict {
                                    Some(v) => (verdict_tag(v)),
                                    None if x.reasons.iter().any(|r| r.starts_with("Waiting")) => span.muted { "waiting" },
                                    None => span.muted { "—" },
                                }
                                @if !x.reasons.is_empty() {
                                    ul.reasons { @for reason in x.reasons.iter().take(3) { li { (reason) } } }
                                }
                                (batch_line(x))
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
                summary { h2 { "How releases are judged" } (icon("chev")) }
                div.body {
                    p.muted.small { "A release's share is its part of the environment's distinct visitors per day, logged in or not, without the team (unless nobody else came, as in staging). Users are the people its verdict counts. "
                        strong { "Live" } ": at least 95 % on the latest day. "
                        strong { "Rolling out" } ": below that, not overtaken. "
                        strong { "Superseded" } ": a newer release took the majority. "
                        strong { "Rolled back" } ": it had the majority, then an older release took it back. "
                        strong { "Failed" } " and " strong { "deploying" } ": a deploy the hook reported, with no traffic. "
                        "With deploy records, the release of the latest succeeded deploy is " strong { "live" } " and every release before it " strong { "superseded" } ", with traffic or not: an old release still seen is open tabs, shown in its share. "
                        "Time in staging runs from the build's first event in staging to its first in production. " }
                    p.muted.small { strong { "Verdict" } ": once a release has 30 sessions and 8 users, or a day before the next one, it is compared with the 7 days before it in the environment (28 when those hold under 30 sessions); a release that does not is judged together with the next ones until they do, as a batch, and a check that got worse names the releases it can come from (errors, new error groups, bounce, tasks, Web Vitals, features with a success event, guardrails, the 5xx share and p95 of each server route with enough requests on both, and process restarts per day, where a sharp rise is a crash loop; memory and event-loop delay are shown, not judged): "
                        strong { "healthy" } " when nothing got worse, " strong { "regressed" } " when something did, " strong { "inconclusive" } " with too little before it to compare with. Below 30 sessions and 8 users, a release is judged with "
                        strong { "low confidence" } ": " strong { "regressed (low confidence)" } " when it has a new error group, a Web Vital rated worse or fewer sessions with a completed task than the release before (on at least 3 sessions or samples each), else "
                        strong { "no regression seen (low confidence)" } " once it is a day old. Production is judged unless one environment is picked. Users are compared with the release before it in the same environment." }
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

    /// A release judged in a batch (#1031, D-162) says so, with the
    /// releases it can come from and the days it was compared with; one
    /// judged alone shows only the days.
    #[test]
    fn a_release_judged_in_a_batch_names_the_batch_and_its_baseline() {
        let base = openlens_engine::verdict::Baseline {
            from: "2026-11-13 10:00".into(),
            to: "2026-11-20 10:00".into(),
            days: 7,
            sessions: 420,
        };
        let names = ["v1", "v2", "v3"];
        let row = |name: &str, n: usize| Release {
            release: name.into(),
            environment: "production".into(),
            state: State::Superseded,
            share: 0.0,
            first_seen: "2026-11-20 10:00".into(),
            last_seen: "2026-11-20 10:20".into(),
            users: 4,
            all_visitors: 6,
            events: 40,
            staging_secs: None,
            staged_as: None,
            deployed_at: None,
            deploy: None,
            verdict: Some(Verdict::Regressed),
            reasons: vec!["New error: TypeError (3 users, 5 times) (in v2)".into()],
            runtime: None,
            batch: Some(openlens_engine::verdict::Batch {
                first: "v1".into(),
                last: names.get(n - 1).copied().unwrap_or("v1").into(),
                releases: names.iter().take(n).map(|x| (*x).to_owned()).collect(),
                candidates: if n > 1 { vec!["v2".into()] } else { Vec::new() },
            }),
            baseline: Some(base.clone()),
        };
        let batched = batch_line(&row("v2", 3)).into_string();
        assert!(batched.contains("Judged with 3 releases"), "{batched}");
        assert!(batched.contains("candidates"), "{batched}");
        assert!(batched.contains("Against the 7 days before"), "{batched}");
        let alone = batch_line(&row("v1", 1)).into_string();
        assert!(!alone.contains("Judged with"), "{alone}");
        assert!(alone.contains("Against the 7 days before"), "{alone}");
    }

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
            all_visitors: 12,
            events: 8,
            staging_secs: Some(90_000),
            staged_as: Some("2026-11-19.1".into()),
            deployed_at: Some("2026-11-20 09:58".into()),
            deploy: Some(Status::Succeeded),
            verdict: Some(Verdict::Regressed),
            reasons: vec!["New error: TypeError <x> (3 users, 5 times)".into()],
            runtime: None,
            batch: None,
            baseline: None,
        };
        let failed = Release {
            release: "v3".into(),
            state: State::Failed,
            users: 0,
            all_visitors: 0,
            events: 0,
            deployed_at: None,
            deploy: Some(Status::Failed),
            ..row.clone()
        };
        let r = Releases {
            audience: None,
            days: 90,
            timezone: "UTC".into(),
            measure: "distinct visitors per day, logged in or not",
            releases: vec![row, failed],
            deploys: Vec::new(),
            deploy_hook: None,
            notes: Default::default(),
            armed: Vec::new(),
            latest: None,
        };
        let hook = HookView {
            admin: true,
            new_url: None,
            confirm: None,
        };
        let html = releases(&p, &r, None, &hook).into_string();
        assert!(
            html.contains("/p/demo?env=production&amp;release=v2%20%3Cb%3E"),
            "{html}"
        );
        assert!(html.contains("rolled back"));
        assert!(html.contains("1 d 1 h"));
        assert!(!html.contains("v2 <b>"), "escaped");
        assert!(html.contains("2026-11-20 09:58"), "the deploy time");
        assert!(
            !html.contains("release=v3"),
            "no board link for a deploy with no traffic"
        );
        assert!(html.contains("Make the URL"));
        assert!(html.contains("regressed"), "the verdict");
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
            all_visitors: 15,
            events: 50,
            staging_secs: None,
            staged_as: None,
            deployed_at: None,
            deploy: None,
            verdict: Some(Verdict::Healthy),
            reasons: Vec::new(),
            runtime: None,
            batch: None,
            baseline: None,
        };
        let new = Release {
            release: "v2".into(),
            state: State::Live,
            share: 1.0,
            users: 20,
            verdict: Some(Verdict::Regressed),
            reasons: vec!["Bounce went up".into()],
            ..old.clone()
        };
        let r = Releases {
            audience: None,
            days: 90,
            timezone: "UTC".into(),
            measure: "distinct visitors per day, logged in or not",
            releases: vec![new, old],
            deploys: Vec::new(),
            deploy_hook: None,
            notes: Default::default(),
            armed: Vec::new(),
            latest: None,
        };
        let hook = HookView {
            admin: false,
            new_url: None,
            confirm: None,
        };
        let html = releases(&p, &r, None, &hook).into_string();
        let row = |name: &str| {
            html.split("<tr>")
                .find(|r| r.contains(&format!("<code>{name}</code>")))
                .unwrap_or_default()
                .to_owned()
        };
        let (v2, v1) = (row("v2"), row("v1"));
        // Without colour, the regressed verdict still shows: an icon and the word.
        let regressed = verdict_tag(Verdict::Regressed).into_string();
        assert!(v2.contains(&regressed), "{v2}");
        assert!(regressed.contains("<svg") && regressed.contains("regressed"));
        assert!(!v1.contains(&regressed), "{v1}");
        // The newer release is compared with the one before in its
        // environment; the oldest has nothing to compare with.
        assert!(
            v2.contains("class=\"delta ") && v2.contains(" vs v1"),
            "{v2}"
        );
        assert!(!v1.contains("class=\"delta "), "{v1}");
        assert!(
            !html.contains("style=")
                && !crate::palette_script::without_palette(&html).contains("<script")
        );
    }

    #[test]
    fn without_runtime_stats_no_runtime_line_and_one_explanation_on_the_release_page_only() {
        use openlens_engine::runtime::RuntimeShown;
        use openlens_engine::verdict_backend::LatestVerdict;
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
            all_visitors: 15,
            events: 50,
            staging_secs: None,
            staged_as: None,
            deployed_at: None,
            deploy: None,
            verdict: Some(Verdict::Healthy),
            reasons: Vec::new(),
            runtime: None,
            batch: None,
            baseline: None,
        };
        let rt = RuntimeShown {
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
            verdict: Some(Verdict::Regressed),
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
                latest: Some(LatestVerdict {
                    release: "v2".into(),
                    environment: "production".into(),
                    previous_release: Some("v1".into()),
                    verdict: Some(Verdict::Regressed),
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
            html.split("<tr>")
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
