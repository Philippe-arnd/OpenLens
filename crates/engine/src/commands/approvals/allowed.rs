//! What an approval request may hold (#804, D-130): a fixed allow-list of
//! commands. Each request is checked by the target command's own parser
//! and checks when it is filed and again when a person approves it,
//! described in one plain sentence written here (never the agent's
//! words), and run as the approving person.
//!
//! Never on the list: anything that takes a secret (SMTP, S3, the AI key,
//! a channel's key or headers), tokens, the team and login links, and
//! deleting a project or data. Those stay a person's own actions.

use chrono::TimeZone;
use openlens_meta::{Meta, Project};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::super::{
    Caller, Command, Error, Host, alert_channels, alerts, announcements, instance_status_page,
    maintenance, status_page,
};
use crate::environments::{self as env, Rules};

/// A host rule, with the re-labelling of the host's past events (#802).
pub const RULE: &str = "environments.rule";
/// The host allow-list (#485).
pub const ALLOW: &str = "environments.allow";

/// The commands a request may hold, and nothing else.
pub const ALLOWED: &[&str] = &[
    RULE,
    ALLOW,
    "alerts.set",
    "alert_channels.add",
    "status_page.set",
    "instance_status_page.set",
    "announcements.send",
    "maintenance.schedule",
];

/// Input fields that carry a secret, besides the alert channels' own
/// ([`alert_channels::SECRET_FIELDS`]): a request holding one is refused.
const OTHER_SECRETS: &[&str] = &["secret", "token", "password", "api_key"];

/// The stored setting holding a project's environment rules.
const RULES_SETTING: &str = "environments";

/// A change to a project's environment rules, which the host applies
/// ([`Host::apply_environments`]): the rules are cached and the
/// re-labelling rewrites stored events, both the server's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "lowercase")]
pub enum EnvChange {
    /// Add or change the rule for `host`, then move its past events when
    /// `relabel`.
    Rule {
        /// An exact host or `*.suffix`, checked.
        host: String,
        /// The environment, checked (never `ignore`).
        env: String,
        /// Re-label the host's events of the last 30 days.
        relabel: bool,
    },
    /// Replace the host allow-list (empty turns it off).
    Allow {
        /// The list, checked.
        hosts: Vec<String>,
    },
}

/// The input of an `environments.rule` request.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleInput {
    host: String,
    env: String,
    #[serde(default = "yes")]
    relabel: bool,
}

fn yes() -> bool {
    true
}

/// The input of an `environments.allow` request.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AllowInput {
    hosts: Vec<String>,
}

/// A request's input once checked: as it will run, what it is about (one
/// pending request per command and target) and its sentence.
#[derive(Debug, Clone)]
pub(super) struct Prepared {
    pub(super) input: Value,
    pub(super) target: String,
    pub(super) description: String,
}

/// The secret field `input` holds, if any.
pub(super) fn secret_in(input: &Value) -> Option<String> {
    input.as_object().and_then(|o| {
        o.keys()
            .find(|k| {
                let k = k.as_str();
                alert_channels::SECRET_FIELDS.contains(&k) || OTHER_SECRETS.contains(&k)
            })
            .cloned()
    })
}

fn parse<T: DeserializeOwned>(command: &str, input: &Value) -> Result<T, Error> {
    serde_json::from_value(input.clone()).map_err(|e| Error::Invalid(format!("{command}: {e}")))
}

fn value<T: Serialize>(t: &T) -> Result<Value, Error> {
    serde_json::to_value(t).map_err(|e| Error::Storage(e.to_string()))
}

/// `input` with its `project` set to `project`: a request acts on the
/// project it is filed in, whatever the input says.
fn in_project(input: &Value, project: &str) -> Value {
    let mut v = input.clone();
    if let Some(o) = v.as_object_mut() {
        o.insert("project".into(), Value::String(project.to_owned()));
    }
    v
}

fn rules_of(meta: &Meta, project: &str) -> Rules {
    let stored = meta.project_setting(project, RULES_SETTING).ok().flatten();
    Rules::parse(stored.as_deref())
}

/// Events of the last 30 days that a rule for `pattern` would move to
/// `to`, when they can be counted.
async fn moving<H: Host>(
    host: &H,
    project: &str,
    rules: &Rules,
    pattern: &str,
    to: &str,
) -> Option<i64> {
    let e = env::environments(host.query(), project, rules).await.ok()?;
    Some(
        e.hosts
            .iter()
            .filter(|r| env::covers(pattern, &r.host) && r.environment != to)
            .map(|r| r.events)
            .sum(),
    )
}

