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
        "regressions" => "Goal guardrails",
        "budget" => "Error budget (spent, or a rule on it)",
        "jobs" => "Jobs (failed, declared schedule missed, or a rule on them)",
        "status" => "Maintenance and announcements",
        "rules" => "Alert rules of the project",
        other => other,
    }
}

fn severity_name(s: Severity) -> &'static str {
    match s {
        Severity::Info => "Every message",
        Severity::Warning => "Warnings and critical (skips goal guardrails and announcements)",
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

/// A rule group in a word or two.
pub(crate) fn group_short(g: &str) -> &str {
    match g {
        "down" => "App down",
        "cert" => "Certificate",
        "regressions" => "Goal guardrail",
        "budget" => "Error budget",
        "jobs" => "Job",
        "status" => "Maintenance or announcement",
        "rules" => "Alert rule",
        other => other,
    }
}

/// What goes to a channel, in words: everything, one short sentence, or
/// every part of what limits it. Its projects are under its name.
pub(crate) fn routing_words(r: &Routing) -> String {
    let mut parts: Vec<String> = Vec::new();
    match r.rules.as_slice() {
        [] => {}
        [one] if one == "down" => parts.push("Only when an app is down".into()),
        rules => {
            let names: Vec<&str> = rules.iter().map(|g| group_short(g)).collect();
            parts.push(format!("Only: {}", names.join(", ")));
        }
    }
    match r.min_severity {
        Severity::Info => {}
        Severity::Warning => parts.push("Warnings and worse".into()),
        Severity::Critical => parts.push("Only an app down or a certificate expired".into()),
    }
    if !r.environments.is_empty() {
        parts.push(format!("In {}", r.environments.join(", ")));
    }
    if !r.resolutions {
        parts.push("Not when it ends".into());
    }
    if !r.quiet_hours {
        parts.push("Also in quiet hours".into());
    }
    if parts.is_empty() {
        "Everything".into()
    } else {
        parts.join(" · ")
    }
}
