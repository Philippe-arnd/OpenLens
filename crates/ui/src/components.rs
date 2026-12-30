//! Shared page parts: the context bar, tiles, sparklines, meters, the empty state.
//!
//! Moved out of `lib.rs` as is (#307).

use super::*;
pub(crate) use crate::page_parts::{Edit, more_menu, page_header, summary_card};

/// Which part of the context bar a form sets (#542): its own field is
/// left out of the hidden ones the form carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ctx {
    /// The board's window (`since`, `from`, `to`).
    Period,
    /// `env`.
    Env,
    /// `role`.
    Role,
    /// `release`.
    Release,
    /// `internal` (the team toggle).
    Team,
}

/// A page's own path and query (`/breakdown?by=role`): a GET form drops
/// the query of its action, so the pairs ride along as hidden fields. The
/// pages put fixed, plain values there.
fn split_action(action: &str) -> (&str, Vec<(&str, &str)>) {
    match action.split_once('?') {
        Some((path, q)) => (
            path,
            q.split('&')
                .filter(|kv| !kv.is_empty())
                .map(|kv| kv.split_once('=').unwrap_or((kv, "")))
                .collect(),
        ),
        None => (action, Vec::new()),
    }
}

/// The page's query and every current filter but `own`, as the
/// `(name, value)` pairs of the URL (D-060: the window too), so applying
/// one chip keeps the others.
pub(crate) fn kept_filters(f: &Filters, own: Ctx, page: &[(&str, &str)]) -> Vec<(String, String)> {
    use openlens_engine::Window;
    let mut v: Vec<(String, String)> = page
        .iter()
        .map(|&(k, val)| (k.to_owned(), val.to_owned()))
        .collect();
    if own != Ctx::Env {
        v.push(("env".into(), f.environment.clone()));
    }
    if let Some(r) = f.role.as_ref().filter(|_| own != Ctx::Role) {
        v.push(("role".into(), r.clone()));
    }
    if let Some(r) = f.release.as_ref().filter(|_| own != Ctx::Release) {
        v.push(("release".into(), r.clone()));
    }
    if f.internal && own != Ctx::Team {
        v.push(("internal".into(), "1".into()));
    }
    if own != Ctx::Period {
        match &f.window {
            Window::Since { release } => v.push(("since".into(), release.clone())),
            Window::Range { from, to } => {
                v.push(("from".into(), from.to_string()));
                v.push(("to".into(), to.to_string()));
            }
            w => {
                if let Some(name) = w.in_query() {
                    v.push(("window".into(), name.into()));
                }
            }
        }
    }
    v
}

fn hidden_fields(pairs: &[(String, String)]) -> Markup {
    html! { @for (k, v) in pairs { input type="hidden" name=(k) value=(v); } }
}

/// One chip and its popover form (#542). The ids pair them for the anchor
/// positioning in CSS (`#ctx-env-btn` anchors `#ctx-env`).
fn chip_pop(
    id: &str,
    title: &str,
    label: Markup,
    action: &str,
    body: Markup,
    keep: &[(String, String)],
    foot: &str,
) -> Markup {
    html! {
        button.chip type="button" id={ "ctx-" (id) "-btn" } popovertarget={ "ctx-" (id) } aria-haspopup="dialog" {
            span.sr-only { (title) ": " } (label) span.chev aria-hidden="true" { "▾" }
        }
        div.pop popover="auto" id={ "ctx-" (id) } {
            form method="get" action=(action) aria-label=(title) data-autosubmit {
                h3 { (title) }
                (body)
                (hidden_fields(keep))
                div.pop-foot { span { (foot) } button.primary.sm type="submit" { "Apply" } }
            }
        }
    }
}

/// `known`, and the value in use when it is not among them: the board
/// knows the roles of its period and its newest releases only. Without it
/// a field would fall back on its first value, and Apply would drop the
/// filter without a word.
fn with_current<'a>(
    known: impl Iterator<Item = &'a str>,
    current: Option<&'a str>,
) -> Vec<&'a str> {
    let mut all: Vec<&str> = known.collect();
    let missing = current.filter(|c| !all.contains(c));
    all.extend(missing);
    all
}