/// A count with thousands separators (1,240).
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A time in `tz`, as a person reads it.
fn shown_time(at: i64, tz: &str) -> String {
    let zone: chrono_tz::Tz = tz.parse().unwrap_or(chrono_tz::UTC);
    zone.timestamp_opt(at, 0)
        .single()
        .map_or_else(String::new, |d| d.format("%-d %b %Y, %H:%M").to_string())
}

/// What the alert settings turn on, in words.
fn alerts_sentence(s: &alerts::Settings) -> String {
    let mut on: Vec<String> = Vec::new();
    if s.down {
        on.push(format!(
            "the app is down for {} min (probing {})",
            s.down_wait, s.health_path
        ));
    }
    for (yes, what) in [
        (s.traffic, "traffic stops"),
        (s.regressions, "a release or flag regresses"),
        (s.cert, "the TLS certificate is about to expire"),
        (s.failing, "requests fail in a spike"),
        (s.budget_spent, "the error budget is spent"),
        (s.budget_burn, "the error budget burns fast"),
    ] {
        if yes {
            on.push(what.to_owned());
        }
    }
    let when = if on.is_empty() {
        "Turn every alert of this project off".to_owned()
    } else {
        format!("Alert on this project when {}", on.join(", "))
    };
    let quiet = s
        .quiet
        .map(|(a, b)| format!(", quiet from {a}:00 to {b}:00"))
        .unwrap_or_default();
    let email = if s.email {
        ", by email too"
    } else {
        ", not by email"
    };
    format!("{when}{quiet}{email}.")
}

/// Check `input` for `command` in project `p`, as `caller` would run it.
///
/// # Errors
/// [`Error::Invalid`] for a command off the list or an input its own
/// checks refuse.
pub(super) async fn prepare<H: Host>(
    host: &H,
    caller: &Caller,
    p: &Project,
    command: &str,
    input: &Value,
) -> Result<Prepared, Error> {
    let meta = host.meta();
    match command {
        RULE => rule(host, p, input).await,
        ALLOW => allow(host, p, input).await,
        "alerts.set" => {
            let i: alerts::SetSettingsInput = parse(command, &in_project(input, &p.id))?;
            i.settings.validate().map_err(Error::Invalid)?;
            Ok(Prepared {
                description: alerts_sentence(&i.settings),
                input: value(&i)?,
                target: "settings".into(),
            })
        }
        "alert_channels.add" => {
            let i: alert_channels::AddInput = parse(command, &in_project(input, &p.id))?;
            if i.headers.is_some() || i.key.is_some() {
                return Err(Error::Invalid(
                    "a channel's key and headers are secrets: a person sets them".into(),
                ));
            }
            let (kind, _) = alert_channels::check_add(&i)?;
            let target = i.target.trim().to_owned();
            let label = match i.label.trim() {
                "" => String::new(),
                l => format!(" (\"{l}\")"),
            };
            Ok(Prepared {
                description: format!(
                    "Add the {kind} alert channel {target}{label} to this project: its alerts are sent there."
                ),
                input: value(&i)?,
                target: format!("{kind} {target}"),
            })
        }
        "status_page.set" => {
            let i: status_page::SetInput = parse(command, &in_project(input, &p.id))?;
            let monitored = status_page::monitored(meta, &p.id);
            let current = status_page::load(meta, &p.id)?;
            let s = status_page::changed(&current, &i, &monitored)?;
            let description = match (&s.slug, s.enabled) {
                (Some(slug), true) => {
                    let shown: Vec<&str> = s
                        .components
                        .iter()
                        .map(|c| {
                            if c.name.is_empty() {
                                c.environment.as_str()
                            } else {
                                c.name.as_str()
                            }
                        })
                        .collect();
                    format!(
                        "Publish this project's status page at /status/{slug}, showing {}. Anyone with the link sees whether the app is up.",
                        shown.join(", ")
                    )
                }
                _ => "Keep this project's public status page off, with the settings given."
                    .to_owned(),
            };
            Ok(Prepared {
                description,
                input: value(&i)?,
                target: "page".into(),
            })
        }
        "instance_status_page.set" => {
            let i: instance_status_page::SetInput = parse(command, input)?;
            let on: Vec<String> = instance_status_page::candidates(meta)?
                .into_iter()
                .map(|c| c.project)
                .collect();
            let s = instance_status_page::changed(&instance_status_page::load(meta), &i, &on)?;
            let description = if s.enabled {
                let names: Vec<&str> = s
                    .projects
                    .iter()
                    .map(|e| {
                        if e.name.is_empty() {
                            e.project.as_str()
                        } else {
                            e.name.as_str()
                        }
                    })
                    .collect();
                let shown = if names.is_empty() {
                    "no project yet".to_owned()
                } else {
                    names.join(", ")
                };
                format!(
                    "Publish the instance status page at /status, titled \"{}\", showing {shown}. Anyone with the link sees it.",
                    s.title
                )
            } else {
                "Turn the instance status page off.".to_owned()
            };
            Ok(Prepared {
                description,
                input: value(&i)?,
                target: "instance".into(),
            })
        }
        "announcements.send" => {
            let i: announcements::SendInput = parse(command, &in_project(input, &p.id))?;
            let description = if i.send {
                "Also send this project's status announcements, their updates and their end to its alert channels."
            } else {
                "Stop sending this project's status announcements to its alert channels."
            };
            Ok(Prepared {
                description: description.to_owned(),
                input: value(&i)?,
                target: "send".into(),
            })
        }
        "maintenance.schedule" => schedule(caller, p, command, input),
        _ => Err(Error::Invalid(format!(
            "`{}` cannot be requested: a request holds one of {}",
            command.chars().take(64).collect::<String>(),
            ALLOWED.join(", ")
        ))),
    }
}

