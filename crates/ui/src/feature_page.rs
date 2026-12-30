//! One feature's page (#411): `Projects › project › Product › Feature map ›
//! area › feature`. The overview ends with a list of its parts (errors,
//! recorded sessions, flags, releases, map versions, how it is used), each
//! at its own address with the board filters and a link back (#1364).

use super::*;

/// What a feature page shows.
pub struct FeaturePage<'a> {
    /// The project.
    pub p: &'a ProjectInfo<'a>,
    /// The feature as declared.
    pub feature: &'a openlens_featuremap::Feature,
    /// Its numbers, findings and neighbours.
    pub ctx: &'a openlens_engine::FeatureContext,
    /// The part shown: one of [`TABS`].
    pub tab: &'a str,
    /// The board filters, carried by every link.
    pub filters: &'a Filters,
    /// Of `ctx.sessions`, the ones with a recording.
    pub replays: &'a [&'a openlens_engine::maphealth::FeatureSession],
    /// (version, saved at, author) of the map versions.
    pub versions: &'a [(i64, String, Option<String>)],
    /// The previous and next features of its area.
    pub prev: Option<(&'a str, &'a str)>,
    /// See `prev`.
    pub next: Option<(&'a str, &'a str)>,
    /// Its funnel and paths to success, on *How it is used* (#620); `None`
    /// elsewhere, or when they could not be computed.
    pub paths: Option<&'a openlens_engine::FeaturePaths>,
    /// How long its tasks take, on *How it is used* (#1198); `None`
    /// elsewhere, or when it could not be read. Read, it can still be
    /// none: no task to time.
    pub task_time: Option<Option<&'a openlens_engine::TaskTime>>,
    /// What its users said, last 30 days (#718): counts for everyone, the
    /// texts for admins; `None` on the other tabs or when unreadable.
    pub feedback: Option<&'a openlens_engine::feedback::FeedbackReport>,
    /// Its health in words (#1062), on the overview; `None` elsewhere or
    /// when it could not be computed.
    pub health: Option<&'a openlens_engine::feature_health::FeatureHealth>,
    /// Its searches with no result and the help asked for (#1104), on
    /// *How it is used*: the texts for admins only.
    pub searches: Option<&'a openlens_engine::searches::Searches>,
    /// What becomes of its AI answers (#1101), on *How it is used*; `None`
    /// elsewhere, without any, or when it could not be read.
    pub ai: Option<&'a openlens_engine::ai_outcomes::AiFeature>,
}

/// The parts of a feature page (`?tab=`), the first being the default.
pub const TABS: &[&str] = &[
    "overview", "errors", "replays", "flags", "releases", "history", "use",
];

/// The parts of [`FeaturePage::ctx`] that `tab` shows, by the names of
/// [`openlens_engine::maphealth::PARTS`]: the only ones that the server
/// reads for it. A tab that shows more has to name it here. The health of
/// the map, a long read, is for *How it is used* only.
#[must_use]
pub fn tab_parts(tab: &str) -> &'static [&'static str] {
    match tab {
        "errors" => &["errors"],
        "replays" => &["sessions"],
        "flags" => &["flags"],
        "releases" => &["releases"],
        "history" => &[],
        "use" => &["map"],
        _ => &["flags"],
    }
}

