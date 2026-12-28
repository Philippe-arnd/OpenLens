//! A channel's routing (#800 PR 3), folded behind *Advanced* in the add
//! and edit forms: which rules, environments and (for an instance
//! channel) projects it takes, its minimum severity, the resolutions and
//! quiet hours. Every field starts at the default, which takes everything
//! the channel took before routing existed. No script: boxes, a select
//! and a text field, posted with the form (`route=1` marks them).

use openlens_engine::commands::alert_channels::{RULE_GROUPS, Routing, Severity};

use super::*;

/// A rule group, as the person reads it.
fn group_name(g: &str) -> &str {
    match g {
        "down" => "App down",
        "cert" => "Certificate expiring or expired",
        "traffic" => "Traffic stopped",
        "failing" => "Failing requests, routes, key actions, dependencies",
        "regressions" => "Regressions and new errors",
        "budget" => "Error budget",
        "jobs" => "Jobs (missed, failed, slower)",
        "status" => "Maintenance and announcements",
        "rules" => "Alert rules of the project",
        other => other,
    }
}

fn severity_name(s: Severity) -> &'static str {
    match s {
        Severity::Info => "Every message",
        Severity::Warning => "Warnings and critical (skips regressions and announcements)",
        Severity::Critical => "Critical only: down, certificate expired",
    }
}

/// The routing fields of a form, prefilled with `r`; `projects` (id,
/// name) are offered on an instance channel only (empty on a project's).
pub fn routing_fields(r: &Routing, projects: &[(String, String)]) -> Markup {
    html! {
        details {
            summary { "Advanced: which alerts go here" }
            input type="hidden" name="route" value="1";
            fieldset.field {
                legend { "Rules" }
                small.muted { "None ticked: every rule." }
                @for g in RULE_GROUPS {
                    label.check {
                        input type="checkbox" name={ "route_rule_" (g) } value="1" checked[r.rules.iter().any(|x| x == g)];
                        " " (group_name(g))
                    }
                }
            }
            label.field { "Environments"
                input type="text" name="route_envs" maxlength="700" value=(r.environments.join(", ")) placeholder="production, staging";
                small { "Empty: production and every monitored environment at its notify level. Else a comma-separated list; production is called production." }
            }
            @if !projects.is_empty() {
                fieldset.field {
                    legend { "Projects" }
                    small.muted { "None ticked: every project that uses the instance's channels." }
                    @for (id, name) in projects {
                        label.check {
                            input type="checkbox" name={ "route_project_" (id) } value="1" checked[r.projects.iter().any(|x| x == id)];
                            " " (name)
                        }
                    }
                }
            }
            label.field { "Minimum severity"
                select name="route_severity" {
                    @for s in Severity::ALL {
                        option value=(s.as_str()) selected[r.min_severity == s] { (severity_name(s)) }
                    }
                }
            }
            label.check { input type="checkbox" name="route_resolutions" value="1" checked[r.resolutions]; " Also when an incident ends" }
            label.check { input type="checkbox" name="route_quiet" value="1" checked[r.quiet_hours]; " Respect the project's quiet hours (down is never held)" }
        }
    }
}

/// What a channel's routing narrows, in a few words; nothing for the
/// default.
pub fn routing_summary(r: &Routing) -> Markup {
    if r.is_default() {
        return html! {};
    }
    let mut parts: Vec<String> = Vec::new();
    if !r.rules.is_empty() {
        parts.push(format!("rules: {}", r.rules.join(", ")));
    }
    if !r.environments.is_empty() {
        parts.push(format!("environments: {}", r.environments.join(", ")));
    }
    if !r.projects.is_empty() {
        parts.push(format!("projects: {}", r.projects.join(", ")));
    }
    if r.min_severity != Severity::Info {
        parts.push(format!("{} and above", r.min_severity.as_str()));
    }
    if !r.resolutions {
        parts.push("no resolutions".into());
    }
    if !r.quiet_hours {
        parts.push("ignores quiet hours".into());
    }
    html! { br; span.small.muted { "Routing: " (parts.join(" · ")) } }
}