/// The options of a filter's `select`, the value in use selected.
fn filter_options<'a>(known: impl Iterator<Item = &'a str>, current: Option<&'a str>) -> Markup {
    html! {
        @for v in with_current(known, current) {
            option value=(v) selected[current == Some(v)] { (v) }
        }
    }
}

fn role_options(b: &Board, f: &Filters) -> Markup {
    filter_options(
        b.roles.iter().filter_map(|r| r.role.as_deref()),
        f.role.as_deref(),
    )
}

fn release_options(b: &Board, f: &Filters) -> Markup {
    filter_options(
        b.newest_releases.iter().map(|r| r.release.as_str()),
        f.release.as_deref(),
    )
}

/// The context bar (#542): one chip per filter (the period on the board,
/// the environment, the role, the release) whose label is the current
/// value and whose popover form applies it with the others kept, and the
/// team toggle as a link. `action` is the page's path after `/p/{project}`,
/// with its own query if it has one. Nothing on a share link.
pub(crate) fn context_bar(
    project: &str,
    b: &Board,
    f: &Filters,
    action: &str,
    with_period: bool,
) -> Markup {
    let (path, page) = split_action(action);
    context_bar_kept(project, b, f, path, &page, with_period)
}

/// [`context_bar`] for a page whose own filters are free text (Events,
/// #589): `page` holds them as raw `(name, value)` pairs, carried by every
/// chip's form and by the team link, so applying a chip keeps them.
pub(crate) fn context_bar_kept(
    project: &str,
    b: &Board,
    f: &Filters,
    path: &str,
    page: &[(&str, &str)],
    with_period: bool,
) -> Markup {
    if shared() {
        return html! {};
    }
    let mut envs = b.environments.clone();
    if !envs.iter().any(|e| e == "production") {
        envs.insert(0, "production".into());
    }
    // The environment in use too, or Apply would leave it (`with_current`).
    if !envs.contains(&f.environment) {
        envs.push(f.environment.clone());
    }
    let to = format!("/p/{project}{path}");
    let mut team = kept_filters(f, Ctx::Team, page);
    if !f.internal {
        team.push(("internal".into(), "1".into()));
    }
    let team_href = format!(
        "{to}?{}",
        team.iter()
            .map(|(k, v)| format!("{}={}", url_enc(k), url_enc(v)))
            .collect::<Vec<_>>()
            .join("&")
    );
    let role = f.role.as_deref().unwrap_or("All roles");
    let release = f.release.as_deref().unwrap_or("All releases");
    html! {
        div.context role="group" aria-label="Filters" {
            @if with_period { (period_chip(&to, b, f, page)) }
            (chip_pop("env", "Environment", html! { (icon("globe")) (f.environment) }, &to, html! {
                label.field { "Environment"
                    select name="env" {
                        @for e in &envs {
                            option value=(e) selected[*e == f.environment] {
                                (e)
                                @if e == "unknown" && b.unclassified_hosts > 0 { " (" (b.unclassified_hosts) " host" @if b.unclassified_hosts > 1 { "s" } " to classify)" }
                            }
                        }
                    }
                }
                // `unknown` is not an environment to pick like the others
                // (#802): it leads to the classification of its hosts.
                @if b.unclassified_hosts > 0 && envs.iter().any(|e| e == "unknown") {
                    p.small { a href={ "/p/" (project) "/settings/environments#environments" } { "Classify the " (b.unclassified_hosts) " host" @if b.unclassified_hosts > 1 { "s" } " stored as unknown" } }
                }
            }, &kept_filters(f, Ctx::Env, page), ""))
            (chip_pop("role", "Role", html! { (role) }, &to, html! {
                label.field { "Role"
                    select name="role" {
                        option value="" { "All roles" }
                        (role_options(b, f))
                    }
                }
            }, &kept_filters(f, Ctx::Role, page), ""))
            (chip_pop("release", "Release", html! { (icon("release")) (release) }, &to, html! {
                label.field { "Release"
                    select name="release" {
                        option value="" { "All releases" }
                        (release_options(b, f))
                    }
                }
            }, &kept_filters(f, Ctx::Release, page), ""))
            a.chip.is-off[!f.internal] href=(team_href)
                title=(if f.internal { "The team's own users are counted: leave them out" } else { "The team's own users are left out: count them" }) {
                (if f.internal { "Team included" } else { "Team excluded" })
            }
        }
        (filter_sheet(&to, b, f, &envs, page, with_period))
    }
}

