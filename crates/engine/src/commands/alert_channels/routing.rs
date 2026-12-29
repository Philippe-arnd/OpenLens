//! Routing per channel (#800 PR 3, D-128 "Routing"): which messages a
//! channel takes. Per channel: the rules (grouped as the alert settings
//! are: down, cert, regressions (a goal's guardrail), budget, jobs, status,
//! and `rules` for the alert rules the project wrote, #1139),
//! the environments, the projects (an instance channel only), a minimum
//! severity, the resolutions, and whether quiet hours hold its messages.
//!
//! The default routing takes everything a channel took before routing
//! existed: every rule, production and the monitored environments at their
//! `notify` level (#410, decided before the channel is asked), every
//! project, every severity, the resolutions, and quiet hours respected.
//! *Down*, an expired certificate and an urgent rule are never held by
//! quiet hours, whatever the channel says.
//!
//! The filter ([`Routing::accepts`]) is a pure function of the routing and
//! the message; the host sends to [`routed`]'s channels only.

use openlens_meta::{AlertChannel, AlertDelivery, Meta};
use serde::{Deserialize, Serialize};

use super::config::Config;
use super::{Message, incidents, mask};
use crate::environments::split_incident_rule;
use crate::maintenance::PRODUCTION;
use crate::rules::Measure;

/// The rule groups a channel may be limited to, in the order the forms
/// list them.
pub const RULE_GROUPS: [&str; 7] = [
    "down",
    "cert",
    "regressions",
    "budget",
    "jobs",
    "status",
    "rules",
];

/// A channel whose last this many messages all failed is flagged on the
/// project's setup card and on the board (read from its delivery log).
pub const FLAG_AFTER: usize = 5;

/// Environments a channel may be limited to, at most.
const MAX_ENVIRONMENTS: usize = 10;
/// Projects an instance channel may be limited to, at most.
const MAX_PROJECTS: usize = 100;

/// How bad a message is. PagerDuty and Opsgenie read it too.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// A test, a goal's guardrail, a status page announcement or planned
    /// maintenance.
    #[default]
    Info,
    /// Anything else.
    Warning,
    /// The app (or a monitored environment) down, a certificate expired.
    Critical,
}

impl Severity {
    /// Every severity, lowest first.
    pub const ALL: [Self; 3] = [Self::Info, Self::Warning, Self::Critical];

    /// Its name: `info`, `warning` or `critical`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Critical => "critical",
        }
    }

    /// The severity of a name; none for an unknown one.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.as_str() == s.trim())
    }

    /// The severity of an alert rule (an environment's `env:<env>:<check>`
    /// reads as its check).
    #[must_use]
    pub fn of(rule: &str) -> Self {
        let check = split_incident_rule(rule).map_or(rule, |(_, c)| c);
        match check {
            "down" | "cert_expired" => Self::Critical,
            "test" | "maintenance" | "announcement" => Self::Info,
            c if c.starts_with("guardrail:") => Self::Info,
            _ => Self::Warning,
        }
    }
}

/// The group of an alert rule's check, as [`RULE_GROUPS`] names it; none
/// for a rule no group knows (a channel limited to some rules skips it).
#[must_use]
pub fn rule_group(check: &str) -> Option<&'static str> {
    let starts = |p: &str| check.starts_with(p);
    Some(match check {
        "down" => "down",
        "cert" | "cert_expired" => "cert",
        "maintenance" | "announcement" => "status",
        _ if starts("guardrail:") => "regressions",
        _ if starts("budget_") => "budget",
        _ if starts("job:") => "jobs",
        _ if starts(crate::rules::PREFIX) || starts(crate::commands::orders::PREFIX) => "rules",
        _ => return None,
    })
}

/// Which way a message goes through quiet hours.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Pass {
    /// Sent now to every channel: outside quiet hours, an urgent rule, or
    /// a test.
    #[default]
    Now,
    /// Raised during quiet hours: sent now only to the channels that
    /// ignore them (email waits with the others).
    Quiet,
    /// Held by quiet hours and sent when they end: only to the channels
    /// that respect them, and email.
    Held,
}

fn yes() -> bool {
    true
}

/// A channel's routing. Every field has the default that takes what the
/// channel took before routing existed; empty lists mean "all".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Routing {
    /// The rule groups it takes ([`RULE_GROUPS`]); empty: every rule.
    pub rules: Vec<String>,
    /// The environments it takes (`production`, or a monitored one at its
    /// `notify` level); empty: production and every monitored one.
    pub environments: Vec<String>,
    /// For an instance channel, the projects it serves (ids); empty: every
    /// project that inherits the instance's channels.
    pub projects: Vec<String>,
    /// The lowest severity it takes.
    pub min_severity: Severity,
    /// It takes the messages that say an incident ended.
    #[serde(default = "yes")]
    pub resolutions: bool,
    /// Quiet hours hold its non-urgent messages until they end, as they
    /// hold email (true); false: they reach it at once.
    #[serde(default = "yes")]
    pub quiet_hours: bool,
}

impl Default for Routing {
    fn default() -> Self {
        Self {
            rules: Vec::new(),
            environments: Vec::new(),
            projects: Vec::new(),
            min_severity: Severity::Info,
            resolutions: true,
            quiet_hours: true,
        }
    }
}

