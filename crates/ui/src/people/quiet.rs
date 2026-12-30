//! *Going quiet* on the Churn page (#269, #1353): the people who have not
//! left, the longest silence first, the reader's own limits, the flag made
//! for them and the list to take away.

use std::collections::HashMap;

use openlens_engine::churn::Quiet;
use openlens_engine::commands::people::Beside;
use openlens_engine::{ChurnReport, QuietUser};

use super::{ChurnExtras, came_on};
use crate::components::action_dialog;
use crate::explore::{filtered_href, kept_pairs};
use crate::page_parts::more_menu;
use crate::rows::{line_title, link_line};
use crate::shapes::{DayMark, day_squares};
use crate::*;

/// Days drawn beside a person, up to yesterday.
pub const QUIET_DAYS: i64 = 28;

/// People shown before *All*.
const FIRST: usize = 5;

/// The field of the share held out, for an error about it.
pub const HOLDOUT_FIELD: &str = "quiet-holdout";

/// The limits in use, in words.
fn in_words(q: Quiet) -> String {
    let idle = q
        .idle_days
        .map(|d| format!("no activity for {d} days or more"));
    let drop = q
        .min_drop
        .map(|d| format!("active on {d} fewer days or more than the window before"));
    match (idle, drop) {
        (None, None) => "the longest silence first".to_owned(),
        (Some(a), None) | (None, Some(a)) => a,
        (Some(a), Some(b)) => format!("{a}, {b}"),
    }
}

/// A limit as its field holds it.
fn typed(limit: Option<i64>) -> String {
    limit.map(|d| d.to_string()).unwrap_or_default()
}

/// The filters in use as hidden fields: the list, its exports and the flag
/// are about the same people.
fn kept(f: &Filters) -> Markup {
    html! { @for (k, v) in kept_pairs(f, &[]) { input type="hidden" name=(k) value=(v); } }
}

/// The people who have not left, filtered by the reader's own limits. An
/// admin who chose one makes a flag for them or takes the list away.
pub(super) fn quiet(pid: &str, f: &Filters, c: &ChurnReport, x: &ChurnExtras) -> Markup {
    let q = c.quiet_filter;
    let chosen = q != Quiet::default();
    let failed = !x.flag_errors.is_empty();
    let limits = [
        ("idle_days", typed(q.idle_days)),
        ("min_drop", typed(q.min_drop)),
    ];
    let export = |file: &str| {
        let pairs = limits.each_ref().map(|(k, v)| (*k, v.as_str()));
        filtered_href(pid, &format!("/churn/{file}"), f, &pairs)
    };
    html! {
        section.card #quiet aria-labelledby="quiet-h" {
            div.flow-top {
                div.title-row {
                    h2 id="quiet-h" { "Going quiet" }
                    (crate::glossary::bubble("quiet-about", "this list", html! {
                        "People who have not left yet. OpenLens has no rule for who is about to leave: choose your own limits with the filter. A visit today counts, so somebody who came back this morning has no silence. Active days are those of the last " (c.window) " days, and of the " (c.window) " before. One mark per day, the last " (QUIET_DAYS) " days up to yesterday (UTC)."
                    }))
                    @if x.admin && chosen && !c.quiet.is_empty() {
                        (more_menu("quiet-more", "Take this list", html! {
                            a href=(export("quiet.csv")) { "Download as CSV" }
                            a href=(export("quiet.json")) { "Download as JSON" }
                        }))
                    }
                }
                (limits_form(pid, f, q))
            }
            @if c.quiet.is_empty() {
                p.muted { (if chosen { "Nobody passes these limits." } else { "Nobody to list yet." }) }
            } @else {
                p { (c.quiet.len()) " of " (compact(c.quiet_matched)) " users, " (in_words(q)) "." }
                @if x.beside.is_none() { p.muted.small { "Their days and accounts could not be read now." } }
                @let (first, rest) = c.quiet.split_at(c.quiet.len().min(FIRST));
                @for one in first { (line(pid, one, x.beside.as_ref())) }
                @if !rest.is_empty() {
                    details.all-lines {
                        summary { "All " (c.quiet.len()) }
                        @for one in rest { (line(pid, one, x.beside.as_ref())) }
                    }
                }
            }
            @if x.admin && (failed || (chosen && !c.quiet.is_empty())) {
                (flag_dialog(pid, f, c, &x.flag_errors))
            } @else if x.admin && !c.quiet.is_empty() {
                // Whom to list is the reader's choice: the link opens the
                // filter on its first field.
                a.btn href="#quiet-days" { (icon("flag")) "Make a flag for them" }
                span.muted.small { "Choose a limit first, also to download the list." }
            }
        }
    }
}