/// The period chip (#513, D-060, #542): the last 28 days (D-373), since a
/// release of the environment, as a segmented control, or a date range,
/// in a GET form so the URL can be shared.
fn period_chip(to: &str, b: &Board, f: &Filters, page: &[(&str, &str)]) -> Markup {
    use openlens_engine::Window;
    let days = |d: i64| {
        if d == 1 {
            "1 day".to_owned()
        } else {
            format!("{d} days")
        }
    };
    let (label, length) = match (&f.window, &b.window) {
        (Window::Range { from, to }, w) => {
            (format!("{from} – {to}"), w.as_ref().map(|w| days(w.days)))
        }
        (_, Some(w)) => match &w.release {
            Some(r) => (format!("Since {r}"), Some(days(w.days))),
            None => (w.label.clone(), None),
        },
        (Window::Since { release }, None) => (format!("Since {release}"), None),
        (Window::Whole { days }, None) => (format!("Last {days} days"), None),
        _ => ("Last 7 days".to_owned(), None),
    };
    let foot = b
        .window
        .as_ref()
        .filter(|w| w.previous.is_some())
        .map(|w| format!("Compared with the {} before", days(w.days)))
        .unwrap_or_default();
    chip_pop(
        "period",
        "Period",
        html! { (label) @if let Some(l) = &length { " " span { "· " (l) } } },
        to,
        period_fields(b, f, true),
        &kept_filters(f, Ctx::Period, page),
        &foot,
    )
}

/// The period's fields: since a release, as a segmented control, or a date
/// range. With `hint`, the date format hint the date fields point at; the
/// phone sheet (#801) points at the chip's, so the id stays unique.
fn period_fields(b: &Board, f: &Filters, hint: bool) -> Markup {
    use openlens_engine::Window;
    // The environment's releases (`releases.list`), or the board's latest
    // ones when the window was not resolved (a board filtered on a release).
    let known: Vec<&str> = match b.window.as_ref().filter(|w| !w.releases.is_empty()) {
        Some(w) => w.releases.iter().map(String::as_str).collect(),
        None => b
            .newest_releases
            .iter()
            .map(|r| r.release.as_str())
            .collect(),
    };
    let (since, from, to_day) = match &f.window {
        Window::Since { release } => (Some(release.as_str()), None, None),
        Window::Range { from, to } => (None, Some(from.to_string()), Some(to.to_string())),
        _ => (None, None, None),
    };
    let releases = with_current(known.into_iter(), since);
    html! {
        fieldset.seg {
            legend.sr-only { "Period" }
            label { input type="radio" name="since" value="" checked[since.is_none()]; "Last 28 days" }
            @for r in &releases {
                label { input type="radio" name="since" value=(r) checked[since == Some(*r)]; "Since " (r) }
            }
        }
        h3 { "Or a range" }
        div.range {
            // The browser shows a date field in its own locale; the hint
            // gives the format the rest of the UI prints (#557).
            label.field { "From" input type="date" name="from" value=[from] aria-describedby="period-date-format"; }
            label.field { "To" input type="date" name="to" value=[to_day] aria-describedby="period-date-format"; }
        }
        @if hint {
            p.muted.small #period-date-format { "Dates as YYYY-MM-DD" }
        } @else {
            p.muted.small { "Dates as YYYY-MM-DD" }
        }
        p.muted.small { "Filled dates win over the release. At most 400 days; an empty end is today." }
    }
}

