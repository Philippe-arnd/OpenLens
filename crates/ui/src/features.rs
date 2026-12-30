//! The feature map page and its health.
//!
//! Moved out of `lib.rs` as is (#307).

use super::*;
use openlens_engine::audience::NOT_ENOUGH_PEOPLE;

/// What the last 7 days say about a feature map (#221), computed by the
/// engine (#509).
pub use openlens_engine::MapLive;

/// Everything the feature map page shows.
pub struct MapView<'a> {
    /// Project.
    pub p: &'a ProjectInfo<'a>,
    /// The YAML shown in the editor.
    pub yaml: &'a str,
    /// The version shown (None for a draft).
    pub version: Option<i64>,
    /// The latest stored version.
    pub latest: Option<i64>,
    /// The parsed map, when valid.
    pub map: Option<&'a openlens_featuremap::FeatureMap>,
    /// Lint errors and warnings.
    pub issues: &'a [openlens_featuremap::Issue],
    /// Live status.
    pub live: &'a MapLive,
    /// Stored versions, newest first.
    pub history: &'a [openlens_meta::MapVersion],
    /// Measured health (30 days), #240.
    pub health: Option<&'a openlens_engine::MapHealth>,
    /// Users per role and per role × feature (30 days), #620.
    pub roles: Option<&'a openlens_engine::RoleMatrix>,
    /// Admins edit.
    pub admin: bool,
    /// When checking a draft: the stored YAML to diff against.
    pub draft: Option<&'a str>,
    /// A notice to show.
    pub notice: Option<&'a str>,
    /// The board of Home, for the most done tasks and what nobody used
    /// (#1317); none when checking a draft.
    pub home: Option<&'a crate::FromHome<Board>>,
}

/// The map's app outcomes (#1077, D-171): each with its measure and the
/// features that serve it, then the features that serve none.
fn app_outcomes(
    pid: &str,
    map: Option<&openlens_featuremap::FeatureMap>,
    g: &openlens_engine::outcomes::Grouped,
) -> Markup {
    let name = |k: &str| {
        map.and_then(|m| m.features.iter().find(|f| f.key == k))
            .map_or_else(|| k.to_owned(), |f| f.name.clone())
    };
    let link = |k: &str| {
        html! { a href={ "/p/" (pid) "/features/" (url_enc(k)) } { (name(k)) } }
    };
    html! {
        section.card.wide aria-labelledby="app-outcomes-h" {
            h2 #app-outcomes-h { (icon("star")) "App outcomes" }
            p.muted.small { "What the app is for, each with the KPI that measures it and the features that move it. Agents write them in the map's " code { "outcomes" } " and each feature's " code { "serves" } "." }
            ul.plain-list {
                @for o in &g.outcomes {
                    li {
                        strong { (o.name) } " " span.muted.small { "measured by " code { (o.measure) } }
                        br;
                        @if o.features.is_empty() {
                            span.small.status.warn { "no feature serves it" }
                        } @else {
                            span.small { "Served by " @for (i, k) in o.features.iter().enumerate() { @if i > 0 { ", " } (link(k)) } }
                        }
                    }
                }
            }
            @if !g.serving_none.is_empty() {
                p.muted.small { "Serve no outcome: " @for (i, k) in g.serving_none.iter().enumerate() { @if i > 0 { ", " } (link(k)) } "." }
            }
        }
    }
}