impl Routing {
    /// It is the default (stored as nothing).
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// It serves this project (an instance channel limited to others does
    /// not).
    #[must_use]
    pub fn serves(&self, project: &str) -> bool {
        self.projects.is_empty() || self.projects.iter().any(|p| p == project)
    }

    /// Does the channel take this message? A test passes every filter but
    /// the project's and quiet hours'.
    #[must_use]
    pub fn accepts(&self, msg: &Message) -> bool {
        self.takes(msg, None)
    }

    /// [`Self::accepts`], for a message that is in the group `also` too.
    fn takes(&self, msg: &Message, also: Option<&str>) -> bool {
        if !self.serves(&msg.project) {
            return false;
        }
        let pass_ok = match msg.pass {
            Pass::Now => true,
            Pass::Quiet => !self.quiet_hours,
            Pass::Held => self.quiet_hours,
        };
        if !pass_ok {
            return false;
        }
        if msg.rule == "test" {
            return true;
        }
        if msg.resolved && !self.resolutions {
            return false;
        }
        let (env, check) = split_incident_rule(&msg.rule).unwrap_or((PRODUCTION, &msg.rule));
        if !self.environments.is_empty() && !self.environments.iter().any(|e| e == env) {
            return false;
        }
        if !self.rules.is_empty()
            && !rule_group(check)
                .into_iter()
                .chain(also)
                .any(|g| self.rules.iter().any(|r| r == g))
        {
            return false;
        }
        Severity::of(&msg.rule) >= self.min_severity
    }

    /// Trim, sort and deduplicate the lists, so equal routings compare
    /// equal.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        for list in [&mut self.rules, &mut self.environments, &mut self.projects] {
            for v in list.iter_mut() {
                *v = v.trim().to_owned();
            }
            list.retain(|v| !v.is_empty());
            list.sort();
            list.dedup();
        }
        self
    }

    /// Check a routing before it is stored; `instance`: the channel is the
    /// instance's (only those take a project list).
    ///
    /// # Errors
    /// What is wrong, for the person.
    pub fn validate(&self, instance: bool) -> Result<(), String> {
        if let Some(r) = self
            .rules
            .iter()
            .find(|r| !RULE_GROUPS.contains(&r.as_str()))
        {
            return Err(format!(
                "routing: {r} is not a rule; the rules are {}",
                RULE_GROUPS.join(", ")
            ));
        }
        if self.environments.len() > MAX_ENVIRONMENTS {
            return Err("routing: at most 10 environments".into());
        }
        let env_ok = |e: &&String| {
            e.len() <= 64
                && e.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        };
        if let Some(e) = self.environments.iter().find(|e| !env_ok(e)) {
            return Err(format!(
                "routing: {e} is not an environment name (letters, digits, -, _ and .)"
            ));
        }
        if !self.projects.is_empty() && !instance {
            return Err(
                "routing: only an instance channel takes a project list (a project's channel serves its project)"
                    .into(),
            );
        }
        if self.projects.len() > MAX_PROJECTS {
            return Err("routing: at most 100 projects".into());
        }
        Ok(())
    }
}

/// A channel's routing, from its stored config.
#[must_use]
pub fn of(c: &AlertChannel) -> Routing {
    Config::parse(&c.config).routing
}

/// The other group of an alert rule, from what it measures (D-204): a rule
/// on the jobs is also in `jobs`, one on the error budget in `budget`.
fn measured_group(meta: &Meta, msg: &Message) -> Option<&'static str> {
    match crate::rules::pass::measure(meta, &msg.project, &msg.rule)? {
        Measure::JobGap | Measure::JobTime => Some("jobs"),
        Measure::ErrorBudget => Some("budget"),
        _ => None,
    }
}

/// The channels that take this message: those that serve its project
/// ([`super::effective`]) and whose routing accepts it. A notice goes to
/// none that would open an incident for it (D-277); what ends one goes
/// through, for an incident opened before that rule.
#[must_use]
pub fn routed(meta: &Meta, msg: &Message) -> Vec<AlertChannel> {
    let also = measured_group(meta, msg);
    let pages_nobody = !msg.resolved && incidents::notice(&msg.rule);
    super::effective(meta, &msg.project)
        .into_iter()
        .filter(|c| of(c).takes(msg, also))
        .filter(|c| !(pages_nobody && incidents::opens_incidents(c)))
        .collect()
}

/// How many messages in a row the channel failed, from its log (newest
/// first): the failed first attempts before the latest delivered one. A
/// retry that got through ends the run.
#[must_use]
pub fn failed_in_a_row(log: &[AlertDelivery]) -> usize {
    log.iter()
        .take_while(|d| d.error.is_some())
        .filter(|d| d.attempt <= 1)
        .count()
}

/// The channels that serve the project and failed their last
/// [`FLAG_AFTER`] messages: their label, else their masked target.
#[must_use]
pub fn failing(meta: &Meta, project: &str) -> Vec<String> {
    super::effective(meta, project)
        .into_iter()
        .filter(|c| of(c).serves(project))
        .filter(|c| {
            meta.alert_deliveries(c.id)
                .is_ok_and(|log| failed_in_a_row(&log) >= FLAG_AFTER)
        })
        .map(|c| {
            if c.label.is_empty() {
                mask(&c.target)
            } else {
                c.label
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