/// The filters on a phone (#801): the chips do not fit one line, so the
/// bar shows the active environment and one "Filters" button (with how
/// many differ from the defaults) opening a bottom sheet: every filter in
/// one GET form, stacked, each a real `select`, and one Apply. A native
/// popover, no script. Hidden on wider screens, where the chips show.
fn filter_sheet(
    to: &str,
    b: &Board,
    f: &Filters,
    envs: &[String],
    page: &[(&str, &str)],
    with_period: bool,
) -> Markup {
    use openlens_engine::Window;
    let windowed = with_period && matches!(f.window, Window::Since { .. } | Window::Range { .. });
    let changed = [
        f.environment != "production",
        f.role.is_some(),
        f.release.is_some(),
        f.internal,
        windowed,
    ]
    .iter()
    .filter(|c| **c)
    .count();
    // The page's own query, and the window off the board (it rides along;
    // `kept_filters` leaves it out only for the period chip itself).
    let mut keep: Vec<(String, String)> = page
        .iter()
        .map(|&(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    if !with_period {
        keep.extend(
            kept_filters(f, Ctx::Env, &[])
                .into_iter()
                .filter(|(k, _)| ["since", "from", "to", "window"].contains(&k.as_str())),
        );
    }
    html! {
        span.env-badge title="Environment" { span.sr-only { "Environment: " } (f.environment) }
        button.filters-btn type="button" popovertarget="ctx-sheet" aria-haspopup="dialog" {
            (icon("funnel")) "Filters" @if changed > 0 { " · " (changed) }
        }
        div.sheet #ctx-sheet popover role="dialog" aria-labelledby="ctx-sheet-title" {
            form method="get" action=(to) aria-label="Filters" {
                h3 #ctx-sheet-title { "Filters" }
                @if with_period {
                    h3 { "Period" }
                    (period_fields(b, f, false))
                }
                label.field { "Environment"
                    select name="env" {
                        @for e in envs { option value=(e) selected[*e == f.environment] { (e) } }
                    }
                }
                label.field { "Role"
                    select name="role" {
                        option value="" { "All roles" }
                        (role_options(b, f))
                    }
                }
                label.field { "Release"
                    select name="release" {
                        option value="" { "All releases" }
                        (release_options(b, f))
                    }
                }
                label.field { "Team"
                    select name="internal" {
                        option value="" selected[!f.internal] { "Team excluded" }
                        option value="1" selected[f.internal] { "Team included" }
                    }
                }
                (hidden_fields(&keep))
                div.pop-foot {
                    button.ghost.sm type="button" popovertarget="ctx-sheet" popovertargetaction="hide" { "Cancel" }
                    button.primary.sm type="submit" { "Apply" }
                }
            }
        }
    }
}

pub(crate) fn tile(accent: &str, glyph: &str, label: &str, value: &str, hint: &str) -> Markup {
    html! {
        div class={ "tile " (accent) } {
            div.label { span.chip-icon { (icon(glyph)) } (label) (crate::glossary::info(label)) }
            div.value { (value) }
            div.hint { (hint) }
        }
    }
}

/// The message after a post ("Saved.", "Invitation sent."): an inline
/// banner, which `toast.js` turns into a toast (#1028 B4). Only for good
/// news: an error stays inline, next to what failed, never a toast.
pub(crate) fn flash(text: &str) -> Markup {
    html! { p.notice.flash role="status" { (text) } }
}

/// An empty list (#1028 B4): one icon in a tinted square, one sentence,
/// and at most one action, a link given as `(label, href)`.
pub(crate) fn empty_state(glyph: &str, text: &str, cta: Option<(&str, &str)>) -> Markup {
    html! {
        div.card.empty-state {
            span.chip-icon { (icon(glyph)) }
            p { (text) }
            @if let Some((label, href)) = cta { a.btn href=(href) { (label) } }
        }
    }
}

/// One step of a project's setup (#403).
#[derive(Debug, Clone)]
pub struct SetupStep {
    /// What to do.
    pub label: &'static str,
    /// It is done.
    pub done: bool,
    /// It counts towards "Set up" (the others are shown, not required).
    pub required: bool,
    /// Where it is fixed.
    pub href: String,
    /// Where it stands, in a few words ("Connected · 3 min ago", #777).
    pub detail: Option<String>,
    /// Who does it, for a project's steps (#799).
    pub by: Option<openlens_engine::commands::setup::By>,
}

/// Where a board card or tile leads (#409): the page, with the board's
/// filters (environment, role, release, the team toggle) carried along.
pub(crate) fn detail_url(project: &str, path: &str, f: &Filters) -> String {
    let mut q = vec![format!("env={}", url_enc(&f.environment))];
    if let Some(r) = &f.role {
        q.push(format!("role={}", url_enc(r)));
    }
    if let Some(r) = &f.release {
        q.push(format!("release={}", url_enc(r)));
    }
    if f.internal {
        q.push("internal=1".to_owned());
    }
    let sep = if path.contains('?') { '&' } else { '?' };
    format!("/p/{project}{path}{sep}{}", q.join("&"))
}

/// A row's own link inside a linked card (#409): its page, filters kept;
/// plain text on a share link. Inner links sit above the card's stretched
/// link (CSS), so both work.
pub(crate) fn row_link(href: &str, label: &str) -> Markup {
    html! { @if crate::shared() { (label) } @else { a href=(href) { (label) } } }
}

/// A feature name that opens its page (#411), when it is in the map.
pub(crate) fn feature_link(
    project: &str,
    key: &str,
    name: &str,
    declared: bool,
    f: &Filters,
) -> Markup {
    if declared {
        row_link(
            &detail_url(project, &format!("/features/{}", url_enc(key)), f),
            name,
        )
    } else {
        html! { (name) }
    }
}

/// A card title that opens its detail (#409): the link stretches over the
/// whole card (CSS `.stretch::after`), one tab stop per card. Plain text
/// on a share link, whose detail pages need a login.
pub(crate) fn to(href: &str, label: &str) -> Markup {
    html! {
        @if crate::shared() { (label) } @else {
            a.stretch href=(href) { (label) span.details aria-hidden="true" { "Details →" } }
        }
    }
}

/// [`tile`] that opens its detail page (#409).
pub(crate) fn tile_to(
    href: &str,
    accent: &str,
    glyph: &str,
    label: &str,
    value: &str,
    hint: &str,
) -> Markup {
    html! {
        div class={ "tile " (accent) } {
            div.label { span.chip-icon { (icon(glyph)) } (to(href, label)) (crate::glossary::info(label)) }
            div.value { (value) }
            div.hint { (hint) }
        }
    }
}

/// A row of tabs (#402, reused by the feature pages #411): plain links,
/// the current one with `aria-current="page"`, so they work with the
/// keyboard and without script, and wrap on narrow screens.
/// `items` are (href, label, current).
pub(crate) fn tabs(aria_label: &str, items: &[(String, &str, bool)]) -> Markup {
    html! {
        nav.section-tabs aria-label=(aria_label) {
            @for (href, label, current) in items {
                a href=(href) aria-current=[current.then_some("page")] { (label) }
            }
        }
    }
}

/// Every IANA time zone as a `select` grouped by region (#403, #799),
/// `current` selected. `empty`: the label of a first "not set" option
/// (value `""`), for an optional zone. A current value that is not a
/// known zone stays first and selected, so saving the form as rendered
/// never changes it silently. Each option reads as the place (`Paris`
/// under *Europe*), so typing its first letters finds it. `id` ties it
/// to its error after a failed form (#683): the message, `aria-invalid`,
/// `aria-describedby`.
pub(crate) fn zone_field(
    name: &str,
    id: &str,
    current: &str,
    empty: Option<&str>,
    er: &crate::FormErrors,
) -> Markup {
    let zones = || chrono_tz::TZ_VARIANTS.iter().map(|z| z.name());
    let region = |z: &'static str| z.split_once('/').map(|(r, _)| r);
    let mut regions: Vec<&str> = zones().filter_map(region).collect();
    regions.sort_unstable();
    regions.dedup();
    let known = zones().any(|z| z == current);
    let id = (!id.is_empty()).then_some(id);
    html! {
        @if let Some(id) = id { (er.message(id)) }
        select id=[id] name=(name) aria-invalid=[id.and_then(|i| er.invalid(i))] aria-describedby=[id.and_then(|i| er.described_by(i))] {
            @if let Some(e) = empty { option value="" selected[current.is_empty()] { (e) } }
            @if !current.is_empty() && !known { option value=(current) selected { (current) } }
            option value="UTC" selected[current == "UTC"] { "UTC" }
            @for r in &regions {
                optgroup label=(r) {
                    @for z in zones().filter(|z| region(z) == Some(*r)) {
                        option value=(z) selected[z == current] {
                            (z.split_once('/').map_or(z, |(_, place)| place).replace('_', " "))
                        }
                    }
                }
            }
            optgroup label="Other" {
                @for z in zones().filter(|z| !z.contains('/') && *z != "UTC") {
                    option value=(z) selected[z == current] { (z) }
                }
            }
        }
    }
}

/// An hour picker (`""` = not set), for quiet hours (#403).
pub(crate) fn hour_select(name: &str, value: Option<u8>) -> Markup {
    html! {
        select name=(name) {
            option value="" selected[value.is_none()] { "—" }
            @for h in 0u8..24 {
                option value=(h) selected[value == Some(h)] { (format!("{h:02}:00")) }
            }
        }
    }
}

/// What a timeline entry is about (#1380).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum What {
    /// A release first seen.
    Release,
    /// A release that an older one replaced.
    Rollback,
    /// A feature flag.
    Flag,
    /// A survey.
    Survey,
    /// A version of the feature map.
    Map,
    /// A goal.
    Goal,
    /// An incident.
    Alert,
    /// A note somebody wrote.
    #[default]
    Note,
}