/// The feature page.
pub fn feature_page(v: &FeaturePage<'_>) -> Markup {
    let f = v.feature;
    let area = f.area.clone().unwrap_or_else(|| "Ungrouped".to_owned());
    let crumbs = Crumbs(vec![
        ("Projects".to_owned(), Some("/projects".to_owned())),
        (v.p.name.to_owned(), Some(format!("/p/{}", v.p.id))),
        ("Feature map".to_owned(), Some(format!("/p/{}/map", v.p.id))),
        (
            area.clone(),
            // The area's row in the map health's Areas table; a feature
            // without an area opens the map itself.
            Some(match f.area.as_deref() {
                Some(a) => format!("/p/{}/map#{}", v.p.id, crate::features::area_anchor(a)),
                None => format!("/p/{}/map", v.p.id),
            }),
        ),
        (f.name.clone(), None),
    ]);
    let fl = v.filters;
    let pid = v.p.id;
    let at = |tab: &str| {
        let path = format!("/features/{}", url_enc(&f.key));
        if tab == "overview" {
            detail_url(pid, &path, fl)
        } else {
            detail_url(pid, &format!("{path}?tab={tab}"), fl)
        }
    };
    let flow = detail_url(pid, &format!("/flows?from={}", url_enc(&f.key)), fl);
    let parts = [
        (at("errors"), "Errors", "In the sessions that used it"),
        (
            at("replays"),
            "Sessions to watch",
            "The latest recorded ones that used it",
        ),
        (at("flags"), "Flags", "On while it was used"),
        (at("releases"), "Releases", "Its use in each one"),
        (
            at("history"),
            "Map versions",
            "When the feature map changed",
        ),
        (flow, "Feature flow", "What people do after it"),
        (
            at("use"),
            "How it is used",
            "Its pages, funnel, paths, task time, searches and the features around it",
        ),
    ];
    // Prev / next stay on the same part.
    let prev_next = |k: &str| {
        let path = format!("/features/{}", url_enc(k));
        if v.tab == "overview" {
            detail_url(pid, &path, fl)
        } else {
            detail_url(pid, &format!("{path}?tab={}", v.tab), fl)
        }
    };
    // The health summary replaces the purpose under the name on the Overview tab
    // (#1062); the other tabs keep the purpose.
    let health = v.health.filter(|_| v.tab == "overview");
    layout_with(
        "Feature map",
        Some(v.p),
        &crumbs,
        html! {
            (crate::detail::entity(&f.name, html! {
                (f.name) @if let Some(h) = health { (crate::feature_health::tag(h)) }
            }, html! {
                @if let Some(h) = health { p.summary { (h.summary) } }
                @else if let Some(purpose) = &f.purpose { p.muted { (purpose) } }
                dl.facts {
                    div { dt { "Key" } dd { code { (f.key) } } }
                    div { dt { "Area" } dd { (area) } }
                    @if let Some(o) = &f.owner { div { dt { "Owner" } dd { (o) } } }
                    @if !v.ctx.app_outcomes.is_empty() {
                        div { dt { "Serves" } dd { @for (i, o) in v.ctx.app_outcomes.iter().enumerate() { @if i > 0 { ", " } (o.name) } } }
                    }
                    @if let Some(s) = &f.success { div { dt { "Success event" } dd { code { (s) } } } }
                    @if let Some(st) = f.stage.as_deref().filter(|s| *s != "live") { div { dt { "Stage" } dd { (capital(st)) } } }
                    @if let Some(c) = &f.cadence { div { dt { "Expected use" } dd { (capital(c)) } } }
                    @if !f.says.is_empty() {
                        div { dt { "Users call it" } dd { @for (i, w) in f.says.iter().enumerate() { @if i > 0 { ", " } "“" (w) "”" } } }
                    }
                }
            }, html! {}))
            @if v.tab != "overview" { p.small { a href=(at("overview")) { "‹ Back to " (f.name) } } }
            @if v.tab == "errors" {
                section.card.wide {
                    h2.coral { (icon("alert")) "Errors in sessions that used it" }
                    @if let Some(x) = unread(v.ctx, "errors") { (x) }
                    @else if v.ctx.errors.is_empty() { p.muted { "No error in those sessions in the last 30 days." } }
                    @else {
                        table.plain {
                            thead { tr { th { "Message" } (th_num("Times")) (th_num("Users")) th { span.sr-only { "Replay" } } } }
                            tbody { @for e in &v.ctx.errors {
                                tr { td { code { (e.message) } } td.num { (compact(e.count)) } td.num { (compact(e.users)) }
                                     td { @if let Some(sid) = &e.last_session { a href={ "/p/" (pid) "/replays/" (url_enc(sid)) } { "Latest session" } } } }
                            } }
                        }
                        p.small { a href=(detail_url(pid, "/errors", fl)) { "All error groups →" } }
                    }
                }
            } @else if v.tab == "replays" {
                section.card.wide {
                    h2.violet { (icon("play")) "Recorded sessions that used it" }
                    @if let Some(x) = unread(v.ctx, "sessions") { (x) }
                    @else if v.replays.is_empty() { p.muted { "No recording among the latest sessions that used it (replay off, no consent, or not kept)." } }
                    @else {
                        table.plain {
                            thead { tr { th { "Last use" } th { "User" } th { "Outcome" } th { span.sr-only { "Play" } } } }
                            tbody { @for r in v.replays {
                                tr { td.mono { (local_time(&r.at, &v.filters.tz, false)) }
                                     td.mono { a href={ "/p/" (pid) "/people/" (url_enc(&r.distinct_id)) } { (r.distinct_id) } }
                                     td { @if r.succeeded { span.chip { "succeeded" } } @else if f.success.is_some() { span.muted { "did not succeed" } } @else { span.muted { "—" } } }
                                     td { a href={ "/p/" (pid) "/replays/" (url_enc(&r.session_id)) } { "Play" } } }
                            } }
                        }
                    }
                }
            } @else if v.tab == "flags" {
                section.card.wide {
                    h2.sun { (icon("flag")) "Flags on while it was used" }
                    @if let Some(x) = unread(v.ctx, "flags") { (x) }
                    @else if v.ctx.flags.is_empty() { p.muted { "No flag was on during its use in the last 30 days." } }
                    @else {
                        table.plain {
                            thead { tr { th { "Flag" } (th_num("Users with it on")) (th_num("Succeeded")) } }
                            tbody { @for x in &v.ctx.flags {
                                tr { th scope="row" { a href={ "/p/" (pid) "/flags-edit?key=" (url_enc(&x.flag)) } { code { (x.flag) } } }
                                     td.num { (compact(x.users)) @if let Some(share) = x.share { br; span.muted.small { (pct(share)) " of its users" } } }
                                     td.num { @if f.success.is_some() { (pct(x.success_rate.unwrap_or(0.0))) } @else { span.muted { "—" } } } }
                            } }
                        }
                        @if let Some(x) = v.ctx.unread.iter().find(|x| x.part == "users") {
                            p.muted.small { "The share of its users who had each flag on could not be read: " (x.reason.words()) "." }
                        }
                        p.muted.small { "From the flags the SDK reports on each event. Compare with the feature's overall success, on its page." }
                    }
                }
            } @else if v.tab == "releases" {
                @if !v.ctx.touched_by.is_empty() {
                    section.card.wide aria-labelledby="touched-by-h" {
                        h2 #touched-by-h { "Changed by these releases" }
                        ul {
                            @for (release, files) in &v.ctx.touched_by {
                                li { code { (release) } " " span.muted.small { (files) " changed file" @if *files != 1 { "s" } " in its code paths" } }
                            }
                        }
                        p.muted.small { "From each release's changed files, read from GitHub, matched against the feature's code paths in the map version in force for that release." }
                    }
                }
                section.card.wide {
                    h2.coral { (icon("release")) "Use per release" }
                    @if let Some(x) = unread(v.ctx, "releases") { (x) }
                    @else if v.ctx.releases.is_empty() { p.muted { "Not used in the last 90 days." } }
                    @else {
                        table.plain {
                            thead { tr { th { "Release" } th { "Since" } (th_num("Users")) (th_num("Uses")) (th_num("Succeeded")) th { "Counted with" } } }
                            tbody { @for r in &v.ctx.releases {
                                tr { th scope="row" { @if r.release == "untagged" { span.muted { "untagged" } } @else { a href=(detail_url(pid, &format!("/features/{}?release={}", url_enc(&f.key), url_enc(&r.release)), &Filters { release: None, ..fl.clone() })) { code { (r.release) } } } }
                                     td.mono { (r.first_seen.get(..10).unwrap_or(&r.first_seen)) }
                                     td.num { (compact(r.users)) } td.num { (compact(r.uses)) }
                                     td.num { @if f.success.is_some() { (pct(r.success_rate.unwrap_or(0.0))) } @else { span.muted { "—" } } }
                                     td.small { @match r.map_version {
                                         Some(n) => { a href={ "/p/" (v.p.id) "/map?v=" (n) } { "map v" (n) } @if r.before_first_map { span.muted { " (released before the first map)" } } @if r.not_in_map { span.muted { " · not in that map" } } },
                                         None => span.muted { "current map" },
                                     } } }
                            } }
                        }
                        p.muted.small { "Each release is counted with the map version in force when it came out, so a later push does not rewrite its numbers." }
                        p.small { a href=(detail_url(pid, "/timeline", fl)) { "Release timeline →" } }
                    }
                }
            } @else if v.tab == "history" {
                section.card.wide {
                    h2.sky { (icon("clock")) "Map versions" }
                    @if v.versions.is_empty() { p.muted { "No stored version yet." } }
                    @else {
                        table.plain {
                            thead { tr { th { "Version" } th { "Saved" } th { "By" } th { span.sr-only { "Open" } } } }
                            tbody { @for (n, at, by) in v.versions {
                                tr { td.num { (n) } td.mono { (at.get(..16).unwrap_or(at)) } td { (by.as_deref().unwrap_or("—")) }
                                     td { a href={ "/p/" (v.p.id) "/map?v=" (n) } { "Open" } } }
                            } }
                        }
                    }
                    @if !f.renamed_from.is_empty() { p.small { "Formerly: " @for (i, k) in f.renamed_from.iter().enumerate() { @if i > 0 { ", " } code { (k) } } } }
                }
            } @else if v.tab == "use" {
                div.kpis {
                    section.card.mini {
                        h2 { (icon("route")) "How it is reached" }
                        @if f.entry.routes.is_empty() { p.empty-line { "No route declared." } }
                        ul { @for r in &f.entry.routes { li { code { (r) } } } }
                        @if !f.steps.is_empty() { p.small { "Steps: " (f.steps.join(" → ")) } }
                        @if !f.paths.is_empty() { p.small { "Code: " @for (i, g) in f.paths.iter().enumerate() { @if i > 0 { ", " } code { (g) } } } }                    }
                    section.card.mini {
                        h2 { (icon("funnel")) "Related features" }
                        @if !f.requires.is_empty() { p.small { "Requires: " @for (i, k) in f.requires.iter().enumerate() { @if i > 0 { ", " } a href={ "/p/" (v.p.id) "/features/" (url_enc(k)) } { (k) } } } }
                        @if !v.ctx.required_by.is_empty() { p.small { "Required by: " @for (i, k) in v.ctx.required_by.iter().enumerate() { @if i > 0 { ", " } a href={ "/p/" (v.p.id) "/features/" (url_enc(k)) } { (k) } } } }
                        @if !v.ctx.area_peers.is_empty() { p.small { "Same area: " @for (i, k) in v.ctx.area_peers.iter().enumerate() { @if i > 0 { ", " } a href={ "/p/" (v.p.id) "/features/" (url_enc(k)) } { (k) } } } }
                    }
                }
                @if let Some(x) = v.ai { (crate::ai_outcomes::card(x, openlens_engine::feature_health::DAYS)) }
                (funnel(f, v.paths, v.task_time))
                (paths(f, v.paths))
                @if let Some(x) = v.searches { (crate::searches::section(x, false, &v.filters.tz)) }
                @if !v.ctx.relations.is_empty() {
                    (relations(v.p.id, &v.ctx.relations))
                }
                @for x in &v.ctx.partial { p.muted.small { (crate::features::ticks(x)) "." } }
                @for part in ["map", "candidates", "drift", "relations"] {
                    @if let Some(x) = unread(v.ctx, part) { (x) }
                }
                @if !v.ctx.candidates.is_empty() {
                    (shapes(v.p.id, &v.ctx.candidates, 0))
                }
                @if !v.ctx.findings.is_empty() {
                    section.card.wide {
                        h2.coral { (icon("alert")) "Findings" }
                        ul { @for x in &v.ctx.findings { li { strong { (x.level) } " · " (x.message) } } }
                    }
                }
            } @else {
                // The mockup's order (#1062): the signals behind the
                // verdict, where people struggle, its pages, who uses it
                // and what changed it; then what its users say and its parts.
                @match health {
                    Some(h) => {
                        (crate::feature_health::signals(h))
                        (crate::feature_health::targets(h))
                        (crate::feature_health::struggle(pid, h))
                        (crate::feature_health::pages(h))
                        (crate::feature_health::people_and_changes(pid, h, v.ctx))
                    },
                    None => section.card.wide { p.muted { "Its health is not available right now. Reload the page in a moment." } },
                }
                @if let Some(x) = v.feedback.filter(|x| x.all() > 0) { (feedback(v.p.id, &v.filters.tz, x)) }
                (more(&f.name, &parts))
            }
            nav.prev-next aria-label="Features of this area" {
                @if let Some((k, n)) = v.prev { a href=(prev_next(k)) { "‹ " (n) } }
                @if let Some((k, n)) = v.next { a href=(prev_next(k)) { (n) " ›" } }
            }
        },
    )
}

