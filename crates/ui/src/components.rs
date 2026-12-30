//! Shared page parts: tiles, sparklines, meters, the empty state. The filter
//! bar is in `filter_bar.rs`.
//!
//! Moved out of `lib.rs` as is (#307).

use super::*;
pub(crate) use crate::filter_bar::{Ctx, context_bar, context_bar_kept, kept_filters};
pub(crate) use crate::page_parts::{Edit, more_menu, page_header, summary_card};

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
    /// The name of a release seen for the first time.
    pub release: Option<String>,
    /// How many of that release's measures are clearly better, and clearly
    /// worse, than those of the one before; none when not compared.
    pub better_worse: Option<(usize, usize)>,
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