/// An `environments.rule` request: the rule as `set_environment_rule`
/// checks it, never `ignore` (it stops storing a host's events).
async fn rule<H: Host>(host: &H, p: &Project, input: &Value) -> Result<Prepared, Error> {
    let i: RuleInput = parse(RULE, input)?;
    let rules = rules_of(host.meta(), &p.id);
    let mut after = rules.clone();
    let rule = env::set_environment_rule(&mut after, &i.host, &i.env)
        .map_err(|e| Error::Invalid(e.into()))?;
    if rule.env == env::IGNORE {
        return Err(Error::Invalid(
            "ignoring a host stops storing its events: a person sets that on Settings → Environments"
                .into(),
        ));
    }
    let description = if i.relabel {
        let n = moving(host, &p.id, &rules, &rule.host, &rule.env).await;
        let events = n.map_or_else(
            || "the events".to_owned(),
            |n| format!("the {} events", grouped(n.unsigned_abs())),
        );
        format!(
            "Classify {} as {} and move {events} received from it in the last {} days.",
            rule.host,
            rule.env,
            env::RELABEL_DAYS
        )
    } else {
        format!(
            "Classify {} as {}. The events already received keep their environment.",
            rule.host, rule.env
        )
    };
    Ok(Prepared {
        input: value(&RuleInput {
            host: rule.host.clone(),
            env: rule.env,
            relabel: i.relabel,
        })?,
        target: rule.host,
        description,
    })
}

/// An `environments.allow` request, with what it would have dropped over
/// the last 24 hours.
async fn allow<H: Host>(host: &H, p: &Project, input: &Value) -> Result<Prepared, Error> {
    let i: AllowInput = parse(ALLOW, input)?;
    if i.hosts.len() > env::MAX_ALLOWED * 4 {
        return Err(Error::Invalid("too many hosts".into()));
    }
    let list = env::check_allowed(&i.hosts).map_err(Error::Invalid)?;
    let description = if list.is_empty() {
        "Turn the host allow-list off: events from every host are stored again.".to_owned()
    } else {
        let counted = match env::preview_allowed_hosts(host.query(), &p.id, &list).await {
            Ok(Ok(pv)) if pv.dropped_events > 0 => format!(
                " Over the last {} hours, that would have dropped {} events from {} other hosts.",
                pv.hours,
                grouped(pv.dropped_events),
                pv.dropped.len()
            ),
            Ok(Ok(pv)) => format!(
                " Over the last {} hours, no event would have been dropped.",
                pv.hours
            ),
            _ => String::new(),
        };
        format!(
            "Store events only from {}; events from any other host are dropped.{counted}",
            list.join(", ")
        )
    };
    Ok(Prepared {
        input: value(&AllowInput { hosts: list })?,
        target: "allow-list".into(),
        description,
    })
}

/// A `maintenance.schedule` request, its times fixed in the project's
/// zone (the approving person's own zone must not move them).
fn schedule(caller: &Caller, p: &Project, command: &str, input: &Value) -> Result<Prepared, Error> {
    let mut i: maintenance::ScheduleInput = parse(command, &in_project(input, &p.id))?;
    let zoned = Caller {
        tz: None,
        ..caller.clone()
    };
    let tz = maintenance::zone(&zoned, &p.timezone);
    let now = chrono::Utc::now().timestamp();
    let c = maintenance::check_schedule(&i, &tz, now)?;
    let starts_now = i
        .start
        .as_deref()
        .is_none_or(|s| s.trim().is_empty() || s.trim().eq_ignore_ascii_case("now"));
    let rfc = |t: i64| chrono::DateTime::from_timestamp(t, 0).map(|d| d.to_rfc3339());
    let (when, target) = if starts_now {
        let minutes = (c.end - c.start + 59) / 60;
        i.start = None;
        i.end = None;
        i.minutes = u32::try_from(minutes).ok();
        (
            format!(
                "for {} from the moment you approve",
                crate::maintenance::length(minutes * 60)
            ),
            "now".to_owned(),
        )
    } else {
        i.start = rfc(c.start);
        i.end = rfc(c.end);
        i.minutes = None;
        (
            format!(
                "from {} to {} ({tz})",
                shown_time(c.start, &tz),
                shown_time(c.end, &tz)
            ),
            c.start.to_string(),
        )
    };
    i.by = String::new();
    let announce = if i.announce {
        " It is announced on the alert channels when you approve."
    } else {
        ""
    };
    Ok(Prepared {
        description: format!(
            "Plan maintenance on {} {when}: \"{}\". Alerts for it are held and its time is not counted against availability.{announce}",
            c.components.join(", "),
            c.text
        ),
        input: value(&i)?,
        target,
    })
}