/// The parts of the page, each at its own address: its link, its name and
/// what it holds.
fn more(name: &str, parts: &[(String, &str, &str)]) -> Markup {
    html! {
        nav.card.wide aria-labelledby="more-h" {
            h2 #more-h { "More about " (name) }
            ul.plain-list role="list" {
                @for (href, label, holds) in parts {
                    li { a href=(href) { (label) } " " span.muted.small { (holds) } }
                }
            }
        }
    }
}

/// That `part` of the page could not be read, and why; none when it was.
/// Its place says so, instead of that there is nothing.
pub(crate) fn unread(ctx: &openlens_engine::FeatureContext, part: &str) -> Option<Markup> {
    let x = ctx.unread.iter().find(|x| x.part == part)?;
    Some(html! { p.muted { (x.words()) "." } })
}

/// What its users said (#718): the feedbacks per rating, the texts after
/// a *Not great* mood check (#1126) and what agents recorded (#1130),
/// then the latest texts with their rating, date and how they were placed
/// here for admins (and who sent them); a viewer sees the counts only.
fn feedback(pid: &str, tz: &str, x: &openlens_engine::feedback::FeedbackReport) -> Markup {
    let most = x.by_rating.iter().map(|r| r.1).max().unwrap_or(0).max(1) as f64;
    html! {
        section.card.wide aria-labelledby="said-h" {
            h2 id="said-h" { (icon("idea")) "What users say" " " span.count { (compact(x.all())) } }
            p.muted.small {
                (compact(x.total)) " feedback in the last " (x.days) " days"
                @if let Some(m) = x.mean_rating { ", rated " (format!("{m:.1}")) " out of 5 on average" }
                @if x.unrated > 0 { ", " (compact(x.unrated)) " without a rating" }
                @if x.not_great > 0 { ", " (compact(x.not_great)) " text" @if x.not_great != 1 { "s" } " after Not great" }
                @if x.surveys > 0 { ", " (compact(x.surveys)) " answer" @if x.surveys != 1 { "s" } " to surveys" }
                @if x.recorded > 0 { ", " (compact(x.recorded)) " recorded by agents" }
                ". " a href={ "/p/" (pid) "/feedback" } { "All feedback" }
            }
            @if x.total > 0 {
                table.share-bars aria-label="Feedback per rating" { tbody { @for (r, n) in x.by_rating.iter().rev() {
                    tr { th scope="row" { (r) " / 5" } td.bar { (crate::board::barcell(*n as f64 / most)) } td.num.muted { (compact(*n)) } }
                } } }
            }
            @if x.texts {
                @if !x.latest.is_empty() {
                    (crate::feedback_page::texts(pid, &x.latest, tz))
                    p.muted.small { "The latest " (x.latest.len()) ". Feedback texts are removed after 90 days; the rating stays." }
                }
            } @else {
                p.muted.small { "Only admins read what users wrote." }
            }
        }
    }
}

