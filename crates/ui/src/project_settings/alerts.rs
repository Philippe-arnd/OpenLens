//! The *Alerts* tab: where alerts go, the facts that are always watched,
//! and when to stay quiet (#1420). Each line sends its own field.

use super::*;
use crate::draw::Tone;
use crate::rows::state;
use crate::setting_line::{Line, LineForm, LinesOf, card_head, setting_lines};

/// A switch that posts one setting: its button sends the other value.
pub(crate) fn switch_button(action: &str, name: &str, label: &str, on: bool) -> Markup {
    switch_form(action, name, label, on, html! {})
}

/// [`switch_button`] with other fields: where to go back to, for example.
pub(crate) fn switch_form(action: &str, name: &str, label: &str, on: bool, more: Markup) -> Markup {
    html! {
        form.inline method="post" action=(action) {
            (more)
            input type="hidden" name=(name) value=(if on { "off" } else { "on" });
            button.sw-btn type="submit" role="switch" aria-checked=(if on { "true" } else { "false" }) aria-label=(label) {}
        }
    }
}

/// On or off, in words.
fn on_off(on: bool) -> Markup {
    html! { @if on { "On" } @else { span.muted { "Off" } } }
}

/// The hour `h` (UTC) as the reader's clock says it today.
fn local(h: u8, tz: &str) -> Option<String> {
    let z: chrono_tz::Tz = tz.parse().ok()?;
    let at = chrono::Utc::now()
        .date_naive()
        .and_hms_opt(h.into(), 0, 0)?;
    Some(at.and_utc().with_timezone(&z).format("%H:%M").to_string())
}

/// The quiet hours in UTC, with the reader's own time beside them.
fn quiet_hours(quiet: Option<(u8, u8)>, tz: &str) -> Markup {
    let Some((from, to)) = quiet else {
        return html! { span.muted { "None" } };
    };
    html! {
        (format!("{from:02}:00 to {to:02}:00 UTC"))
        @if let (Some(a), Some(b)) = (local(from, tz), local(to, tz)) {
            @if !matches!(tz, "UTC" | "Etc/UTC") {
                " " span.muted.small { (a) " to " (b) ", " (tz) }
            }
        }
    }
}

/// One hour of the quiet hours.
fn hour(er: &FormErrors, name: &str, now: Option<u8>) -> Markup {
    let id = format!("alerts-{name}");
    let kept = er.value(&id, None).map(|v| v.parse::<u8>().ok());
    hour_select(name, kept.unwrap_or(now))
}

fn always_on(of: LinesOf<'_>, p: &ProjectInfo<'_>, v: &SettingsView<'_>, action: &str) -> Markup {
    let (a, er) = (&v.alerts, &v.errors);
    let pid = url_enc(p.id);
    let switch =
        |name, label, on| html! { @if v.admin { (switch_button(action, name, label, on)) } };
    // Nothing is asked without an address, whatever the switch says.
    let needs = html! {
        (state("Needs the address of the app", Tone::Close))
        @if v.admin { " " a href={ "/p/" (pid) "/settings?edit=address#line-address" } { "Set it" } }
    };
    let down_note = format!(
        "After {} without an answer, asked at {}.",
        match a.down_wait {
            1 => "1 minute".to_owned(),
            n => format!("{n} minutes"),
        },
        match (&a.health_detected, a.health_path.as_str()) {
            (Some(found), "" | "/") => format!("{found}, found on the app"),
            (_, "") => "/".to_owned(),
            (_, path) => path.to_owned(),
        }
    );
    let wait = a.down_wait.to_string();
    let down = v.admin.then(|| LineForm {
        action,
        submit: "Save",
        more: html! {},
        fields: html! {
            label.field { "Minutes without an answer before a message" (er.message("alerts-down_wait"))
                input #alerts-down_wait type="number" name="down_wait" min="1" max="60" required value=(er.value("alerts-down_wait", Some(&wait)).unwrap_or_default())
                    aria-invalid=[er.invalid("alerts-down_wait")] aria-describedby=[er.described_by("alerts-down_wait")];
                small { "A shorter outage stays quiet. It still shows on Uptime." }
            }
            label.field { "Health path" (er.message("alerts-health_path"))
                input #alerts-health_path type="text" name="health_path" value=(er.value("alerts-health_path", Some(&a.health_path)).unwrap_or_default()) maxlength="200" list="health-paths"
                    aria-invalid=[er.invalid("alerts-health_path")] aria-describedby=[er.described_by("alerts-health_path")];
                small { @if let Some(d) = &a.health_detected { "Found: " code { (d) } ". Write another path to use that one." } @else { "Leave / to let OpenLens find a health route. A 4xx counts as down." } }
            }
            datalist id="health-paths" { option value="/api/health" {} option value="/health" {} option value="/healthz" {} option value="/readyz" {} option value="/" {} }
        },
    });
    let goal = html! {
        @match a.uptime_goal {
            Some(true) => (on_off(a.budget_spent)),
            Some(false) => { span.muted { "No uptime goal yet. " } a href={ "/p/" (pid) "/uptime" } { "Set one on Uptime" } }
            None => "The uptime goals could not be read now",
        }
    };
    setting_lines(
        of,
        &[
            Line {
                note: &down_note,
                form: down,
                action: switch("down", "The app is down", a.down),
                ..Line::shown(
                    "down",
                    "The app is down",
                    if a.address {
                        on_off(a.down)
                    } else {
                        needs.clone()
                    },
                )
            },
            Line {
                note: "14 days before, then on the day.",
                action: switch("cert", "The certificate ends", a.cert),
                ..Line::shown(
                    "cert",
                    "The certificate ends",
                    if a.address { on_off(a.cert) } else { needs },
                )
            },
            Line {
                note: "Once, when the allowed time is used.",
                action: switch("budget_spent", "The uptime goal is missed", a.budget_spent),
                ..Line::shown("goal", "The uptime goal is missed", goal)
            },
        ],
    )
}