/// Run `command` with its stored `input` in project `p`, as `caller` (the
/// approving person); `by` names them where a command records who acted.
/// What was done, in one sentence.
///
/// # Errors
/// The target command's own error.
pub(super) async fn run<H: Host>(
    host: &H,
    caller: &Caller,
    p: &Project,
    command: &str,
    input: &Value,
    by: &str,
) -> Result<String, Error> {
    match command {
        RULE => {
            let i: RuleInput = parse(command, input)?;
            let change = EnvChange::Rule {
                host: i.host,
                env: i.env,
                relabel: i.relabel,
            };
            host.apply_environments(&p.id, &change).await
        }
        ALLOW => {
            let i: AllowInput = parse(command, input)?;
            let change = EnvChange::Allow { hosts: i.hosts };
            host.apply_environments(&p.id, &change).await
        }
        "alerts.set" => {
            alerts::SetSettings::run(host, caller, parse(command, input)?).await?;
            Ok("The alert settings are saved.".into())
        }
        "alert_channels.add" => {
            let c = alert_channels::Add::run(host, caller, parse(command, input)?).await?;
            Ok(format!("The alert channel {} is added.", c.target))
        }
        "status_page.set" => {
            let v = status_page::Set::run(host, caller, parse(command, input)?).await?;
            Ok(match v.path {
                Some(path) if v.settings.enabled => format!("The status page is saved: {path}."),
                _ => "The status page is saved.".into(),
            })
        }
        "instance_status_page.set" => {
            instance_status_page::Set::run(host, caller, parse(command, input)?).await?;
            Ok("The instance status page is saved.".into())
        }
        "announcements.send" => {
            let on = announcements::SetSend::run(host, caller, parse(command, input)?).await?;
            Ok(if on {
                "Announcements are now sent to the alert channels.".into()
            } else {
                "Announcements are no longer sent to the alert channels.".into()
            })
        }
        "maintenance.schedule" => {
            let mut i: maintenance::ScheduleInput = parse(command, input)?;
            i.by = by.chars().take(200).collect();
            let zoned = Caller {
                tz: None,
                ..caller.clone()
            };
            maintenance::Schedule::run(host, &zoned, i).await?;
            Ok("The maintenance window is planned.".into())
        }
        _ => Err(Error::Invalid(format!(
            "`{}` cannot be run from a request",
            command.chars().take(64).collect::<String>()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_field_is_found_in_the_input() {
        let with = serde_json::json!({"target": "https://hooks.example.com/x", "key": "s3cret"});
        assert_eq!(secret_in(&with).as_deref(), Some("key"));
        let without = serde_json::json!({"target": "alerts-team", "label": "on call"});
        assert!(secret_in(&without).is_none());
    }

    #[test]
    fn a_maintenance_time_in_words_is_fixed_in_the_project_zone() {
        let p = Project {
            id: "shop".into(),
            name: "Shop".into(),
            api_key: String::new(),
            timezone: "Europe/Paris".into(),
        };
        let day = (chrono::Utc::now() + chrono::Duration::days(30)).format("%Y-%m-%d");
        let input = serde_json::json!({"start": format!("{day} 10:00"), "minutes": 30, "text": "Database upgrade"});
        let viewer = Caller {
            tz: Some("America/New_York".into()),
            ..Caller::default()
        };
        let a = schedule(&viewer, &p, "maintenance.schedule", &input).unwrap();
        let b = schedule(&Caller::default(), &p, "maintenance.schedule", &input).unwrap();
        // The viewer's own zone does not move the window, and the stored
        // input holds absolute times.
        assert_eq!(a.input["start"], b.input["start"]);
        assert!(a.input["start"].as_str().is_some_and(|s| s.contains('T')));
        assert!(a.description.contains("Europe/Paris"));
    }
}
