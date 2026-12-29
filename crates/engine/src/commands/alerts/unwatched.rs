//! The incidents nothing checks any more: a check that was switched off, or
//! whose address, target or goal was removed, never says that the problem
//! is over, so its incident would stay open for ever. The minute pass
//! closes it without a message (nobody saw the app come back), as removing
//! a job or an alert rule does.

use std::collections::BTreeMap;

use openlens_meta::{Meta, MetaError};

use super::Settings;
use crate::commands::goals;
use crate::environments::{Rules, split_incident_rule};
use crate::maintenance::PRODUCTION;

/// What the project has checked now.
struct Watched {
    settings: Settings,
    /// The address of each environment that has one.
    urls: BTreeMap<String, String>,
    /// The availability targets.
    targets: BTreeMap<String, f64>,
    /// The guardrails' rules; none when the goals cannot be read.
    guards: Option<Vec<String>>,
}

impl Watched {
    fn read(meta: &Meta, project: &str) -> Result<Self, MetaError> {
        let rules = meta.project_setting(project, "environments")?;
        let mut urls: BTreeMap<String, String> = Rules::parse(rules.as_deref())
            .monitors
            .into_iter()
            .map(|m| (m.env, m.url))
            .collect();
        if let Some(app) = meta.project_setting(project, "app_url")? {
            urls.insert(PRODUCTION.to_owned(), app);
        }
        Ok(Self {
            settings: Settings::read(meta, project)?,
            urls,
            targets: crate::slo::read_targets(meta, project)?,
            guards: goals::guard_rules(meta, project).ok(),
        })
    }

    /// Whether something still checks `rule`. Jobs and alert rules close
    /// their own incidents: any rule not known here is left alone.
    fn checks(&self, rule: &str) -> bool {
        if rule.starts_with("guardrail:") {
            return self
                .guards
                .as_ref()
                .is_none_or(|all| all.iter().any(|g| g == rule));
        }
        let (env, check) = split_incident_rule(rule).unwrap_or((PRODUCTION, rule));
        let url = self.urls.get(env);
        match check {
            "down" => self.settings.down && url.is_some(),
            "cert" | "cert_expired" => {
                self.settings.cert && url.is_some_and(|u| u.starts_with("https://"))
            }
            "budget_spent" => self.settings.budget_spent && self.targets.contains_key(env),
            _ => true,
        }
    }
}

/// Close, without a message, the open incidents whose check was switched
/// off or removed. Returns how many were closed.
///
/// # Errors
/// The settings cannot be read: nothing is closed, since they would look
/// removed.
pub fn close_unwatched(meta: &Meta, project: &str, now: i64) -> Result<usize, MetaError> {
    let open: Vec<String> = meta
        .incidents(project, now)?
        .into_iter()
        .filter(|i| i.2.is_none())
        .map(|i| i.0)
        .collect();
    if open.is_empty() {
        return Ok(0);
    }
    let watched = Watched::read(meta, project)?;
    let mut closed = 0;
    for rule in open.iter().filter(|r| !watched.checks(r)) {
        closed += meta.close_rule_incidents(project, rule, now, "closed: not checked any more")?;
    }
    Ok(closed)
}
