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

use openlens_meta::Meta;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::super::{
    Caller, Command, Error, Host, alert_channels, announcements, instance_status_page, mood,
    orders, status_page, tickets,
};
use super::Request;

/// The commands a request may hold, and nothing else.
pub const ALLOWED: &[&str] = &[
    "status_page.set",
    INSTANCE_PAGE,
    CHANNEL,
    "announcements.send",
    "mood.set",
    "orders.set",
    "tickets.target",
];

/// The command whose input holds a channel's address, a secret.
pub(super) const CHANNEL: &str = "alert_channels.add";
/// The command that names every project of the instance's page.
pub(super) const INSTANCE_PAGE: &str = "instance_status_page.set";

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

/// Say what `r` does as things are now: since it was filed, the page may
/// have been turned on or the app's address changed. A request that no
/// longer applies keeps the sentence it was filed with, but never a
/// channel's address, which 0.19.0 wrote in it.
pub(super) fn describe(meta: &Meta, project: &str, r: &mut Request) {
    match prepare(meta, project, &r.command, &r.input) {
        Ok(now) => {
            r.target = now.target;
            r.description = now.description;
        }
        Err(_) if r.command == CHANNEL => {
            "channel".clone_into(&mut r.target);
            "Add an alert channel to this project: its alerts are sent there."
                .clone_into(&mut r.description);
        }
        Err(_) => {}
    }
}

/// What a project's status page does once `s` replaces `current`.
/// `address` is the app's: it goes public with the link, so the person
/// must read it here.
fn page_words(
    current: &status_page::Settings,
    s: &status_page::Settings,
    address: Option<&str>,
) -> String {
    let (Some(slug), true) = (&s.slug, s.enabled) else {
        return if current.enabled {
            "Turn this project's public status page off: its address stops working for everyone."
        } else {
            "Keep this project's public status page off, with the settings given."
        }
        .to_owned();
    };
    let shown: Vec<String> = s
        .components
        .iter()
        .map(|c| {
            let name = if c.name.is_empty() {
                &c.environment
            } else {
                &c.name
            };
            if c.response_time {
                format!("{name} with its response time")
            } else {
                name.clone()
            }
        })
        .collect();
    let shown = if shown.is_empty() {
        "production".to_owned()
    } else {
        shown.join(", ")
    };
    let moved = match &current.slug {
        Some(old) if current.enabled && old != slug => {
            format!(" Its address of today, /status/{old}, stops working.")
        }
        _ => String::new(),
    };
    let link = match address {
        Some(a) if s.link => format!(" Its name links to {a}."),
        None if s.link => " Its name will link to the app's address, once one is set.".to_owned(),
        _ => String::new(),
    };
    format!(
        "Publish this project's status page at /status/{slug}, showing {shown}. Anyone with the link sees whether the app is up.{moved}{link}"
    )
}

/// What the instance's status page does once `s` replaces `current`: each
/// project by the name the page gives it, and the address its link
/// publishes.
fn instance_words(
    meta: &Meta,
    current: &instance_status_page::Settings,
    s: &instance_status_page::Settings,
) -> Result<String, Error> {
    if !s.enabled {
        return Ok(if current.enabled {
            "Turn the instance status page off."
        } else {
            "Keep the instance status page off, with the settings given."
        }
        .to_owned());
    }
    let projects = meta.projects().map_err(|e| Error::Storage(e.to_string()))?;
    let shown: Vec<String> = s
        .projects
        .iter()
        .map(|e| {
            let name = projects.iter().find(|p| p.id == e.project).map_or_else(
                || e.project.clone(),
                |p| instance_status_page::section_name(e, &p.name),
            );
            match instance_status_page::app_address(meta, &e.project) {
                Some(a) if e.link => format!("{name} (its name links to {a})"),
                None if e.link => {
                    format!("{name} (its name will link to the app's address, once one is set)")
                }
                _ => name,
            }
        })
        .collect();
    let shown = if shown.is_empty() {
        "no project yet".to_owned()
    } else {
        shown.join(", ")
    };
    Ok(format!(
        "Publish the instance status page at /status, titled \"{}\", showing {shown}. Anyone with the link sees it.",
        s.title
    ))
}