impl What {
    /// Its name in the API.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Release => "release",
            Self::Rollback => "rollback",
            Self::Flag => "flag",
            Self::Survey => "survey",
            Self::Map => "map",
            Self::Goal => "goal",
            Self::Alert => "alert",
            Self::Note => "note",
        }
    }
}

/// One entry of the timeline of changes (#267).
#[derive(Debug, Clone, Default)]
pub struct Mark {
    /// Day (YYYY-MM-DD).
    pub day: String,
    /// `release`, `change`, `alert` or `note`.
    pub kind: String,
    /// What happened.
    pub text: String,
    /// Note id (notes only).
    pub id: Option<i64>,
    /// Who (changes and notes).
    pub by: Option<String>,
    /// The note author's id (to allow deleting).
    pub author_id: Option<String>,
    /// What it is about.
    pub what: What,
    /// How many of the same it stands for, when more than one.
    pub count: Option<usize>,
    /// The day it ended (`YYYY-MM-DD`), for an alert that is over.
    pub ends: Option<String>,
    /// An alert that is not over.
    pub open: bool,
    /// The page of what it is about.
    pub link: Option<String>,
    /// The rule of an alert.
    pub rule: Option<String>,
}

/// A series of counts of users as bars; `label` says what it counts and
/// over what time, for a reader who does not see it.
pub(crate) fn sparkline(series: &[(String, i64)], label: &str) -> Markup {
    let max = series.iter().map(|(_, n)| *n).max().unwrap_or(0).max(1) as f64;
    let n = series.len().max(1) as f64;
    let w = 280.0;
    let h = 56.0;
    let gap = 2.0;
    let bw = (w - gap * (n - 1.0)) / n;
    html! {
        svg.spark viewBox={ "0 0 " (w) " " (h) } role="img" aria-label=(label) preserveAspectRatio="none" {
            @for (i, (date, v)) in series.iter().enumerate() {
                @let bh = ((*v as f64) / max * (h - 4.0)).max(2.0);
                @let last = i + 1 == series.len();
                rect class=(if last { "bar now" } else { "bar" })
                    x=(i as f64 * (bw + gap)) y=(h - bh) width=(bw) height=(bh) rx="2" {
                    title { (date) ": " (compact(*v)) " users" }
                }
            }
        }
    }
}

