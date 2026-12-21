//! Shared page parts: the context bar, tiles, sparklines, meters, the empty state.
//!
//! Moved out of `lib.rs` as is (#307).

use super::*;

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
            Window::Fixed | Window::Rolling => {}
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
                        @for r in b.roles.iter().filter_map(|r| r.role.as_deref()) {
                            option value=(r) selected[f.role.as_deref() == Some(r)] { (r) }
                        }
                    }
                }
            }, &kept_filters(f, Ctx::Role, page), ""))
            (chip_pop("release", "Release", html! { (icon("release")) (release) }, &to, html! {
                label.field { "Release"
                    select name="release" {
                        option value="" { "All releases" }
                        @for r in &b.releases {
                            option value=(r.release) selected[f.release.as_deref() == Some(r.release.as_str())] { (r.release) }
                        }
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

/// The period chip (#513, D-060, #542): the last 7 days (D-161), since a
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
        _ => ("Last 7 days".to_owned(), None),
    };
    let foot = b
        .window
        .as_ref()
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
    let releases: Vec<&str> = match b.window.as_ref().filter(|w| !w.releases.is_empty()) {
        Some(w) => w.releases.iter().map(String::as_str).collect(),
        None => b.releases.iter().map(|r| r.release.as_str()).collect(),
    };
    let (since, from, to_day) = match &f.window {
        Window::Since { release } => (Some(release.as_str()), None, None),
        Window::Range { from, to } => (None, Some(from.to_string()), Some(to.to_string())),
        Window::Fixed | Window::Rolling => (None, None, None),
    };
    html! {
        fieldset.seg {
            legend.sr-only { "Period" }
            label { input type="radio" name="since" value="" checked[since.is_none()]; "Last 7 days" }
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
                .filter(|(k, _)| ["since", "from", "to"].contains(&k.as_str())),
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
                        @for r in b.roles.iter().filter_map(|r| r.role.as_deref()) {
                            option value=(r) selected[f.role.as_deref() == Some(r)] { (r) }
                        }
                    }
                }
                label.field { "Release"
                    select name="release" {
                        option value="" { "All releases" }
                        @for r in &b.releases {
                            option value=(r.release) selected[f.release.as_deref() == Some(r.release.as_str())] { (r.release) }
                        }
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

/// One entry of the timeline of changes (#267).
#[derive(Debug, Clone)]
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
}

pub(crate) fn sparkline(series: &[(String, i64)]) -> Markup {
    let max = series.iter().map(|(_, n)| *n).max().unwrap_or(0).max(1) as f64;
    let n = series.len().max(1) as f64;
    let w = 280.0;
    let h = 56.0;
    let gap = 2.0;
    let bw = (w - gap * (n - 1.0)) / n;
    html! {
        svg.spark viewBox={ "0 0 " (w) " " (h) } role="img" aria-label="Daily active users, last 14 days" preserveAspectRatio="none" {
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
        // Under the sample floor (#1007): no rating claimed.
        "too_few" => ("muted", "alert", "too few to rate"),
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
pub(crate) struct ActionDialog<'a> {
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
fn dialog_box(d: &ActionDialog<'_>, fields: Markup, more: Markup) -> Markup {
    let heading = format!("{}-h", d.id);
    html! {
        dialog.action-dialog id=(d.id) popover open[d.open] aria-labelledby=(heading) {
            h2 id=(heading) { (icon(d.icon)) (d.label) }
            form method="post" action=(d.action) {
                (fields)
                div.form-foot {
                    button.btn.primary type="submit" { (d.submit) }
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

/// A form behind a summary card's *Edit* (v3 B6, #1028): the dialog,
/// its fields, and the other submit buttons of its foot (may be empty).
pub(crate) struct Edit<'a> {
    /// The dialog; its label reads as the verb ("Edit the project").
    pub dialog: ActionDialog<'a>,
    /// The form's fields, posted to the route the form always posted to.
    pub fields: Markup,
    /// More submit buttons beside the primary one.
    pub more: Markup,
}

/// Settings as their values (v3 B6, #1028): a card with one row per
/// setting, its label and its current value in plain words, and a quiet
/// *Edit* opening the form in a dialog ([`action_dialog`]'s). A reader
/// without the right to change them (`edit` is `None`) sees the same rows
/// and no button. Secrets are never values: a row says "stored" at most.
pub(crate) fn summary_card(
    id: &str,
    glyph: &str,
    title: &str,
    rows: &[(&str, Markup)],
    edit: Option<&Edit<'_>>,
) -> Markup {
    let heading = format!("{id}-h");
    html! {
        section.card.wide.form-card id=(id) aria-labelledby=(heading) {
            div.section-head {
                h2 id=(heading) { (icon(glyph)) (title) }
                @if let Some(e) = edit {
                    button.btn.ghost.sm type="button" popovertarget=(e.dialog.id) {
                        (icon("edit")) "Edit" span.sr-only { " " (title) }
                    }
                }
            }
            dl.facts { @for (label, value) in rows { dt { (label) } dd { (value) } } }
        }
        @if let Some(e) = edit { (dialog_box(&e.dialog, e.fields.clone(), e.more.clone())) }
    }
}

/// A page's header (v3 B6, #1028): its title, one muted sentence, and on
/// the right what stays visible of its actions (one primary at most; a
/// [`more_menu`] for the rest).
pub(crate) fn page_header(title: &str, line: Markup, actions: Markup) -> Markup {
    html! {
        div.heading {
            div { h1 { (title) } @if !line.0.is_empty() { p.muted { (line) } } }
            @if !actions.0.is_empty() { div.actions { (actions) } }
        }
    }
}

/// The ⋯ menu of a page header (v3 B6, #1028): a quiet icon button and
/// a native popover holding the page's secondary actions, links or
/// buttons, a destructive one last with the `danger` class (it still goes
/// through its confirmation). No script. One per page: the stylesheet
/// anchors the menu under its button by a fixed anchor name.
pub(crate) fn more_menu(id: &str, label: &str, items: Markup) -> Markup {
    html! {
        button.btn.ghost.more-btn type="button" popovertarget=(id) aria-label=(label) title=(label) { (icon("more")) }
        div.me-menu.more-menu id=(id) popover aria-label=(label) { (items) }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The rendered element with this `id`, from its start tag to the end
    /// of the dialog holding it.
    pub(crate) fn dialog_of(html: &str, id: &str) -> String {
        let at = format!("<dialog class=\"action-dialog\" id=\"{id}\"");
        html.find(&at)
            .and_then(|s| {
                html[s..]
                    .find("</dialog>")
                    .map(|e| html[s..s + e].to_owned())
            })
            .unwrap_or_default()
    }

    #[test]
    fn the_button_opens_the_dialog_and_the_form_keeps_its_route() {
        let d = ActionDialog {
            id: "invite",
            icon: "user-plus",
            label: "Invite someone",
            action: "/users",
            submit: "Create the login link",
            note: html! {},
            open: false,
        };
        let html = action_dialog(&d, html! { input name="email"; }).into_string();
        assert!(html.contains(r#"<button class="btn" type="button" popovertarget="invite">"#));
        let dialog = dialog_of(&html, "invite");
        assert!(
            dialog.contains(" popover") && !dialog.contains(" open"),
            "{dialog}"
        );
        assert!(dialog.contains(r#"<form method="post" action="/users">"#));
        assert!(dialog.contains(r#"name="email""#));
        assert!(dialog.contains(r#"popovertargetaction="hide""#));
        // A failed post: open in the page, Cancel closes it without script.
        let open = action_dialog(&ActionDialog { open: true, ..d }, html! {}).into_string();
        let dialog = dialog_of(&open, "invite");
        assert!(dialog.contains(" open"), "{dialog}");
        assert!(dialog.contains(r#"formmethod="dialog""#));
        assert!(dialog.contains(r#"<form method="post" action="/users">"#));
    }

    /// A setting reads as its value; its Edit opens, by `popovertarget`,
    /// the dialog holding the form, which posts to its route; a failed
    /// post renders that dialog open (v3 B6). A reader without the right
    /// gets the values and no button.
    #[test]
    fn a_summary_card_shows_values_and_edits_them_in_a_dialog() {
        let edit = |open| Edit {
            dialog: ActionDialog {
                id: "zone-edit",
                icon: "edit",
                label: "Edit the zone",
                action: "/me",
                submit: "Save",
                note: html! {},
                open,
            },
            fields: html! { input name="timezone"; },
            more: html! { button name="action" value="test" { "Test" } },
        };
        let rows = [("Time zone", html! { "Europe/Paris" })];
        let html = summary_card("me", "users", "Profile", &rows, Some(&edit(false))).into_string();
        let card = &html[..html.find("</section>").unwrap()];
        assert!(
            card.contains("<dt>Time zone</dt><dd>Europe/Paris</dd>"),
            "{card}"
        );
        assert!(card.contains(r#"popovertarget="zone-edit""#) && !card.contains("<input"));
        let dialog = dialog_of(&html, "zone-edit");
        assert!(
            dialog.contains(" popover") && !dialog.contains(" open"),
            "{dialog}"
        );
        assert!(dialog.contains(r#"<form method="post" action="/me">"#));
        assert!(dialog.contains(r#"name="timezone""#) && dialog.contains(r#"value="test""#));
        let failed = summary_card("me", "users", "Profile", &rows, Some(&edit(true))).into_string();
        let dialog = dialog_of(&failed, "zone-edit");
        assert!(
            dialog.contains(" open") && dialog.contains(r#"formmethod="dialog""#),
            "{dialog}"
        );
        let read = summary_card("me", "users", "Profile", &rows, None).into_string();
        assert!(
            read.contains("Europe/Paris")
                && !read.contains("popovertarget")
                && !read.contains("<form")
        );
    }

    /// The ⋯ menu: an icon button with a name opening, by
    /// `popovertarget`, a native popover that holds the actions (no
    /// dialog, no script).
    #[test]
    fn the_more_menu_is_a_named_button_and_a_popover_of_actions() {
        let html = more_menu(
            "p-more",
            "More actions",
            html! {
                a href="/x.json" { "Export" }
                a.danger href="?confirm=forget" { "Forget…" }
            },
        )
        .into_string();
        let button = &html[..html.find("</button>").unwrap()];
        assert!(
            button.contains(r#"popovertarget="p-more""#)
                && button.contains(r#"aria-label="More actions""#)
        );
        assert!(button.contains("#i-more"));
        let menu = &html[html.find(r#"id="p-more""#).unwrap()..];
        assert!(menu.starts_with(r#"id="p-more" popover"#), "{menu}");
        assert!(
            menu.find("Export") < menu.find("Forget"),
            "destructive last"
        );
        assert!(!html.contains("<dialog") && !html.contains("<script"));
    }

    /// The popover form labelled `label` in a rendered context bar.
    pub(crate) fn pop_form(html: &str, label: &str) -> String {
        let at = format!(r#"aria-label="{label}""#);
        html.split("<form ")
            .skip(1)
            .find(|s| s.contains(&at))
            .and_then(|s| s.split("</form>").next())
            .unwrap_or_default()
            .to_owned()
    }

    fn filters() -> Filters {
        let day = |s: &str| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        Filters {
            environment: "staging".into(),
            role: Some("admin".into()),
            release: Some("v2".into()),
            internal: true,
            window: openlens_engine::Window::Range {
                from: day("2026-10-01"),
                to: day("2026-10-31"),
            },
            ..Filters::default()
        }
    }

    #[test]
    fn applying_one_chip_keeps_the_other_filters_in_the_url() {
        let f = filters();
        let html =
            context_bar("p1", &Board::default(), &f, "/breakdown?by=role", true).into_string();
        // Each chip's form: its own field(s), and every other active filter
        // (and the page's own query) as hidden inputs.
        let all = [
            ("by", "role"),
            ("env", "staging"),
            ("role", "admin"),
            ("release", "v2"),
            ("internal", "1"),
            ("from", "2026-10-01"),
            ("to", "2026-10-31"),
        ];
        for (label, own) in [
            ("Period", &["from", "to"][..]),
            ("Environment", &["env"][..]),
            ("Role", &["role"][..]),
            ("Release", &["release"][..]),
        ] {
            let form = pop_form(&html, label);
            assert!(
                form.contains(r#"action="/p/p1/breakdown""#),
                "{label}: {form}"
            );
            for (k, v) in all {
                let hidden = format!(r#"type="hidden" name="{k}" value="{v}""#);
                assert_eq!(
                    form.contains(&hidden),
                    !own.contains(&k),
                    "{label} / {k}: {form}"
                );
            }
        }
        assert!(!html.contains("style="), "CSP: {html}");
        assert!(!html.contains("<script"), "{html}");
    }

    #[test]
    fn the_team_chip_toggles_the_team_and_keeps_the_others() {
        let href = |html: &str| {
            html.split("<a ")
                .nth(1)
                .and_then(|a| a.split(r#"href=""#).nth(1))
                .and_then(|h| h.split('"').next())
                .unwrap_or_default()
                .replace("&amp;", "&")
        };
        let on = filters();
        let off = Filters {
            internal: false,
            ..filters()
        };
        let b = Board::default();
        let (on_html, off_html) = (
            context_bar("p1", &b, &on, "/audience", false).into_string(),
            context_bar("p1", &b, &off, "/audience", false).into_string(),
        );
        let (from_on, from_off) = (href(&on_html), href(&off_html));
        assert!(!from_on.contains("internal="), "{from_on}");
        assert!(from_off.contains("internal=1"), "{from_off}");
        for link in [&from_on, &from_off] {
            assert!(link.starts_with("/p/p1/audience?"), "{link}");
            for kept in [
                "env=staging",
                "role=admin",
                "release=v2",
                "from=2026-10-01",
                "to=2026-10-31",
            ] {
                assert!(link.contains(kept), "{kept}: {link}");
            }
        }
        // Dashed when the team is left out.
        assert!(off_html.contains(r#"class="chip is-off""#), "{off_html}");
        assert!(!on_html.contains("is-off"), "{on_html}");
        // Off the board there is no period chip, but the window rides along.
        assert!(pop_form(&on_html, "Period").is_empty(), "{on_html}");
        assert!(
            pop_form(&on_html, "Role").contains(r#"name="from" value="2026-10-01""#),
            "{on_html}"
        );
    }

    #[test]
    fn every_chip_is_anchored_to_its_popover_in_the_stylesheet() {
        let html = context_bar("p1", &Board::default(), &filters(), "", true).into_string();
        for id in ["period", "env", "role", "release"] {
            assert!(
                html.contains(&format!(r#"popovertarget="ctx-{id}""#)),
                "{id}: {html}"
            );
            assert!(
                html.contains(&format!(r#"id="ctx-{id}-btn""#)),
                "{id}: {html}"
            );
            assert!(html.contains(&format!(r#"id="ctx-{id}""#)), "{id}: {html}");
            assert!(
                crate::CSS.contains(&format!("#ctx-{id}-btn {{ anchor-name: --ctx-{id}; }}")),
                "{id}"
            );
            assert!(
                crate::CSS.contains(&format!("#ctx-{id} {{ position-anchor: --ctx-{id}; }}")),
                "{id}"
            );
        }
        assert_eq!(
            html.matches(r#"type="date""#).count(),
            html.matches(r#"aria-describedby="period-date-format""#)
                .count(),
            "{html}"
        );
    }

    /// The phone sheet (#801): every filter in one form with one Apply,
    /// the environment among them and shown in the bar, the page's own
    /// query kept, and the button counting what differs from the defaults.
    #[test]
    fn the_phone_sheet_sets_every_filter_at_once_and_counts_the_changed_ones() {
        let b = Board {
            environments: vec!["staging".into()],
            ..Board::default()
        };
        let html = context_bar("p1", &b, &filters(), "/breakdown?by=role", false).into_string();
        let sheet = pop_form(&html, "Filters");
        assert!(sheet.contains(r#"action="/p/p1/breakdown""#), "{sheet}");
        for field in ["env", "role", "release", "internal"] {
            assert!(
                sheet.contains(&format!(r#"<select name="{field}">"#)),
                "{field}: {sheet}"
            );
        }
        assert!(sheet.contains(r#"<option value="production">"#), "{sheet}");
        assert!(
            sheet.contains(r#"<option value="staging" selected>"#),
            "{sheet}"
        );
        assert!(
            sheet.contains(r#"type="hidden" name="by" value="role""#),
            "{sheet}"
        );
        // Off the board the window rides along, unchanged.
        assert!(
            sheet.contains(r#"type="hidden" name="from" value="2026-10-01""#),
            "{sheet}"
        );
        assert!(sheet.contains(r#"type="submit">Apply<"#), "{sheet}");
        assert!(html.contains(r#"popovertarget="ctx-sheet""#), "{html}");
        assert!(html.contains(r#"id="ctx-sheet" popover"#), "{html}");
        assert!(
            html.contains(r#"class="env-badge""#) && html.contains("</span>staging</span>"),
            "{html}"
        );
        // Four filters differ from the defaults: env, role, release, team.
        let count = |h: &str| {
            h.split(r#"class="filters-btn""#)
                .nth(1)
                .and_then(|s| s.split("</button>").next())
                .unwrap_or_default()
                .to_owned()
        };
        assert!(count(&html).ends_with("Filters · 4"), "{html}");
        let plain = context_bar("p1", &b, &Filters::default(), "", true).into_string();
        assert!(count(&plain).ends_with("Filters"), "{plain}");
        // On the board the period is in the sheet too, and counted.
        let board = context_bar("p1", &b, &filters(), "", true).into_string();
        assert!(count(&board).ends_with("Filters · 5"), "{board}");
        let sheet = pop_form(&board, "Filters");
        assert!(
            sheet.contains(r#"type="date" name="from" value="2026-10-01""#),
            "{sheet}"
        );
        assert_eq!(
            board.matches(r#"id="period-date-format""#).count(),
            1,
            "{board}"
        );
    }

    /// The zone picker after a failed form (#683, on *My profile*): the
    /// select points at its message, and a zone typed that the list does
    /// not know stays picked. Moved here from the project settings test
    /// when projects lost their zone (D-137).
    #[test]
    fn a_failed_zone_ties_its_error_and_keeps_what_was_typed() {
        let er = crate::FormErrors::field("me-tz", "bad zone").keep("me-tz", "Mars/Olympus");
        let html = zone_field("timezone", "me-tz", "Mars/Olympus", None, &er).into_string();
        let at = html.find("id=\"me-tz\"").unwrap();
        let tz = &html[html[..at].rfind('<').unwrap()..];
        let tz = &tz[..tz.find('>').unwrap()];
        assert!(tz.starts_with("<select") && tz.contains("aria-invalid=\"true\""));
        assert!(tz.contains("aria-describedby=\"me-tz-error\""));
        assert!(html.contains("id=\"me-tz-error\""));
        assert!(html.contains("value=\"Mars/Olympus\" selected"));
    }
}