/// A line diff of two texts: (`' '` same, `'-'` removed, `'+'` added).
/// Plain LCS, so bounded to 3000 lines a side (larger: whole replace).
pub fn line_diff<'a>(old: &'a str, new: &'a str) -> Vec<(char, &'a str)> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    if a.len() > 3000 || b.len() > 3000 {
        return a
            .iter()
            .map(|l| ('-', *l))
            .chain(b.iter().map(|l| ('+', *l)))
            .collect();
    }
    let (n, m) = (a.len(), b.len());
    let mut t = vec![vec![0u16; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            t[i][j] = if a[i] == b[j] {
                t[i + 1][j + 1].saturating_add(1)
            } else {
                t[i + 1][j].max(t[i][j + 1])
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < n && j < m {
        if a[i] == b[j] {
            out.push((' ', a[i]));
            i += 1;
            j += 1;
        } else if t[i + 1][j] >= t[i][j + 1] {
            out.push(('-', a[i]));
            i += 1;
        } else {
            out.push(('+', b[j]));
            j += 1;
        }
    }
    out.extend(a[i..].iter().map(|l| ('-', *l)));
    out.extend(b[j..].iter().map(|l| ('+', *l)));
    out
}

/// A v2 data table card (#551) whose header row is given, so metric
/// headers keep their definitions (`th_num`): an optional head (a title, a
/// link), the table, an optional footer.
pub(crate) fn table_card(
    label: &str,
    head: Markup,
    header: Markup,
    body: Markup,
    foot: Markup,
) -> Markup {
    html! {
        section.card.table-card aria-label=(label) {
            @if !head.0.is_empty() { div.table-head { (head) } }
            div.scroll { table {
                thead { tr { (header) } }
                tbody { (body) }
            } }
            (foot)
        }
    }
}

/// A finding's message, its `backticked` words as code (the engine
/// writes them for agents, in Markdown).
pub(crate) fn ticks(text: &str) -> Markup {
    html! {
        @for (i, part) in text.split('`').enumerate() {
            @if i % 2 == 1 { code { (part) } } @else { (part) }
        }
    }
}

/// The anchor of an area's row in the map health's Areas table, so the
/// feature page's breadcrumb lands on it. Same character rule as
/// [`finding_anchor`].
pub(crate) fn area_anchor(area: &str) -> String {
    let slug: String = area
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    format!("area-{slug}")
}

/// The anchor of a map health finding on the feature map page, so other
/// screens link to the finding itself (#612). Only letters, digits, `-`
/// and `_` are kept from the feature key.
pub(crate) fn finding_anchor(kind: &str, feature: Option<&str>) -> String {
    let key: String = feature
        .unwrap_or("")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    format!("finding-{kind}-{key}")
}

/// The map against real usage (#240, #551): the share of pages and clicks
/// it covers and the count of warnings as a lead card, with no score and
/// no word on them (D-253); the findings as a ranked list in the order
/// given (the warnings first, then the highest impact), each with its
/// suggested change folded (the agent files the ticket and records its
/// link, D-166); then the areas and the adoption ladder as tables.
pub(crate) fn map_health(pid: &str, h: &openlens_engine::MapHealth) -> Markup {
    let listed = h.findings.len();
    html! {
        section.map-health aria-labelledby="health-h" {
            div.focus-grid {
                article.card.lead {
                    div.lead-top {
                        span.tag.tone-info { (h.warnings) (if h.warnings == 1 { " warning" } else { " warnings" }) }
                        span.muted.small { (listed) " findings listed"
                            @if h.findings_left_out > 0 { ", " (h.findings_left_out) " more" }
                        }
                    }
                    div.lead-text {
                        h2 #health-h { "Map health, last 30 days" }
                        p.score { strong { (ranged(h.coverage, h.coverage_range)) } }
                        svg.progress role="img" aria-label={ (pct(h.coverage)) " of pages and clicks covered" } viewBox="0 0 100 6" preserveAspectRatio="none" {
                            rect.track width="100" height="6" {}
                            rect.bar width=(format!("{:.1}", (h.coverage * 100.0).clamp(0.0, 100.0))) height="6" {}
                        }
                        p.evidence { "of " (compact(h.interactions)) " pages and clicks belong to a feature." }
                    }
                    (crate::cost::unavailable_note(&h.unavailable_days))
                    @for x in &h.partial { p.muted.small { (ticks(x)) "." } }
                    @for x in &h.unread { p.muted.small { (x.words()) "." } }
                    div.next {
                        (icon("idea"))
                        div {
                            strong { "How to read it" }
                            p { "A warning means that the map and the usage say two different things. Each finding gives its numbers; you decide which ones matter. Agents read the same report with " code { "openlens-cli features lint --live" } "." }
                        }
                    }
                }
                @if h.findings.is_empty() {
                    div.card.pad.focus-empty {
                        p { strong { "Nothing to report." } " Every feature was used, its success event came and no route overlaps." }
                    }
                } @else {
                    div.card.ranked.findings {
                        ol {
                            @for (i, f) in h.findings.iter().enumerate() {
                                li.row id=[f.feature.as_deref().map(|k| finding_anchor(f.kind, Some(k)))] {
                                    span.rank aria-hidden="true" { (format!("{:02}", i + 1)) }
                                    div {
                                        h3 { span.sr-only { "Finding " (i + 1) ": " } (ticks(&f.message)) }
                                        div.meta {
                                            span class={ "tag tone-" (if f.level == "warning" { "warn" } else { "info" }) } title=(f.level) {
                                                (icon("alert")) span.sr-only { (f.level) ": " } (f.kind.replace('_', " "))
                                            }
                                            span { (f.evidence) }
                                        }
                                        @if let Some(fix) = &f.fix {
                                            details.fix { summary { "Suggested change" } pre.diff { (fix) } }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        @if !h.areas.is_empty() {
            (table_card(
                "Areas",
                html! { h2 { (icon("layers")) "Areas" } },
                html! { th scope="col" { "Area" } (th_num("Features")) (th_num("Uses (30 d)")) (th_num("Users")) },
                html! { @for a in &h.areas {
                    tr id=(area_anchor(&a.area)) { th scope="row" { (a.area) } td.num { (a.features) } td.num { (compact(a.uses)) } td.num { (compact(a.users)) } }
                } },
                html! {},
            ))
        }
        @if !h.ladder.is_empty() {
            (table_card(
                "Adoption ladder",
                html! { h2 { (icon("funnel")) "Adoption ladder" } },
                html! { th scope="col" { "From" } th scope="col" { "Then" } (th_num("Users")) (th_num("Went on")) (th_num("Skipped the first")) },
                html! { @for r in &h.ladder {
                    tr {
                        th scope="row" { code { (r.from) } }
                        td { code { (r.to) } }
                        td.num { (compact(r.from_users)) }
                        td.num { @match r.reached_rate {
                            Some(rate) => { strong { (ranged(rate, r.reached_rate_range)) } }
                            None => { span.muted { "—" } }
                        }  }
                        td.num { (compact(r.skipped)) }
                    }
                } },
                html! { div.pager { span { "From the map's " code { "requires" } ": of the users of a feature, the share who went on to the one that requires it. The last column counts those who used the second without the first in the same 30 days." } } },
            ))
        }
        @if !h.relations.is_empty() { (relations(pid, &h.relations)) }
        @if !h.candidates.is_empty() { (shapes(pid, &h.candidates, h.candidates_left_out)) }
    }
}

/// The splits, merges and step orders to weigh (#1149, D-218): their
/// numbers, and the change folded. Nothing says one should be made.
pub(crate) fn shapes(
    pid: &str,
    list: &[openlens_engine::mapshape::Shape],
    left_out: usize,
) -> Markup {
    let link =
        |k: &str| html! { a href={ "/p/" (pid) "/features/" (url_enc(k)) } { code { (k) } } };
    html! {
        section.card.wide {
            h2.violet { (icon("layers")) "How features are cut" }
            div.table-scroll { table.plain {
                thead { tr { th { "Feature" } th { "What is measured" } (th_num("Share")) (th_num("Sessions")) (th_num("Users")) th { "The change" } } }
                tbody { @for c in list {
                    tr {
                        td { (link(&c.feature)) @if let Some(w) = &c.with { " with " (link(w)) } }
                        td.small {
                            (ticks(&c.measure))
                            @for g in &c.groups {
                                br; span.muted { (pct(g.share)) " (" (compact(g.users)) @if g.users == 1 { " user" } @else { " users" } "): " (g.units.iter().take(3).cloned().collect::<Vec<_>>().join(", ")) }
                            }
                        }
                        td.num {
                            (pct(c.share))
                            @if let Some((low, high)) = c.interval { br; span.muted.small title="Its 95% interval" { (pct(low)) " to " (pct(high)) } }
                        }
                        td.num { (compact(c.sessions)) }
                        td.num { (compact(c.users)) }
                        td { details.fix { summary { (c.kind.replace('_', " ")) } pre.diff { (c.change) } } }
                    }
                } }
            } }
            p.muted.small {
                "Splits, merges and step orders to weigh, from the sessions of the last 30 days. Whether a feature should change is yours to say."
                @if left_out > 0 { " " (left_out) " more are not listed." }
            }
        }
    }
}

/// The relations inferred between features (#283, #483): a wide card.
pub(crate) fn relations(pid: &str, rels: &[openlens_engine::Relation]) -> Markup {
    html! {
        section.card.wide {
            h2.violet { (icon("route")) "Used with" }
            div.table-scroll { table.plain {
                thead { tr { th { "Before" } th { "After" } (th_num("Sessions together")) (th_num("Lift")) (th_num("Comes first")) th { "Success of the second" } } }
                tbody { @for r in rels {
                    tr {
                        td { a href={ "/p/" (pid) "/features/" (url_enc(&r.first)) } { code { (r.first) } } }
                        td { a href={ "/p/" (pid) "/features/" (url_enc(&r.then)) } { code { (r.then) } } }
                        td.num { (compact(r.together)) }
                        td.num { @if let Some(l) = r.lift { (format!("×{l:.1}")) } @else { span.muted title=(NOT_ENOUGH_PEOPLE) { "—" } } }
                        td.num { (pct(r.first_share)) }
                        td.small { @match (r.success_after, r.success_without) {
                            (Some(a), Some(w)) => {
                                (pct(a)) " of " (compact(r.sessions_after)) " after, " (pct(w)) " of " (compact(r.sessions_without)) " without"
                                @if let Some((low, high)) = r.interval {
                                    br; span.muted title="The 95% interval of the difference: when it holds 0, chance alone could make it" { (format!("{:+.0} to {:+.0} points", low * 100.0, high * 100.0)) }
                                } @else if r.lift.is_none() { br; span.muted { (NOT_ENOUGH_PEOPLE) } }
                            },
                            _ => span.muted { "—" },
                        } }
                    }
                } }
            } }
            p.muted.small { "From every session of the last 30 days (with the filters above). Lift: how many times more often the two are used in the same session than chance. Success of the second: the share of the sessions in which it succeeded, after the first and without it, then the 95% interval of the difference." }
        }
    }
}

/// Raw role values the matrix names; the rest are counted.
const GAPS: usize = 12;

/// Who uses what (#620; on the board until #618): every feature of the
/// map against every role, the share of the role's users who used it in
/// the last 30 days. One hue, darker = more; the share is always printed,
/// so colour is never the only cue. Then the raw roles no role matches.
pub(crate) fn role_matrix(
    pid: &str,
    m: &openlens_featuremap::FeatureMap,
    x: &openlens_engine::RoleMatrix,
) -> Markup {
    let roles: Vec<(&str, i64)> = x
        .roles
        .iter()
        .filter_map(|r| Some((r.role.as_deref()?, r.users)))
        .filter(|(_, n)| *n > 0)
        .collect();
    let share_of = |role: &str, feat: &str| {
        x.shares
            .iter()
            .find(|(r, f, _)| r == role && f == feat)
            .map_or(0.0, |c| c.2)
    };
    html! {
        section.card.wide aria-labelledby="who-h" {
            h2 id="who-h" { (icon("users")) "Who uses what" }
            @if roles.is_empty() || m.features.is_empty() {
                p.muted { "No identified user with a role in the last 30 days. Roles come from the role the SDK sends, named by the map's " code { "roles:" } "." }
            } @else {
                div.scroll {
                    table.heat {
                        caption.sr-only { "Share of each role's users who used each feature, last 30 days" }
                        thead { tr { th scope="col" { "Feature" } @for (r, n) in &roles { th.c scope="col" { (r) br; span.muted.small { (compact(*n)) " users" } } } } }
                        tbody { @for f in &m.features {
                            tr {
                                th scope="row" { a href={ "/p/" (pid) "/features/" (url_enc(&f.key)) } { (f.name) } }
                                @for (r, _) in &roles {
                                    @let share = share_of(r, &f.key);
                                    td.c title={ (pct(share)) " of " (r) " users used " (f.name) } {
                                        span class={ "hc p" (crate::board::tenth(share)) } { @if share > 0.0 { (pct(share)) } @else { "—" } }
                                    }
                                }
                            }
                        } }
                    }
                }
                p.muted.small { "Share of each role's users who used the feature, last 30 days, in production. A dash: the role never used it." }
            }
            @if !x.gaps.is_empty() {
                p.small { "Raw roles no role matches, last 30 days, counted apart: "
                    @for (i, (raw, n)) in x.gaps.iter().take(GAPS).enumerate() {
                        @if i > 0 { " · " }
                        code { (raw) } " " (compact(*n)) (if *n == 1 { " user" } else { " users" })
                    }
                    @if x.gaps.len() > GAPS { " and " (x.gaps.len() - GAPS) " more" }
                }
            }
        }
    }
}

/// A difference of two shares with its 95% interval and its p-value:
/// "+3.1 points (−0.4 to +6.6), p = 0.041". Numbers, and no word on them
/// (D-253).
pub(crate) fn difference_words(d: f64, interval: Option<(f64, f64)>, p: Option<f64>) -> String {
    let n = |v: f64| format!("{:+.1}", v * 100.0).replacen('-', "−", 1);
    let mut out = format!("{} points", n(d));
    if let Some((low, high)) = interval {
        out.push_str(&format!(" ({} to {})", n(low), n(high)));
    }
    match p {
        Some(p) if p < 0.001 => out.push_str(", p < 0.001"),
        Some(p) => out.push_str(&format!(", p = {p:.3}")),
        None => {}
    }
    out
}

/// One "vs baseline" cell of the variant readout.
pub(crate) fn versus(against: Option<&openlens_engine::ArmDifference>) -> Markup {
    html! {
        @match against {
            None => span.muted { "—" },
            Some(a) => (difference_words(a.difference, Some(a.interval), a.p)),
        }
    }
}

/// The feature map page (#221).
pub fn feature_map(v: &MapView<'_>) -> Markup {
    let p = v.p;
    let errors = v.issues.iter().filter(|i| i.level == "error").count();
    let warnings = v.issues.iter().filter(|i| i.level == "warning").count();
    let infos = v.issues.len() - errors - warnings;
    let uses = |k: &str| v.live.uses.iter().find(|(f, _, _)| f == k);
    let hits = |e: &str| {
        v.live
            .success_hits
            .iter()
            .find(|(x, _)| x == e)
            .map_or(0, |(_, n)| *n)
    };
    let diff = v.draft.map(|old| line_diff(old, v.yaml));
    let changed = diff
        .as_ref()
        .is_some_and(|d| d.iter().any(|(c, _)| *c != ' '));
    layout(
        "Feature map",
        Some(p),
        html! {
            div.heading {
                div {
                    h1 { "Feature map" }
                    p.muted {
                        @match (v.draft.is_some(), v.version, v.latest) {
                            (true, _, _) => "Checking an edit, not saved yet.",
                            (_, Some(n), Some(l)) if n != l => { "Version " (n) " (latest is " a href={ "/p/" (p.id) "/map" } { (l) } ")." },
                            (_, Some(n), _) => { "Version " (n) ", used by every board." },
                            _ => "None yet: agents push it with openlens-cli features push, or write it below.",
                        }
                    }
                }
                @if v.latest.is_some() {
                    p { a.btn href={ "/p/" (p.id) "/features/map.yaml" (v.version.map(|n| format!("?v={n}")).unwrap_or_default()) } { "YAML" }
                        " " a.btn href={ "/p/" (p.id) "/features/map.json" (v.version.map(|n| format!("?v={n}")).unwrap_or_default()) } { "JSON" } }
                }
            }
            @if let Some(n) = v.notice { (flash(n)) }
            @if !v.issues.is_empty() {
                section.card.wide {
                    h2.coral { (icon("alert")) (errors) (if errors == 1 { " error · " } else { " errors · " }) (warnings) (if warnings == 1 { " warning" } else { " warnings" })
                        @if infos > 0 { " · " (infos) " to look at" } }
                    ul.plain-list { @for i in v.issues {
                        li { span class={ "status " (match i.level { "error" => "bad", "warning" => "warn", _ => "muted" }) } { (i.level) } " " code { (i.path) } " " (i.message) }
                    } }
                }
            }
            @if !v.live.unmapped_roles.is_empty() {
                section.card.wide {
                    h2.sun { (icon("gap")) "Roles sent that no role matches" }
                    p { @for (i, r) in v.live.unmapped_roles.iter().enumerate() { @if i > 0 { ", " } code { (r) } } }
                    p.muted.small { "Add them to a role's " code { "match" } " list, or they count apart on the board." }
                }
            }
            @if !v.live.unmapped_plans.is_empty() {
                section.card.wide {
                    h2.sun { (icon("gap")) "Plans sent that no plan matches" }
                    p { @for (i, r) in v.live.unmapped_plans.iter().enumerate() { @if i > 0 { ", " } code { (r) } } }
                    p.muted.small { "Add them to a plan's " code { "match" } " list, or their moves count as neither upgrades nor downgrades." }
                }
            }
            @if let Some(m) = v.map {
                (table_card(
                    "Features",
                    html! { h2 { (icon("layers")) (m.features.len()) " features · " (m.roles.len()) " roles · churn after " (m.churn_days()) " days" } },
                    html! { th scope="col" { "Feature" } th scope="col" { "Entry" } th scope="col" { "Success" } (th_num("Uses (7 d)")) (th_num("Users")) th scope="col" { "Status" } },
                    html! { @for f in &m.features {
                        @let u = uses(&f.key);
                        @let h = f.success.as_deref().map(hits);
                        tr {
                            th scope="row" { strong { a href={ "/p/" (v.p.id) "/features/" (url_enc(&f.key)) } { (f.name) } } br; code.small { (f.key) } @if let Some(o) = &f.owner { br; span.muted.small { (o) } } }
                            td.path {
                                @for r in &f.entry.routes { (r) " " }
                                @for s in &f.entry.selectors { (s) " " }
                                @for c in &f.entry.calls { (c) " " }
                            }
                            td.small { @match &f.success { Some(s) => { code { (s) } " · " (compact(h.unwrap_or(0))) } , None => span.muted { "—" } } }
                            td.num { (compact(u.map_or(0, |x| x.1))) }
                            td.num { (compact(u.map_or(0, |x| x.2))) }
                            td { @if u.is_none() { span.tag.tone-bad { (icon("ban")) "not seen" } }
                                 @else if h == Some(0) { span.tag.tone-warn { (icon("alert")) "no success" } }
                                 @else { span.tag.tone-good { (icon("task")) "live" } } }
                        }
                    } },
                    html! {
                        @if !m.roles.is_empty() {
                            div.pager { span { "Roles: " @for (i, r) in m.roles.iter().enumerate() { @if i > 0 { " · " } strong { (r.key) } " ← " (r.matches.join(", ")) } } }
                        }
                    },
                ))
            }
            @if let Some(h) = v.home.filter(|_| v.map.is_some()) {
                (crate::board::moved::features(p.id, &Filters::default(), h))
            }
            @if let Some(g) = v.map.and_then(openlens_engine::outcomes::grouped) { (app_outcomes(p.id, v.map, &g)) }
            @if let (Some(m), Some(x)) = (v.map, v.roles) { (role_matrix(p.id, m, x)) }
            @if let Some(h) = v.health { (map_health(p.id, h)) }
            @if let Some(d) = &diff {
                section.card.wide {
                    h2.sky { (icon("route")) "Changes against the stored map" }
                    @if !changed { p.muted { "No change." } }
                    @else {
                        pre.diff { @for (c, l) in d {
                            @match c { '+' => { ins { "+ " (l) } }, '-' => { del { "- " (l) } }, _ => { span { "  " (l) } } }
                            "\n"
                        } }
                    }
                }
            }
            @if v.admin {
                section.card.wide {
                    h2.mint { (icon("code")) "Edit" }
                    form.sqlbox method="post" action={ "/p/" (p.id) "/map" } {
                        label for="map-yaml" { "openlens.features.yaml" }
                        textarea #map-yaml name="yaml" rows="18" spellcheck="false" { (v.yaml) }
                        label for="map-message" { "Why (kept with the version)" }
                        input #map-message type="text" name="message" maxlength="500" placeholder="e.g. split export into PDF and CSV";
                        div.actions {
                            button.soft type="submit" name="action" value="check" { "Check and show changes" }
                            button type="submit" name="action" value="save" { "Save as a new version" }
                        }
                    }
                    p.muted.small { "Saving a map with errors is refused; warnings are kept. The app's own file stays the source of truth: copy a change back there, or agents will push theirs over it." }
                }
            }
            @if !v.history.is_empty() {
                section.card.wide {
                    h2 { (icon("clock")) "History" }
                    ul.plain-list.small { @for h in v.history {
                        li { a href={ "/p/" (p.id) "/map?v=" (h.version) } { "Version " (h.version) } " · " (h.created_at.get(..16).unwrap_or(&h.created_at).replace('T', " ")) " UTC · " (h.bytes) " bytes"
                            @if let Some(a) = &h.author { " · " (a) }
                            @if Some(h.version) == v.latest { " · " span.status.good { "current" } }
                            @if let Some(m) = &h.message { br; span.muted { (m) } } }
                    } }
                }
            }
        },
    )
}

#[cfg(test)]
mod tests;
