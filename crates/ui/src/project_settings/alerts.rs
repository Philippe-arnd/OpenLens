//! The *Alerts* tab: what is watched and who is told.

use super::*;

/// One alert type: its on/off switch, what it watches, and its fields.
fn alert_row(name: &str, on: bool, label: &str, help: &str, fields: Markup) -> Markup {
    html! {
        li {
            label.switch {
                input type="checkbox" role="switch" name=(name) checked[on];
                span { b { (label) } small { (help) } }
            }
            div.form-grid { (fields) }
        }
    }
}

/// *Alerts* (#256): what is watched, the quiet hours and email as values,
/// edited in a dialog (v3 B6) with one row per alert type; the channels.
pub(super) fn alerts(p: &ProjectInfo<'_>, v: &SettingsView<'_>, base: &str) -> Markup {
    use crate::components::{ActionDialog, Edit, summary_card};
    let a = &v.alerts;
    let mut watched = [
        (a.down, "app down"),
        (a.cert, "certificate expiring"),
        (a.budget_spent, "error budget spent"),
    ]
    .into_iter()
    .filter_map(|(on, name)| on.then_some(name))
    .collect::<Vec<_>>()
    .join(", ");
    if let Some(c) = watched.get_mut(..1) {
        c.make_ascii_uppercase();
    }
    let watching = html! {
        @if watched.is_empty() { span.muted { "Nothing" } }
        @else {
            (watched)
            @if a.down { span.muted { " · down announced after " (a.down_wait) " min" } }
        }
    };
    let health = html! {
        @match (&a.health_detected, a.health_path.as_str()) {
            (Some(d), "" | "/") => { code { (d) } span.muted { " · found on the app" } },
            (_, path) => code { (if path.is_empty() { "/" } else { path }) },
        }
    };
    let quiet = html! {
        @match a.quiet {
            Some((from, to)) => (format!("{from:02}:00 to {to:02}:00 UTC")),
            None => span.muted { "None" },
        }
    };
    let email = html! {
        @match (a.email, a.smtp) {
            (true, true) => "On",
            (true, false) => { "On" span.muted { " · SMTP not set: no email goes out" } },
            (false, _) => "Off",
        }
    };
    let action = format!("{base}/alerts");
    // A refused save (v3 B6) keeps what was typed under `alerts-<name>`:
    // the dialog comes back open with it, the rows above still say what
    // is saved.
    let er = &v.errors;
    let failed = er.value("alerts-down_wait", None).is_some();
    let typed;
    let a = if failed {
        let on = |name: &str| er.value(&format!("alerts-{name}"), None) == Some("on");
        let hour = |name: &str| {
            er.value(&format!("alerts-{name}"), None)
                .and_then(|h| h.parse::<u8>().ok())
        };
        typed = AlertsView {
            down: on("down"),
            down_wait: er
                .value("alerts-down_wait", None)
                .and_then(|w| w.parse().ok())
                .unwrap_or(a.down_wait),
            cert: on("cert"),
            budget_spent: on("budget_spent"),
            quiet: hour("quiet_start").zip(hour("quiet_end")),
            health_path: er
                .value("alerts-health_path", None)
                .unwrap_or_default()
                .to_owned(),
            email: on("email"),
            channels: None,
            ..a.clone()
        };
        &typed
    } else {
        a
    };
    let edit = v.admin.then(|| Edit {
        dialog: ActionDialog {
            id: "alerts-edit",
            icon: "edit",
            label: "Edit the alerts",
            action: &action,
            submit: "Save",
            note: html! { "One message when an incident starts, one when it ends." },
            open: failed,
        },
        fields: html! {
            ul.alert-rows {
                (alert_row("down", a.down, "App down", "Checked every minute at the app address (needed).", html! {
                    label.field { "Announce after (min)" input type="number" name="down_wait" min="1" max="60" value=(a.down_wait); small { "A shorter outage stays quiet." } }
                    label.field { "Health path" input type="text" name="health_path" value=(a.health_path) maxlength="200" list="health-paths"; small { @if let Some(d) = &a.health_detected { "Auto: " code { (d) } ". Set a path to override it." } @else { "Leave / to let OpenLens find a health route. A 4xx counts as down." } } }
                }))
                (alert_row("cert", a.cert, "Certificate expiring", "14 days before it ends.", html! {}))
                (alert_row("budget_spent", a.budget_spent, "Error budget spent", "With an availability target (Uptime): once, when its 30-day budget is used up.", html! {}))
            }
            datalist id="health-paths" { option value="/api/health" {} option value="/health" {} option value="/healthz" {} option value="/readyz" {} option value="/" {} }
            fieldset {
                legend { "Quiet hours" }
                div.form-grid {
                    label.field { "From" (hour_select("quiet_start", a.quiet.map(|q| q.0))) small { "In UTC." } }
                    label.field { "To" (hour_select("quiet_end", a.quiet.map(|q| q.1))) small { "Down and an expired certificate always go out." } }
                }
            }
            fieldset {
                legend { "Channels" }
                label.switch {
                    input type="checkbox" role="switch" name="email" checked[a.email];
                    span { b { "Email" } small { @if a.smtp { "To the alert list, the digest list, or the admins." } @else { "SMTP not set: no email goes out." } } }
                }
                p.small.muted { "Webhooks and ntfy topics are alert channels, in their card below." }
            }
        },
        more: html! {},
    });
    html! {
        // Each value says what is watched; the line, how often.
        (summary_card("alerts", "bolt", "Alerts", &[
            ("Watching", watching),
            ("Health path", health),
            ("Quiet hours", quiet),
            ("Email", email),
        ], edit.as_ref()))
        (crate::rules_page::stopped_notice(p.id, a.stopped))
        p.small.muted { "OpenLens checks the app address every minute (" a href={ "/p/" (p.id) "/uptime" } { "Uptime" } "). One message when an incident starts, one when it ends. A job that fails, or misses the schedule it declared, and a goal's guardrail that is breached always alert. Everything else is yours to choose, as " a href={ "/p/" (p.id) "/rules" } { "alert rules" } "." }
        @if let Some(c) = &a.channels { (c) }
        @if v.admin {
            section.card.wide {
                form.inline method="post" action={ (base) "/alerts/test" } { button.soft type="submit" { "Send a test alert on every channel" } }
                details {
                    summary.muted.small { "Where alerts go, and when they wait" }
                    p.muted.small { "Emails go to " code { "OPENLENS_ALERT_TO" } " (or the digest list, or the admins). ntfy: a topic on ntfy.sh, or a full https:// topic URL of your own server; install the ntfy app to get pushes on a phone. Quiet hours (UTC) hold non-urgent alerts until they end; " em { "down" } " and an expired certificate always go out. An incident that lasts is repeated at most once an hour." }
                }
            }
        }
    }
}
