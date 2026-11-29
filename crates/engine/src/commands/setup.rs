//! *Get started* (#777): the instance's first setup as four required
//! steps, from facts the stores already hold. From the first admin account
//! to one app wired: the dashboard's card, `/setup` and `/setup/agent`
//! render it; it never computes a board or scans events.
//!
//! 1. *Your admin account*: an admin exists (with a password while
//!    password sign-in is on).
//! 2. *Connect your coding agent*: an API token has been used.
//! 3. *First app connected*: a project has received an event.
//! 4. *App wired*: one project has persons with a role, a feature map and
//!    a recorded release. The project's own setup card (#403) takes over
//!    from there, so the two never list the same step.

use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};

/// The settings where the server keeps the admin token's last client and
/// use, when a client named itself (#778).
pub const ADMIN_CLIENT: &str = "admin_token_last_client";
/// See [`ADMIN_CLIENT`] (RFC 3339).
pub const ADMIN_USED: &str = "admin_token_last_used";

/// The input of `setup.status`: none, the setup is the instance's.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StatusInput {}

/// One step of *Get started*.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Step {
    /// Stable key: `account`, `agent`, `first_app` or `wired`.
    pub key: &'static str,
    /// What to do, for the person.
    pub label: &'static str,
    /// It is done.
    pub done: bool,
    /// Where it stands, in a few words ("Connected · 3 min ago").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The dashboard page where it is done.
    pub href: String,
}

/// `setup.status`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Status {
    /// The four steps, in order.
    pub steps: Vec<Step>,
    /// Steps done.
    pub done: usize,
    /// Steps in all (4).
    pub total: usize,
    /// The project the last two steps are about: the one nearest to wired.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// An agent used the admin token in the last 7 days (#778): which
    /// one and when, for the warning.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub admin_token_agent: Option<String>,
}

impl Status {
    /// Every step is done.
    #[must_use]
    pub fn complete(&self) -> bool {
        self.done == self.total
    }
}

/// `setup.status`: where the first setup stands.
pub struct Get;

impl Command for Get {
    const NAME: &'static str = "setup.status";
    // The whole instance: its accounts, tokens and projects.
    const ACCESS: Access = Access::Admin;
    type Input = StatusInput;
    type Output = Status;

    async fn run<H: Host>(host: &H, _: &Caller, _: StatusInput) -> Result<Status, Error> {
        status(host, chrono::Utc::now())
    }
}

/// How long ago an RFC 3339 time was, in words.
fn ago(at: &str, now: chrono::DateTime<chrono::Utc>) -> String {
    let Ok(t) = chrono::DateTime::parse_from_rfc3339(at) else {
        return at.to_owned();
    };
    let secs = (now - t.with_timezone(&chrono::Utc)).num_seconds().max(0);
    match secs {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{} min ago", secs / 60),
        3600..86_400 => format!("{} h ago", secs / 3600),
        _ => format!("{} days ago", secs / 86_400),
    }
}

/// A client as a person reads it: `Claude Code/2.1 (openlens-cli/0.9.0)`
/// is "Claude Code 2.1".
#[must_use]
pub fn client_name(raw: &str) -> String {
    let name = raw.split(" (").next().unwrap_or(raw).trim();
    match name.rsplit_once('/') {
        Some((n, v)) if !n.is_empty() => format!("{n} {v}"),
        _ => name.to_owned(),
    }
}

/// The admin token's last agent within 7 days, in words.
fn admin_token_agent<H: Host>(host: &H, now: chrono::DateTime<chrono::Utc>) -> Option<String> {
    let meta = host.meta();
    let at = meta.setting(ADMIN_USED).ok().flatten()?;
    let when = chrono::DateTime::parse_from_rfc3339(&at).ok()?;
    if (now - when.with_timezone(&chrono::Utc)).num_days() >= 7 {
        return None;
    }
    let client = meta.setting(ADMIN_CLIENT).ok().flatten()?;
    Some(format!("{} · {}", client_name(&client), ago(&at, now)))
}

/// What one project has of the wiring (step 4).
struct Wiring {
    id: String,
    name: String,
    events: bool,
    roles: bool,
    map: bool,
    release: bool,
}

impl Wiring {
    fn score(&self) -> usize {
        usize::from(self.events)
            + usize::from(self.roles)
            + usize::from(self.map)
            + usize::from(self.release)
    }

    fn wired(&self) -> bool {
        self.roles && self.map && self.release
    }

    /// What is left, in words ("a feature map, a release").
    fn missing(&self) -> String {
        let mut left = Vec::new();
        if !self.roles {
            left.push("users with a role");
        }
        if !self.map {
            left.push("a feature map");
        }
        if !self.release {
            left.push("a recorded release");
        }
        left.join(", ")
    }
}