/// Check `input` for `command` in the project `project` (its id).
///
/// # Errors
/// [`Error::Invalid`] for a command off the list or an input its own
/// checks refuse; [`Error::Storage`] when the state it depends on cannot
/// be read, which says nothing about the request.
pub(super) fn prepare(
    meta: &Meta,
    project: &str,
    command: &str,
    input: &Value,
) -> Result<Prepared, Error> {
    match command {
        CHANNEL => {
            let mut i: alert_channels::AddInput = parse(command, &in_project(input, project))?;
            if i.headers.is_some() || i.key.is_some() {
                return Err(Error::Invalid(
                    "a channel's key and headers are secrets: a person sets them".into(),
                ));
            }
            let (kind, _) = alert_channels::check_add(&i)?;
            i.target = i.target.trim().to_owned();
            // The address is a secret and every token of the project reads
            // these texts: only the input holds it whole.
            let target = alert_channels::mask(&i.target);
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
            let i: status_page::SetInput = parse(command, &in_project(input, project))?;
            let monitored = status_page::monitored(meta, project)?;
            let current = status_page::load(meta, project)?;
            let s = status_page::changed(&current, &i, &monitored)?;
            let address = instance_status_page::app_address(meta, project);
            Ok(Prepared {
                description: page_words(&current, &s, address.as_deref()),
                input: value(&i)?,
                target: "page".into(),
            })
        }
        INSTANCE_PAGE => {
            let i: instance_status_page::SetInput = parse(command, input)?;
            let on: Vec<String> = instance_status_page::candidates(meta)?
                .into_iter()
                .map(|c| c.project)
                .collect();
            let current = instance_status_page::load(meta)?;
            let s = instance_status_page::changed(&current, &i, &on)?;
            Ok(Prepared {
                description: instance_words(meta, &current, &s)?,
                input: value(&i)?,
                target: "instance".into(),
            })
        }
        "announcements.send" => {
            let i: announcements::SendInput = parse(command, &in_project(input, project))?;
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
            let i: mood::SetInput = parse(command, &in_project(input, project))?;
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
            let i: orders::SetInput = parse(command, &in_project(input, project))?;
            let o = orders::check(meta, project, &i)?;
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
            let mut i: tickets::TargetInput = parse(command, &in_project(input, project))?;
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
        CHANNEL => {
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
        INSTANCE_PAGE => {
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

    /// Two projects whose status page is on, `intranet` with an address.
    fn instance() -> (Meta, String, String) {
        let meta = Meta::in_memory().unwrap();
        let shop = meta.create_project("Shop", None).unwrap().id;
        let intranet = meta.create_project("Intranet", None).unwrap().id;
        for (p, slug) in [(&shop, "shop"), (&intranet, "intranet")] {
            meta.save_status_page(p, slug, true, "[]", false, 1)
                .unwrap();
        }
        meta.set_project_setting(&intranet, "app_url", "https://intranet.example.com/home")
            .unwrap();
        (meta, shop, intranet)
    }

    /// What the page publishes is read before it is approved: the name it
    /// gives each project, and each address its links make public.
    #[test]
    fn the_instance_page_names_every_address_it_makes_public() {
        let (meta, shop, intranet) = instance();
        let said = |link: bool| {
            let input = serde_json::json!({
                "enabled": true,
                "projects": [{"project": shop, "name": ""}, {"project": intranet, "link": link}],
            });
            prepare(&meta, &shop, INSTANCE_PAGE, &input)
                .unwrap()
                .description
        };
        let linked = said(true);
        assert!(linked.contains("https://intranet.example.com"), "{linked}");
        assert!(
            linked.contains("Shop") && !linked.contains(&shop),
            "{linked}"
        );
        let plain = said(false);
        assert!(!plain.contains("intranet.example.com"), "{plain}");
    }

    /// Off is said as a change when the page is on now, and only then.
    #[test]
    fn turning_a_page_off_is_not_said_as_keeping_it_off() {
        let (meta, shop, _) = instance();
        let off = serde_json::json!({"enabled": false});
        for command in ["status_page.set", INSTANCE_PAGE] {
            let said = |on: bool| {
                meta.save_status_page(&shop, "shop", on, "[]", false, 1)
                    .unwrap();
                let page = instance_status_page::Settings {
                    enabled: on,
                    ..Default::default()
                };
                let json = serde_json::to_string(&page).unwrap();
                meta.set_setting(instance_status_page::SETTING, &json)
                    .unwrap();
                prepare(&meta, &shop, command, &off).unwrap().description
            };
            let (from_on, from_off) = (said(true), said(false));
            assert!(from_on.starts_with("Turn "), "{command}: {from_on}");
            assert!(from_off.starts_with("Keep "), "{command}: {from_off}");
        }
    }

    /// The response time a component shows, and the address that stops
    /// working when the page moves.
    #[test]
    fn a_status_page_says_the_response_time_and_the_address_it_leaves() {
        let (meta, shop, _) = instance();
        let said = |slug: &str, timed: bool| {
            let input = serde_json::json!({
                "enabled": true,
                "slug": slug,
                "components": [{"environment": "production", "name": "Web", "response_time": timed}],
            });
            prepare(&meta, &shop, "status_page.set", &input)
                .unwrap()
                .description
        };
        assert!(said("shop", true).contains("response time"));
        assert!(!said("shop", false).contains("response time"));
        assert!(said("store", false).contains("/status/shop,"));
        assert!(!said("shop", false).contains("stops working"));
    }

    /// The address of a channel is a secret: only the stored input holds it.
    #[test]
    fn a_channel_s_address_is_masked_in_what_is_shown() {
        let (meta, shop, _) = instance();
        let url = "https://hooks.example.com/services/T01/B02/s3cretpath";
        let input = serde_json::json!({"target": url, "label": "on call"});
        let ready = prepare(&meta, &shop, CHANNEL, &input).unwrap();
        for shown in [&ready.description, &ready.target] {
            assert!(shown.contains("hooks.example.com"), "{shown}");
            assert!(!shown.contains("B02"), "{shown}");
        }
        assert_eq!(ready.input["target"], url);
    }
}