fn stay_quiet(of: LinesOf<'_>, p: &ProjectInfo<'_>, v: &SettingsView<'_>, action: &str) -> Markup {
    let (a, er) = (&v.alerts, &v.errors);
    let form = v.admin.then(|| LineForm {
        action,
        submit: "Save",
        more: html! {},
        fields: html! {
            div.form-grid {
                label.field { "From" (hour(er, "quiet_start", a.quiet.map(|q| q.0))) small { "In UTC." } }
                label.field { "To" (hour(er, "quiet_end", a.quiet.map(|q| q.1))) small { "In UTC. Both empty: no quiet hours." } }
            }
        },
    });
    let rules = match a.rules {
        Some(1) => html! { "1 rule" },
        Some(n) => html! { (n) " rules" },
        None => html! { "They could not be read now" },
    };
    setting_lines(
        of,
        &[
            Line {
                note: "What waits is sent when they end. An app that is down, a certificate that ended and an urgent rule never wait.",
                form,
                ..Line::shown("quiet", "Quiet hours", quiet_hours(a.quiet, v.timezone))
            },
            Line {
                note: "Limits you chose, on the Alert rules page.",
                action: html! { a.btn.ghost.sm href={ "/p/" (url_enc(p.id)) "/rules" } { "Open" span.sr-only { ": your own rules" } } },
                ..Line::shown("rules", "Your own rules", rules)
            },
        ],
    )
}

/// *Alerts* (#256, #1420).
pub(super) fn alerts(p: &ProjectInfo<'_>, v: &SettingsView<'_>, base: &str) -> Markup {
    let (page, a) = (format!("{base}/alerts"), &v.alerts);
    let of = LinesOf {
        page: &page,
        open: v.edit,
        errors: &v.errors,
    };
    html! {
        (crate::rules_page::stopped_notice(p.id, a.stopped))
        @match &a.channels {
            Some(c) => (c),
            None => section.card.wide #channels { p role="status" { "Where alerts go could not be read now." } }
        }
        section.card.wide #always aria-labelledby="always-h" {
            (card_head("always-h", "Always on", Some(html! { "Facts about your app, asked every minute. One message when it starts, one when it ends; one that lasts is repeated at most once an hour. A job that fails, or misses the schedule it declared, and a goal's protection that breaks always warn." }), html! {}))
            (always_on(of, p, v, &page))
        }
        section.card.wide #quiet aria-labelledby="quiet-h" {
            (card_head("quiet-h", "When to stay quiet", None, html! {}))
            (stay_quiet(of, p, v, &page))
        }
    }
}