/// The steps from the stores, at `now`.
///
/// # Errors
/// [`Error::Storage`] when the metadata store cannot be read.
pub fn status<H: Host>(host: &H, now: chrono::DateTime<chrono::Utc>) -> Result<Status, Error> {
    let meta = host.meta();
    let store = |e: openlens_meta::MetaError| Error::Storage(e.to_string());
    let users = meta.users().map_err(store)?;
    let admins: Vec<_> = users.iter().filter(|u| u.role == "admin").collect();
    let password = host.password_login();
    let with_password = admins
        .iter()
        .any(|u| meta.password_of(&u.id).ok().flatten().is_some());
    let account = !admins.is_empty() && (!password || with_password);
    let account_detail = match admins.first() {
        None => None,
        Some(_) if !account => Some("No password yet: set one on My profile".to_owned()),
        Some(u) => Some(u.email.clone()),
    };

    let tokens = meta.api_tokens().map_err(store)?;
    let used = tokens
        .iter()
        .filter_map(|t| t.last_used.as_ref().map(|at| (at, t)))
        .max_by(|a, b| a.0.cmp(b.0));
    let agent_detail = match (&used, tokens.is_empty()) {
        (Some((at, t)), _) => Some(match &t.last_client {
            Some(c) => format!("{} · {}", client_name(c), ago(at, now)),
            None => format!("{} · last call {}", t.label, ago(at, now)),
        }),
        (None, false) => Some("Waiting for the agent…".to_owned()),
        (None, true) => None,
    };

    let events_dir = host.data_dir().join("events");
    let mut projects: Vec<Wiring> = meta
        .projects()
        .map_err(store)?
        .into_iter()
        .map(|p| {
            let events = std::fs::read_dir(events_dir.join(format!("project={}", p.id)))
                .is_ok_and(|mut d| d.next().is_some());
            let roles = meta.role_counts(&p.id).is_ok_and(|r| {
                r.iter()
                    .any(|(role, n)| *n > 0 && role.as_deref().is_some_and(|s| !s.is_empty()))
            });
            let map = meta.feature_map(&p.id).ok().flatten().is_some();
            let release = meta.deploys(&p.id, 0).is_ok_and(|d| !d.is_empty());
            Wiring {
                id: p.id,
                name: p.name,
                events,
                roles,
                map,
                release,
            }
        })
        .collect();
    // The project nearest to wired; the first created on a tie.
    projects.sort_by_key(|w| std::cmp::Reverse(w.score()));
    let best = projects.first();
    let first_app = projects.iter().any(|w| w.events);
    let wired = projects.iter().any(Wiring::wired);
    let install = |w: &Wiring| format!("/p/{}/settings/install", w.id);

    let steps = vec![
        Step {
            key: "account",
            label: "Your admin account",
            done: account,
            detail: account_detail,
            href: if users.is_empty() {
                "/welcome".to_owned()
            } else {
                "/me/sign-in".to_owned()
            },
        },
        Step {
            key: "agent",
            label: "Connect your coding agent",
            done: used.is_some(),
            detail: agent_detail,
            href: "/setup/agent".to_owned(),
        },
        Step {
            key: "first_app",
            label: "First app connected",
            done: first_app,
            detail: match best {
                None => None,
                Some(w) if first_app => Some(w.name.clone()),
                Some(w) => Some(format!("{}: waiting for its first event", w.name)),
            },
            href: best.map_or_else(|| "/setup/agent".to_owned(), install),
        },
        Step {
            key: "wired",
            label: "App wired",
            done: wired,
            detail: best.map(|w| {
                if w.wired() {
                    w.name.clone()
                } else {
                    format!("{}: still {}", w.name, w.missing())
                }
            }),
            href: best.map_or_else(|| "/setup/agent".to_owned(), install),
        },
    ];
    let done = steps.iter().filter(|s| s.done).count();
    Ok(Status {
        total: steps.len(),
        done,
        project: best.map(|w| w.id.clone()),
        admin_token_agent: admin_token_agent(host, now),
        steps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages_read_as_words() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-11-29T12:00:00Z")
            .unwrap_or_default()
            .with_timezone(&chrono::Utc);
        assert_eq!(ago("2026-11-29T11:59:30Z", now), "just now");
        assert_eq!(ago("2026-11-29T11:57:00Z", now), "3 min ago");
        assert_eq!(ago("2026-11-29T09:00:00Z", now), "3 h ago");
        assert_eq!(ago("2026-11-26T12:00:00Z", now), "3 days ago");
        assert_eq!(ago("soon", now), "soon");
    }

    #[test]
    fn clients_read_as_their_name_and_version() {
        assert_eq!(
            client_name("Claude Code/2.1 (openlens-cli/0.9.0)"),
            "Claude Code 2.1"
        );
        assert_eq!(client_name("openlens-cli/0.9.0"), "openlens-cli 0.9.0");
        assert_eq!(client_name("curl"), "curl");
    }

    #[test]
    fn a_wired_project_has_roles_a_map_and_a_release() {
        let mut w = Wiring {
            id: "a".into(),
            name: "Shop".into(),
            events: true,
            roles: true,
            map: false,
            release: false,
        };
        assert!(!w.wired());
        assert_eq!(w.missing(), "a feature map, a recorded release");
        w.map = true;
        w.release = true;
        assert!(w.wired() && w.missing().is_empty());
        assert_eq!(w.score(), 4);
    }
}
