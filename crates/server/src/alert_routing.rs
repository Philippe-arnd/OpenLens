//! The routing fields of the channel forms (#800 PR 3), read into the
//! engine's `Routing`; the engine checks it (`alert_channels.add` and
//! `.update`). The fields are posted only when the form carries them
//! (`route=1`); without it the routing is left as it is.

use std::collections::HashMap;

use openlens_engine::commands::alert_channels::{RULE_GROUPS, Routing, Severity};

/// The routing a form posted; none when it posted no routing fields.
pub(crate) fn from_form(f: &HashMap<String, String>) -> Option<Routing> {
    f.get("route")?;
    let on = |k: &str| f.get(k).is_some_and(|v| !v.is_empty());
    let rules = RULE_GROUPS
        .iter()
        .filter(|g| on(&format!("route_rule_{g}")))
        .map(|g| (*g).to_owned())
        .collect();
    let environments = f
        .get("route_envs")
        .map(|v| {
            v.split(',')
                .map(|e| e.trim().to_owned())
                .filter(|e| !e.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let projects = f
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .filter_map(|(k, _)| k.strip_prefix("route_project_"))
        .map(str::to_owned)
        .collect();
    Some(Routing {
        rules,
        environments,
        projects,
        min_severity: f
            .get("route_severity")
            .and_then(|s| Severity::parse(s.as_str()))
            .unwrap_or_default(),
        resolutions: on("route_resolutions"),
        quiet_hours: on("route_quiet"),
    })
}
