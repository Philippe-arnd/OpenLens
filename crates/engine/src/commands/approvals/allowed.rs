//! What an approval request may hold (#804, D-130): a fixed allow-list of
//! commands, as small as possible: only what makes something public,
//! sends data outside or changes what the app's users see (the mood
//! check, #1083, D-177; a standing order, #1090, D-234; the project's
//! GitHub repository, D-254). Each request is checked by the target
//! command's own parser and checks when it is filed and again when a person
//! approves it, described in one plain sentence written here (never the
//! agent's words), and run as the approving person.
//!
//! Never on the list: anything that takes a secret (SMTP, S3, the AI key,
//! a channel's key or headers), tokens, the team and login links, and
//! deleting a project or data. Those stay a person's own actions. Host
//! rules are the person's too, with one select on *Setup progress*; what
//! a `write` token may already do (alerts, maintenance) is not filed.

use openlens_meta::Project;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::super::{
    Caller, Command, Error, Host, alert_channels, announcements, instance_status_page, mood,
    orders, status_page, tickets,
};

/// The commands a request may hold, and nothing else.
pub const ALLOWED: &[&str] = &[
    "status_page.set",
    "instance_status_page.set",
    "alert_channels.add",
    "announcements.send",
    "mood.set",
    "orders.set",
    "tickets.target",
];

/// Input fields that carry a secret, besides the alert channels' own
/// ([`alert_channels::SECRET_FIELDS`]): a request holding one is refused.
const OTHER_SECRETS: &[&str] = &["secret", "token", "password", "api_key"];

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

/// Check `input` for `command` in project `p`.
///
/// # Errors
/// [`Error::Invalid`] for a command off the list or an input its own
/// checks refuse.
pub(super) fn prepare<H: Host>(
    host: &H,
    p: &Project,
    command: &str,
    input: &Value,
) -> Result<Prepared, Error> {
    let meta = host.meta();
    match command {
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
            let monitored = status_page::monitored(meta, &p.id)?;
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
                    let shown = if shown.is_empty() {
                        "production".to_owned()
                    } else {
                        shown.join(", ")
                    };
                    // The address goes public: the person must read it here.
                    let link = match instance_status_page::app_address(meta, &p.id) {
                        Some(a) if s.link => format!(" Its name links to {a}."),
                        None if s.link => {
                            " Its name will link to the app's address, once one is set.".to_owned()
                        }
                        _ => String::new(),
                    };
                    format!(
                        "Publish this project's status page at /status/{slug}, showing {shown}. Anyone with the link sees whether the app is up.{link}"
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
            let s = instance_status_page::changed(&instance_status_page::load(meta)?, &i, &on)?;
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
        "mood.set" => {
            let i: mood::SetInput = parse(command, &in_project(input, &p.id))?;
            let description = if i.on {
                format!(
                    "Ask this app's users \"How's it going today?\" with three answers (not great, okay, great), at most once every {} days in each browser, after a success or at a quiet moment. Never during typing, never to the team once signed in, never without consent. An optional text after \"not great\" is kept {} days and read by admins only.",
                    mood::EVERY_DAYS,
                    openlens_event::feedback::TEXT_DAYS
                )
            } else {
                "Stop asking this app's users how it is going (the mood check).".to_owned()
            };
            Ok(Prepared {
                description,
                input: value(&i)?,
                target: "mood".into(),
            })
        }
        "orders.set" => {
            let i: orders::SetInput = parse(command, &in_project(input, &p.id))?;
            let o = orders::check(meta, &p.id, &i)?;
            Ok(Prepared {
                description: o.words,
                target: format!(
                    "{} {} {}",
                    o.input.rule,
                    o.input.reaction.as_str(),
                    o.input.target
                ),
                input: value(&o.input)?,
            })
        }
        "tickets.target" => {
            let mut i: tickets::TargetInput = parse(command, &in_project(input, &p.id))?;
            i.repo = tickets::repository(&i.repo)?.to_owned();
            let description = if i.repo.is_empty() {
                "Unlink this project's GitHub repository: its issues and releases are no longer read or written to.".to_owned()
            } else {
                format!(
                    "Link the GitHub repository {} to this project. With the GitHub token every project shares, OpenLens reads its issues, commits and pull requests, and writes the findings on them.",
                    i.repo
                )
            };
            Ok(Prepared {
                description,
                input: value(&i)?,
                target: "repository".into(),
            })
        }
        _ => Err(Error::Invalid(format!(
            "`{}` cannot be requested: a request holds one of {}",
            command.chars().take(64).collect::<String>(),
            ALLOWED.join(", ")
        ))),
    }
}

/// Whether `caller` may approve a request for `command`: a standing order
/// is allowed by a person signed in, never by a token (#1090, D-234).
///
/// # Errors
/// [`Error::Invalid`] when a token asks.
pub(super) fn may_approve(caller: &Caller, command: &str) -> Result<(), Error> {
    if command == "orders.set" {
        orders::signed_admin(caller)
    } else {
        Ok(())
    }
}

/// Run `command` with its stored `input` (which names its project), as
/// `caller` (the approving person). What was done, in one sentence.
///
/// # Errors
/// The target command's own error.
pub(super) async fn run<H: Host>(
    host: &H,
    caller: &Caller,
    command: &str,
    input: &Value,
) -> Result<String, Error> {
    match command {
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
        "mood.set" => {
            let on = mood::Set::run(host, caller, parse(command, input)?).await?;
            Ok(if on {
                "The mood check is on: the SDK asks the app's users how it is going.".into()
            } else {
                "The mood check is off.".into()
            })
        }
        "orders.set" => {
            orders::Set::run(host, caller, parse(command, input)?).await?;
            Ok("The standing order is on. See it in Next actions.".into())
        }
        "tickets.target" => {
            let repo = tickets::SetTarget::run(host, caller, parse(command, input)?).await?;
            Ok(if repo.is_empty() {
                "No GitHub repository is linked any more.".into()
            } else {
                format!("The GitHub repository {repo} is linked.")
            })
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
    fn only_what_goes_public_or_outside_is_on_the_list() {
        for gone in [
            "environments.rule",
            "environments.allow",
            "alerts.set",
            "maintenance.schedule",
        ] {
            assert!(!ALLOWED.contains(&gone), "{gone}");
        }
        assert_eq!(ALLOWED.len(), 7);
    }
}