/// Its funnel (#620) and how long its tasks take (#1198), both on the
/// board until then, or why there is none.
fn funnel(
    f: &openlens_featuremap::Feature,
    x: Option<&openlens_engine::FeaturePaths>,
    time: Option<Option<&openlens_engine::TaskTime>>,
) -> Markup {
    html! {
        section.card.wide aria-labelledby="fun-h" {
            h2 id="fun-h" { (icon("funnel")) "Funnel" }
            @match x.map(|x| &x.funnel) {
                None => p.muted { "The funnel is not available right now. Reload the page in a moment." },
                Some(None) => p.muted { "No funnel: it needs 2 to 8 steps, declared under " code { "steps:" } " in the feature map (the success event ends them)." },
                Some(Some(fun)) => {
                    div.scroll {
                        table.pulse {
                            thead { tr { th scope="col" { "Step" } th scope="col" { "Reached" } (th_num("Users")) (th_num("Time from the step before")) } }
                            tbody { @for (i, st) in fun.steps.iter().enumerate() {
                                tr {
                                    th scope="row" { span.muted { (i + 1) ". " } (st.event) }
                                    td.adopt { (crate::board::barcell(st.conversion)) }
                                    td.num { (compact(st.users)) }
                                    td.num.muted { @if i > 0 { (duration(st.median_secs)) } }
                                }
                            } }
                        }
                    }
                    p.muted.small { "Its declared steps, in order, within a day of the first, last 30 days. The time is the median from the step before." }
                }
            }
            @match time {
                None => p.muted { "The task time is not available right now. Reload the page in a moment." },
                Some(Some(t)) => {
                    p { "Task time: median " strong { (duration(t.median_secs)) } ", 90% within " strong { (duration(t.p90_secs)) } "." }
                    p.muted.small { (compact(t.tasks)) " completed task" @if t.tasks != 1 { "s" } ", from its first use to its success event, last 30 days." }
                },
                Some(None) => {
                    @if f.success.is_some() {
                        p.muted.small { "No task time: no task was completed in the last 30 days, or its success event fires with its first use." }
                    }
                },
            }
        }
    }
}