pub(crate) fn status(rating: &str) -> Markup {
    let (cls, glyph, text) = match rating {
        "good" => ("good", "task", "good"),
        "needs-improvement" => ("warn", "alert", "needs work"),
        "poor" => ("bad", "ban", "poor"),
        _ => ("muted", "alert", "unknown"),
    };
    html! { span class={ "status " (cls) } { (self::icon(glyph)) (text) } }
}

/// A horizontal meter filled to `frac` (0..1). Drawn as SVG so the length
/// is an attribute, not an inline style: the dashboard CSP forbids those.
pub(crate) fn meter(frac: f64) -> Markup {
    let w = format!("{:.1}%", (frac.clamp(0.0, 1.0) * 100.0).max(1.5));
    html! {
        svg.fill aria-hidden="true" focusable="false" { rect width=(w) height="6" rx="3" {} }
    }
}

/// Empty state: no events yet. Shows exactly what the agent (or a human) must add.
pub(crate) fn empty(p: &ProjectInfo<'_>, host: &str) -> Markup {
    let tag = format!(
        r#"<script src="{host}/c.js" data-key="{}" defer></script>"#,
        p.key
    );
    let ask = format!(
        "Connect this app to OpenLens. Follow {host}/agents.md — project key {}.",
        p.key
    );
    html! {
        section.empty {
            div.blob aria-hidden="true" {}
            h1 { "Your board is warming up" }
            p { "No events yet for " strong { (p.name) } ". Nothing to configure here: your coding agent wires the app, drafts the feature map and backfills history." }
            h2 { "Ask your agent" }
            pre.copy { (ask) }
            h2 { "Or add one tag yourself" }
            pre.copy { (tag) }
            p.muted { "Then call " code { "openlens.identify(user.id, { role })" } " once the user is known. This page fills in as soon as the first events land." }
        }
    }
}