/// The two limits, folded behind *Filter*; both empty until the reader
/// chooses.
fn limits_form(pid: &str, f: &Filters, q: Quiet) -> Markup {
    html! {
        details.quiet-limits {
            summary { (icon("funnel")) "Filter" }
            form.inline method="get" action={ "/p/" (pid) "/churn#quiet" } data-autosubmit {
                (kept(f))
                label { "Days without activity " input.narrow #quiet-days type="number" name="idle_days" min="0" max="90" value=(typed(q.idle_days)); }
                label { "Active days lost against the window before " input.narrow type="number" name="min_drop" min="0" max="90" value=(typed(q.min_drop)); }
                button.btn type="submit" { "Show" }
            }
        }
    }
}

/// The flag for the people listed, open in the page when it was just
/// refused.
fn flag_dialog(pid: &str, f: &Filters, c: &ChurnReport, errors: &FormErrors) -> Markup {
    let q = c.quiet_filter;
    let n = c.quiet.len();
    let id = HOLDOUT_FIELD;
    action_dialog(
        &ActionDialog {
            id: "quiet-flag",
            icon: "flag",
            label: "Make a flag for them",
            action: &format!("/p/{pid}/churn/audience"),
            submit: "Make the flag",
            note: html! {},
            open: !errors.is_empty(),
        },
        html! {
            (errors.summary())
            (kept(f))
            input type="hidden" name="idle_days" value=(typed(q.idle_days));
            input type="hidden" name="min_drop" value=(typed(q.min_drop));
            label.field {
                "Share held out, in %"
                input id=(id) type="number" name="holdout" min="0" max="50" value=(errors.value(id, Some("20")).unwrap_or("")) aria-invalid=[errors.invalid(id)] aria-describedby=[errors.described_by(id)];
                (errors.message(id))
            }
            p.muted.small { "The people held out never get the flag, so you can compare the two groups." }
            p.muted.small {
                "The flag starts off. Its list is frozen: the " (n) (if n == 1 { " person" } else { " people" }) " above, as they are now. Put your message behind " code { "openlens.isEnabled(key)" } ", then switch the flag on."
            }
        },
    )
}

/// One person: a link to their page.
fn line(pid: &str, one: &QuietUser, beside: Option<&HashMap<String, Beside>>) -> Markup {
    let known = beside.and_then(|b| b.get(&one.distinct_id));
    let account = match known {
        Some(Beside {
            account: Some(a), ..
        }) => a.as_str(),
        Some(b) if b.small_account => "Small account",
        _ => "",
    };
    let role = one.role.as_deref().unwrap_or("");
    let note = [account, role]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    link_line(
        &format!("/p/{pid}/people/{}", url_enc(&one.distinct_id)),
        html! {
            (line_title(&one.distinct_id, &note))
            @if let Some(b) = known { span.ppl-days { (squares(&b.days)) } }
            span.quiet-n { (one.recent_days) (if one.recent_days == 1 { " active day, " } else { " active days, " }) (one.before_days) " before" }
            span.quiet-idle { (silence(one.idle_days)) }
        },
    )
}

/// How long somebody has been away.
fn silence(days: i64) -> String {
    match days {
        ..=0 => "Here today".to_owned(),
        1 => "Quiet 1 day".to_owned(),
        n => format!("Quiet {n} days"),
    }
}

/// The last [`QUIET_DAYS`] days of somebody, up to yesterday.
fn squares(days: &[String]) -> Markup {
    let from = chrono::Utc::now().date_naive() - chrono::Duration::days(QUIET_DAYS);
    let marks: Vec<DayMark> = came_on(days, from, QUIET_DAYS)
        .into_iter()
        .map(|came| if came { DayMark::Came } else { DayMark::Away })
        .collect();
    let active = marks.iter().filter(|m| **m == DayMark::Came).count();
    let plural = if active == 1 { "" } else { "s" };
    day_squares(
        &format!("{active} active day{plural} of {QUIET_DAYS}"),
        &marks,
    )
}