/// The paths to its success (#620, on the board until then), or why there
/// is none.
fn paths(f: &openlens_featuremap::Feature, x: Option<&openlens_engine::FeaturePaths>) -> Markup {
    html! {
        section.card.wide aria-labelledby="paths-h" {
            h2 id="paths-h" { (icon("task")) "Paths to its success" }
            @if f.success.is_none() {
                p.muted { "No success event declared, so no path leads to one." }
            } @else if let Some(x) = x {
                p.muted.small { "The last features users started in the day before reaching it for the first time, last 30 days." }
                (crate::flow::journey_list(&x.journeys, &|k: &str| k.to_owned()))
            } @else {
                p.muted { "The paths are not available right now. Reload the page in a moment." }
            }
        }
    }
}

/// `weekly` → `Weekly`: a map value (#1080) as the page shows it.
fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |first| first.to_uppercase().chain(c).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A feature with one step and a success event.
    fn export() -> openlens_featuremap::Feature {
        openlens_featuremap::Feature {
            key: "export".into(),
            name: "Export".into(),
            purpose: None,
            owner: None,
            serves: vec![],
            cadence: None,
            stage: None,
            says: vec![],
            targets: Default::default(),
            entry: openlens_featuremap::Entry::default(),
            steps: vec!["export_open".into()],
            success: Some("export_done".into()),
            area: None,
            requires: vec![],
            renamed_from: vec![],
            events: vec![],
            server: vec![],
            paths: vec![],
        }
    }

    #[test]
    fn the_replays_tab_prints_the_last_use_in_the_project_zone() {
        // #566: the tab cut the timestamp cast to text at 16 characters,
        // which could keep the ISO `T` and was always UTC.
        let p = ProjectInfo {
            id: "p1",
            name: "P",
            key: "k",
        };
        let feature = openlens_featuremap::Feature {
            key: "export".into(),
            name: "Export".into(),
            purpose: None,
            owner: None,
            serves: vec![],
            cadence: None,
            stage: None,
            says: vec![],
            targets: Default::default(),
            entry: openlens_featuremap::Entry::default(),
            steps: vec![],
            success: None,
            area: None,
            requires: vec![],
            renamed_from: vec![],
            events: vec![],
            server: vec![],
            paths: vec![],
        };
        let ctx = openlens_engine::FeatureContext::default();
        let filters = Filters {
            tz: "Europe/Paris".into(),
            ..Filters::default()
        };
        let s = openlens_engine::maphealth::FeatureSession {
            session_id: "s1".into(),
            distinct_id: "u1".into(),
            at: "2026-11-16T20:49:31.5".into(),
            succeeded: false,
        };
        let html = feature_page(&FeaturePage {
            p: &p,
            feature: &feature,
            ctx: &ctx,
            tab: "replays",
            filters: &filters,
            replays: &[&s],
            versions: &[],
            prev: None,
            next: None,
            paths: None,
            task_time: None,
            feedback: None,
            health: None,
            searches: None,
            ai: None,
        })
        .into_string();
        assert!(!crate::tests::has_iso_time(&html), "{html}");
        // Paris is ahead of UTC in November.
        assert!(html.contains("2026-11-16 21:49"), "{html}");
    }

    #[test]
    fn a_part_that_was_not_read_says_so_instead_of_nothing() {
        let p = ProjectInfo {
            id: "p1",
            name: "P",
            key: "k",
        };
        let (feature, filters) = (export(), Filters::default());
        let render = |ctx: &openlens_engine::FeatureContext, tab| {
            feature_page(&FeaturePage {
                p: &p,
                feature: &feature,
                ctx,
                tab,
                filters: &filters,
                replays: &[],
                versions: &[],
                prev: None,
                next: None,
                paths: None,
                task_time: None,
                feedback: None,
                health: None,
                searches: None,
                ai: None,
            })
            .into_string()
        };
        // Its tab, the part it shows, and what it says without one.
        for (tab, part, nothing) in [
            ("errors", "errors", "No error in those sessions"),
            ("replays", "sessions", "No recording among"),
            ("flags", "flags", "No flag was on"),
            ("releases", "releases", "Not used in the last 90 days"),
            ("use", "candidates", "\u{0}"),
        ] {
            let mut ctx = openlens_engine::FeatureContext::default();
            let html = render(&ctx, tab);
            assert!(!html.contains("could not be read: it took"), "{html}");
            assert_eq!(html.contains(nothing), tab != "use", "{html}");
            ctx.unread = vec![openlens_engine::maphealth::UnreadPart {
                part,
                reason: openlens_engine::UnreadReason::TimeLimit,
                error: String::new(),
            }];
            let html = render(&ctx, tab);
            assert!(
                html.contains("could not be read: it took too long."),
                "{html}"
            );
            assert!(!html.contains(nothing), "{html}");
        }
        // Without the users of the feature, a flag has no share: said too.
        let mut ctx = openlens_engine::FeatureContext {
            flags: vec![openlens_engine::maphealth::FeatureFlag {
                flag: "beta".into(),
                users: 3,
                ..Default::default()
            }],
            ..Default::default()
        };
        let missing = "had each flag on could not be read: it took too long.";
        assert!(!render(&ctx, "flags").contains(missing));
        ctx.unread = vec![openlens_engine::maphealth::UnreadPart {
            part: "users",
            reason: openlens_engine::UnreadReason::TimeLimit,
            error: String::new(),
        }];
        assert!(render(&ctx, "flags").contains(missing));
    }

    #[test]
    fn how_it_is_used_holds_its_funnel_and_its_paths_to_success() {
        // #620: the board's Funnels and Journeys are on each feature's page.
        let p = ProjectInfo {
            id: "p1",
            name: "P",
            key: "k",
        };
        let mut feature = export();
        let step = |event: &str, users, conversion| openlens_engine::FunnelStep {
            event: event.into(),
            users,
            user_days: users,
            conversion,
            median_secs: 90.0,
        };
        let paths = openlens_engine::FeaturePaths {
            funnel: Some(openlens_engine::Funnel {
                feature: "export".into(),
                steps: vec![step("export_open", 10, 1.0), step("export_done", 4, 0.4)],
            }),
            journeys: vec![openlens_engine::Journey {
                success: "export_done".into(),
                feature: "export".into(),
                path: vec!["search".into()],
                users: 4,
                share: 1.0,
            }],
        };
        let ctx = openlens_engine::FeatureContext::default();
        let filters = Filters::default();
        let render = |feature: &openlens_featuremap::Feature, tab, paths| {
            feature_page(&FeaturePage {
                p: &p,
                feature,
                ctx: &ctx,
                tab,
                filters: &filters,
                replays: &[],
                versions: &[],
                prev: None,
                next: None,
                paths,
                task_time: Some(None),
                feedback: None,
                health: None,
                searches: None,
                ai: None,
            })
            .into_string()
        };
        let html = render(&feature, "use", Some(&paths));
        let funnel = &html[html.find(r#"id="fun-h""#).unwrap()..];
        let funnel = &funnel[..funnel.find("</section>").unwrap()];
        assert!(
            funnel.find("export_open") < funnel.find("export_done"),
            "{funnel}"
        );
        assert!(funnel.contains("<th scope=\"row\">"), "{funnel}");
        let journeys = &html[html.find(r#"id="paths-h""#).unwrap()..];
        assert!(
            journeys.contains("<ul class=\"journeys\">") && journeys.contains(">search<"),
            "{journeys}"
        );
        // The other parts do not compute them; a failed computation says so.
        for tab in ["errors", "overview"] {
            assert!(!render(&feature, tab, None).contains(r#"id="fun-h""#));
        }
        assert!(render(&feature, "use", None).contains("not available right now"));
        // Nothing declared: each block says what to declare.
        feature.steps.clear();
        feature.success = None;
        let empty = openlens_engine::FeaturePaths::default();
        let html = render(&feature, "use", Some(&empty));
        assert!(html.contains("No funnel: it needs 2 to 8 steps"), "{html}");
        assert!(html.contains("No success event declared"), "{html}");
        // What the map says of it (#1080, D-172): its stage unless live,
        // the use expected and the users' words.
        feature.stage = Some("beta".into());
        feature.cadence = Some("weekly".into());
        feature.says = vec!["my exports".into()];
        let html = render(&feature, "errors", None);
        assert!(html.contains("<dt>Stage</dt><dd>Beta</dd>"), "{html}");
        assert!(
            html.contains("<dt>Expected use</dt><dd>Weekly</dd>"),
            "{html}"
        );
        assert!(html.contains("“my exports”"), "{html}");
        feature.stage = Some("live".into());
        assert!(!render(&feature, "errors", None).contains("<dt>Stage</dt>"));
    }

    /// #1198: how long its tasks take is beside its funnel, and each of the
    /// two shows without the other.
    #[test]
    fn how_it_is_used_says_how_long_its_tasks_take() {
        let p = ProjectInfo {
            id: "p1",
            name: "P",
            key: "k",
        };
        let feature = export();
        let ctx = openlens_engine::FeatureContext::default();
        let filters = Filters::default();
        let bare = openlens_engine::FeaturePaths::default();
        let time = openlens_engine::TaskTime {
            feature: "export".into(),
            median_secs: 42.0,
            p90_secs: 200.0,
            tasks: 12,
        };
        let card = |paths, task_time| {
            let html = feature_page(&FeaturePage {
                p: &p,
                feature: &feature,
                ctx: &ctx,
                tab: "use",
                filters: &filters,
                replays: &[],
                versions: &[],
                prev: None,
                next: None,
                paths,
                task_time,
                feedback: None,
                health: None,
                searches: None,
                ai: None,
            })
            .into_string();
            let card = &html[html.find(r#"id="fun-h""#).unwrap()..];
            card[..card.find("</section>").unwrap()].to_owned()
        };
        let timed = card(Some(&bare), Some(Some(&time)));
        assert!(
            timed.contains(&duration(time.median_secs))
                && timed.contains(&duration(time.p90_secs))
                && timed.contains("12 completed tasks"),
            "{timed}"
        );
        // Nothing to time is said, and is not the same as not read.
        let none = card(Some(&bare), Some(None));
        assert!(none.contains("No task time"), "{none}");
        assert!(!none.contains("not available"), "{none}");
        let unread = card(Some(&bare), None);
        assert!(unread.contains("No funnel"), "{unread}");
        assert!(unread.contains("not available right now"), "{unread}");
        assert!(!unread.contains("No task time"), "{unread}");
        // Without the funnel, the task time still shows.
        let alone = card(None, Some(Some(&time)));
        assert!(alone.contains("funnel is not available"), "{alone}");
        assert!(alone.contains(&duration(time.median_secs)), "{alone}");
    }

    #[test]
    fn the_overview_shows_the_health_and_says_what_is_missing() {
        // #1062: its missed targets beside the name, then the signals, where people
        // struggle, its pages and who uses it, in the mockup's order.
        use openlens_engine::feature_health::{self as fh, Measures};
        let p = ProjectInfo {
            id: "p1",
            name: "P",
            key: "k",
        };
        let feature = openlens_featuremap::Feature {
            key: "checkout".into(),
            name: "Checkout".into(),
            purpose: Some("Pay for the cart".into()),
            owner: None,
            serves: vec![],
            cadence: None,
            stage: None,
            says: vec![],
            targets: Default::default(),
            entry: openlens_featuremap::Entry::default(),
            steps: vec![],
            success: None,
            area: None,
            requires: vec![],
            renamed_from: vec![],
            events: vec![],
            server: vec![],
            paths: vec![],
        };
        let m = Measures {
            use_: fh::Use {
                users: 34,
                prev_users: 30,
                active: 42,
                prev_active: 42,
                share: Some(34.0 / 42.0),
                prev_share: Some(30.0 / 42.0),
                uses: 300,
                success: None,
            },
            errors: fh::Errors {
                sessions: 100,
                with_errors: 33,
                ..fh::Errors::default()
            },
            pages: vec![fh::PageHealth {
                path: "/checkout/address".into(),
                p75: Some(2400.0),
                samples: 50,
                rating: "needs-improvement",
                cause: Some(fh::slow_cause(
                    Some("ttfb"),
                    Some(("server", Some(1300.0))),
                    None,
                )),
                ..fh::PageHealth::default()
            }],
            roles: vec![fh::RoleUse {
                role: "member".into(),
                users: 30,
                active: 34,
                share: Some(30.0 / 34.0),
            }],
            targets: openlens_featuremap::Targets {
                error_free_sessions: Some(0.99),
                ..Default::default()
            },
            ..Measures::default()
        };
        let h = fh::describe("checkout", "Checkout", "production", m);
        let ctx = openlens_engine::FeatureContext::default();
        let filters = Filters::default();
        let render = |tab, health| {
            feature_page(&FeaturePage {
                p: &p,
                feature: &feature,
                ctx: &ctx,
                tab,
                filters: &filters,
                replays: &[],
                versions: &[],
                prev: None,
                next: None,
                paths: None,
                task_time: None,
                feedback: None,
                health,
                searches: None,
                ai: None,
            })
            .into_string()
        };
        let html = render("overview", Some(&h));
        assert!(html.contains("1 target missed"), "{html}");
        let at = |s: &str| {
            html.find(s)
                .unwrap_or_else(|| panic!("{s} missing: {html}"))
        };
        assert!(at("Sessions with errors") < at("Its targets"));
        assert!(at("Its targets") < at("Where people struggle"));
        // #1078: the target with its state, from the map's key.
        assert!(
            html.contains("Sessions without an error: missed, its target is 99%"),
            "{html}"
        );
        assert!(at("Where people struggle") < at("Its pages"));
        assert!(at("Its pages") < at("Who uses it"));
        assert!(at("Who uses it") < at(">Changes<"));
        assert!(html.contains("the server takes 1.3 s"), "{html}");
        // The recordings were not read: said, never an empty clean list.
        assert!(html.contains("Not available right now"), "{html}");
        // The other tabs keep the purpose and read no health.
        let errors = render("errors", None);
        assert!(errors.contains("Pay for the cart") && !errors.contains("1 target missed"));
        // Its parts, at the end, each with the filters asked for (#1364).
        let more = &html[at("id=\"more-h\"")..];
        let more = &more[..more.find("</nav>").unwrap()];
        for part in TABS.iter().filter(|t| **t != "overview") {
            let to = format!("/p/p1/features/checkout?tab={part}&amp;env=production");
            assert!(more.contains(&format!("href=\"{to}\"")), "{part}: {more}");
            let html = render(part, None);
            let back = "href=\"/p/p1/features/checkout?env=production\">‹ Back to Checkout";
            assert!(html.contains(back) && !html.contains("more-h"), "{part}");
        }
        assert!(more.contains("/p/p1/flows?from=checkout&amp;env=production"));
        // Health that could not be read says so.
        assert!(render("overview", None).contains("not available right now"));
    }
}