/// An add or create form behind a quiet button (v3 B2, #1028): what
/// [`action_dialog`] needs besides the form's fields.
pub struct ActionDialog<'a> {
    /// The dialog's element id; its heading is `<id>-h`.
    pub id: &'a str,
    /// The button's icon ([`crate::icon`] name).
    pub icon: &'a str,
    /// The button's label, also the dialog's heading ("Invite someone").
    pub label: &'a str,
    /// Where the form posts: the route it always posted to.
    pub action: &'a str,
    /// The submit button's label.
    pub submit: &'a str,
    /// The line beside the submit button (may be empty).
    pub note: Markup,
    /// The form just failed: render the dialog open, in the page.
    pub open: bool,
}

/// A quiet button opening a dialog that holds a `POST` form (v3 B2,
/// #1028): `fields` go inside the form, followed by the submit button and
/// a Cancel. No script needed: the button opens the native popover, Cancel
/// and Escape close it ([`crate::dialog_script`] only manages the focus).
///
/// After a failed post (`open`), the server cannot open a popover (that
/// takes script), so the dialog is rendered with the `open` attribute: the
/// browser shows it in the page's flow as a non-modal dialog (the
/// stylesheet lays it out as a panel), with its errors and the values
/// typed, readable and focusable like the rest of the page, and its error
/// summary takes the focus. Its Cancel is then a `method=dialog` submit,
/// which closes an open `<dialog>` without script; once closed, the button
/// opens it again as a popover.
pub(crate) fn action_dialog(d: &ActionDialog<'_>, fields: Markup) -> Markup {
    html! {
        div.action-row { button.btn type="button" popovertarget=(d.id) { (icon(d.icon)) (d.label) } }
        (dialog_box(d, fields, html! {}))
    }
}

/// The dialog of an [`action_dialog`] without its button: `more` goes in
/// its foot after the submit button (another submit of the same form,
/// such as *Test*).
pub(crate) fn dialog_box(d: &ActionDialog<'_>, fields: Markup, more: Markup) -> Markup {
    dialog_with(d, "btn primary", fields, more)
}

/// The dialog of an action that cannot be undone, without the button that
/// opens it: what is lost comes first (`lost`, a whole sentence), and the
/// main button is red.
#[must_use]
pub fn danger_dialog(d: &ActionDialog<'_>, lost: &str, fields: Markup) -> Markup {
    let fields = html! { p { (lost) } (fields) };
    dialog_with(d, "btn danger-solid", fields, html! {})
}

/// A dialog whose main button has the classes `main`. Its cross, like its
/// Cancel, closes it without a script.
fn dialog_with(d: &ActionDialog<'_>, main: &str, fields: Markup, more: Markup) -> Markup {
    let heading = format!("{}-h", d.id);
    html! {
        dialog.action-dialog id=(d.id) popover open[d.open] aria-labelledby=(heading) {
            h2 id=(heading) { (icon(d.icon)) (d.label) }
            @if d.open {
                form.dialog-x method="dialog" {
                    button.btn.ghost type="submit" formmethod="dialog" aria-label="Close" { (icon("close")) }
                }
            } @else {
                div.dialog-x {
                    button.btn.ghost type="button" popovertarget=(d.id) popovertargetaction="hide" aria-label="Close" { (icon("close")) }
                }
            }
            form method="post" action=(d.action) {
                (fields)
                div.form-foot {
                    button class=(main) type="submit" { (d.submit) }
                    (more)
                    @if d.open {
                        button.btn.ghost type="submit" formmethod="dialog" formnovalidate { "Cancel" }
                    } @else {
                        button.btn.ghost type="button" popovertarget=(d.id) popovertargetaction="hide" { "Cancel" }
                    }
                    @if !d.note.0.is_empty() { p { (d.note) } }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "components_tests.rs"]
pub(crate) mod tests;
