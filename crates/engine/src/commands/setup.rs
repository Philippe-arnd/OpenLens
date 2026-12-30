//! *Get started* (#777): the instance's first setup as four required
//! steps, from facts the stores already hold. From the first admin account
//! to one app wired: the dashboard's card, `/setup` and `/setup/agent`
//! render it; it never computes a board or scans events.
//!
//! 1. *Your admin account*: an admin exists (with a password while
//!    password sign-in is on).
//! 2. *Connect your coding agent*: an API token has been used.
//! 3. *First app connected*: a project has received an event.
//! 4. *App wired*: one project has persons with a role, or people who sign
//!    in and are measured anonymously (#1236), a feature map and
//!    a release tagged by the SDK (#864). The project's own setup card (#403) takes over
//!    from there, so the two never list the same step.
//!
//! Each project's checklist (#799, [`checklist`]) is the single source of
//! its steps, with who does each: the card, `verify`, `onboarding` and the
//! *Setup progress* page read it. What the agent did on a project, and
//! its status lines, are [`activity`]'s (#805).

use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};

pub mod activity;
pub mod arrivals;
mod checklist;
pub use activity::{Activity, GetActivity, Note, project_activity};
pub use arrivals::{Arrivals, Arrived, FeaturesSeen, GetArrivals};
pub use checklist::{By, ProjectSetup, ProjectStep, RELEASE_SEEN, with_map_coverage};

/// The settings where the server keeps the admin token's last client and
/// use, when a client named itself (#778).
pub const ADMIN_CLIENT: &str = "admin_token_last_client";
/// See [`ADMIN_CLIENT`] (RFC 3339).
pub const ADMIN_USED: &str = "admin_token_last_used";

/// The input of `setup.status`: the setup is the instance's; `project`
/// adds what that project's feature map covers to its checklist (#799).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StatusInput {
    /// The project whose map to measure.
    #[serde(default)]
    pub project: Option<String>,
}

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
    /// one and when, for the warning. An admin of every project's only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub admin_token_agent: Option<String>,
    /// The checklist of each project the caller may see (#779, #799).
    pub projects: Vec<ProjectSetup>,
    /// The *Setup progress* page of the project nearest to wired, where
    /// the agent sends its user to follow along (#799).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub watch_url: Option<String>,
    /// An API token was used in the last 10 minutes: an agent is at work.
    pub agent_active: bool,
    /// What to do next; none once one app is wired (#779).
    pub next: Option<Next>,
    /// What to propose to the user next, only what is not on yet, in a
    /// fixed order (#779).
    pub suggestions: Vec<Suggestion>,
    /// The approval requests waiting for a person, in the projects the
    /// caller may see (#804): send your user to each `approve_at`.
    pub waiting_on_human: Vec<super::approvals::Waiting>,
    /// The projects whose requests could not be read: some may wait there.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub waiting_unread: Vec<String>,
}

/// Where a step is explained: the tool that does or checks it, and the
/// step of the wiring guide (`/agents.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct How {
    /// The MCP tool.
    pub tool: &'static str,
    /// The guide's step.
    pub section: &'static str,
}

/// The next step, in one sentence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Next {
    /// The step's key (an instance or a project step).
    pub key: &'static str,
    /// The project it is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// What to do.
    #[serde(rename = "do")]
    pub what: &'static str,
    /// The tool that does or checks it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<&'static str>,
}

/// A feature to propose to the user (#779).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Suggestion {
    /// Stable key.
    pub key: &'static str,
    /// Why it is worth it, in one sentence.
    pub why: &'static str,
    /// The MCP tool that turns it on, when an agent can.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<&'static str>,
    /// The MCP profile that tool is in, when not the default one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<&'static str>,
    /// It sends messages outside, makes something public or needs a
    /// secret: propose it to the user and wait for the answer, never turn
    /// it on alone.
    pub needs_operator: bool,
}

/// What the host knows of its own configuration (#779): the parts of the
/// setup that are environment variables or install-wide settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InstanceFacts {
    /// Email can be sent (SMTP).
    pub smtp: bool,
    /// The S3 copy is configured.
    pub s3: bool,
    /// Ask has a model.
    pub ai: bool,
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
    // Anyone signed in or any token: the projects are the caller's
    // (`Caller::projects`, #779); the dashboard shows the card to admins
    // of every project only.
    const ACCESS: Access = Access::Signed;
    type Input = StatusInput;
    type Output = Status;

    async fn run<H: Host>(host: &H, caller: &Caller, i: StatusInput) -> Result<Status, Error> {
        let mut s = status(host, caller, chrono::Utc::now())?;
        if let Some(p) = i.project.as_deref()
            && let Some(ps) = s.projects.iter_mut().find(|ps| ps.id == p)
        {
            with_map_coverage(host, ps).await;
        }
        Ok(s)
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

/// What one project has of the wiring (step 4) and of its setup.
struct Wiring {
    id: String,
    name: String,
    f: checklist::Facts,
}

/// The wiring steps of a project, in the order the agent does them and
/// the checklist lists them (#857): it pushes the map before the first
/// page load is confirmed, and the roles come with the events.
const PROJECT_STEPS: [(&str, How, &str); 4] = [
    (
        "map",
        How {
            tool: "push_feature_map",
            section: "4. Feature map",
        },
        "Write openlens.features.yaml (features, entry points, success events, roles), lint it and push it.",
    ),
    (
        "events",
        How {
            tool: "verify",
            section: "2. SDK",
        },
        "Add the SDK to the app and load a page: the first event shows the project is connected.",
    ),
    (
        "roles",
        How {
            tool: "verify",
            section: "3. Identify",
        },
        "Call openlens.identify(user.id, { role }) with the app's real role field, in the anonymous mode too: it then sends neither, only that somebody is signed in.",
    ),
    (
        "release",
        How {
            tool: "verify",
            section: "2. SDK",
        },
        "Pass the app's release (git SHA or version, from the build) to the SDK, deploy and load a page: each event then carries it, and releases are compared from that.",
    ),
];

impl Wiring {
    fn score(&self) -> usize {
        ["events", "roles", "map", "release"]
            .into_iter()
            .filter(|k| self.done(k))
            .count()
    }

    fn done(&self, key: &str) -> bool {
        match key {
            "events" => self.f.events,
            "roles" => self.f.people(),
            "map" => self.f.map_version.is_some(),
            _ => self.f.release,
        }
    }

    fn setup(&self) -> ProjectSetup {
        checklist::checklist(&self.id, &self.name, &self.f)
    }

    fn wired(&self) -> bool {
        self.done("roles") && self.done("map") && self.done("release")
    }

    /// What is left, in words ("a feature map, a release").
    fn missing(&self) -> String {
        let mut left = Vec::new();
        if !self.done("roles") {
            left.push("users with a role");
        }
        if !self.done("map") {
            left.push("a feature map");
        }
        if !self.done("release") {
            left.push("a release tagged by the SDK");
        }
        left.join(", ")
    }
}

/// The steps from the stores, at `now`. Any token may ask, so whose
/// account it is and which tokens are used are said to an admin of every
/// project only.
///
/// # Errors
/// [`Error::Storage`] when the metadata store cannot be read.
pub fn status<H: Host>(
    host: &H,
    caller: &Caller,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<Status, Error> {
    let meta = host.meta();
    let store = |e: openlens_meta::MetaError| Error::Storage(e.to_string());
    let users = meta.users().map_err(store)?;
    let admins: Vec<_> = users.iter().filter(|u| u.role == "admin").collect();
    let password = host.password_login();
    let with_password = admins
        .iter()
        .any(|u| meta.password_of(&u.id).ok().flatten().is_some());
    let account = !admins.is_empty() && (!password || with_password);
    let account_detail = admins.first().filter(|_| caller.admin).map(|u| {
        if account {
            u.email.clone()
        } else {
            "No password yet: set one on My profile".to_owned()
        }
    });

    let tokens = meta.api_tokens().map_err(store)?;
    let used = tokens
        .iter()
        .filter_map(|t| t.last_used.as_ref().map(|at| (at, t)))
        .max_by(|a, b| a.0.cmp(b.0));
    let agent_active = used.is_some_and(|(at, _)| {
        chrono::DateTime::parse_from_rfc3339(at)
            .is_ok_and(|t| now - t.with_timezone(&chrono::Utc) < chrono::Duration::minutes(10))
    });
    let agent_detail = match (&used, tokens.is_empty()) {
        (Some((at, _)), _) if !caller.admin => Some(format!("last call {}", ago(at, now))),
        (Some((at, t)), _) => Some(match &t.last_client {
            Some(c) => format!("{} · {}", client_name(c), ago(at, now)),
            None => format!("{} · last call {}", t.label, ago(at, now)),
        }),
        (None, false) => Some("Waiting for the agent…".to_owned()),
        (None, true) => None,
    };

    let mut projects: Vec<Wiring> = meta
        .projects()
        .map_err(store)?
        .into_iter()
        .filter(|p| caller.may_see(&p.id))
        .map(|p| Wiring {
            f: checklist::facts(host, &p.id),
            id: p.id,
            name: p.name,
        })
        .collect();
    // The project nearest to wired; the first created on a tie.
    projects.sort_by_key(|w| std::cmp::Reverse(w.score()));
    let best = projects.first();
    let first_app = projects.iter().any(|w| w.f.events);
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
            // #841: before any project, the person names the app and its
            // addresses first (*Connect an app*), then hands it over.
            href: best.map_or_else(|| "/setup/app".to_owned(), install),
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
            // #841: before any project, the person names the app and its
            // addresses first (*Connect an app*), then hands it over.
            href: best.map_or_else(|| "/setup/app".to_owned(), install),
        },
    ];
    let done = steps.iter().filter(|s| s.done).count();
    let next = next_step(&steps, best);
    let suggestions = best.map_or_else(Vec::new, |w| suggestions(host, w));
    let ids: Vec<&str> = projects.iter().map(|w| w.id.as_str()).collect();
    let (waiting_on_human, waiting_unread) =
        super::approvals::waiting(meta, caller, &ids, now.timestamp());
    Ok(Status {
        total: steps.len(),
        done,
        project: best.map(|w| w.id.clone()),
        admin_token_agent: caller.admin.then(|| admin_token_agent(host, now)).flatten(),
        projects: projects.iter().map(Wiring::setup).collect(),
        watch_url: best.map(|w| format!("/p/{}/setup", w.id)),
        agent_active,
        next,
        suggestions,
        waiting_on_human,
        waiting_unread,
        steps,
    })
}

/// The checklist of one project (#799): the project's setup card and its
/// *Setup progress* page. `None` when there is no such project.
///
/// # Errors
/// [`Error::Storage`] when the metadata store cannot be read.
pub fn project_setup<H: Host>(host: &H, project: &str) -> Result<Option<ProjectSetup>, Error> {
    let p = host
        .meta()
        .project(project)
        .map_err(|e| Error::Storage(e.to_string()))?;
    Ok(p.map(|p| checklist::checklist(&p.id, &p.name, &checklist::facts(host, &p.id))))
}

/// The first step not done: an instance step, then the nearest project's
/// own steps; none once an app is wired.
fn next_step(steps: &[Step], best: Option<&Wiring>) -> Option<Next> {
    let todo = |key| steps.iter().any(|s| s.key == key && !s.done);
    if todo("account") {
        return Some(Next {
            key: "account",
            project: None,
            what: "Ask your user to open OpenLens, sign in with the admin token and create their admin account on the Welcome page.",
            tool: None,
        });
    }
    if todo("agent") {
        return Some(Next {
            key: "agent",
            project: None,
            what: "Use an API token: your user makes one on Get started → Connect your coding agent.",
            tool: None,
        });
    }
    let Some(w) = best else {
        return Some(Next {
            key: "first_app",
            project: None,
            what: "Create the project for this app (init), then add the SDK. An app that already ships the SDK (`openlens.init`, `VITE_OPENLENS_KEY`) is a re-wire, for example after a reinstall: create the project, replace the key with the new one and redeploy (the key is set at build time, so rebuild).",
            tool: Some("init"),
        });
    };
    if w.wired() {
        return None;
    }
    PROJECT_STEPS
        .iter()
        .find(|(key, _, _)| !w.done(key))
        .map(|&(key, how, what)| Next {
            key,
            project: Some(w.id.clone()),
            what,
            tool: Some(how.tool),
        })
}

/// What to propose next for project `w`, only what is not on, in this
/// order.
fn suggestions<H: Host>(host: &H, w: &Wiring) -> Vec<Suggestion> {
    let meta = host.meta();
    let facts = w.f.instance;
    let maps = w.f.source_maps;
    // Alerts are proposed once for the instance (#800): an instance
    // channel serves every project that inherits it.
    let alerts = w.f.alerts || super::alert_channels::instance_has_channel(meta);
    let status_page = super::status_page::load(meta, &w.id).is_ok_and(|s| s.enabled);
    let flags = meta.flags(&w.id).is_ok_and(|f| !f.is_empty());
    // The browser asks no question to people measured anonymously (#1236):
    // nothing to propose while there is nobody else.
    let nobody_to_ask = w.f.anonymous_since.is_some() && !w.f.roles;
    let surveys = nobody_to_ask || meta.surveys(&w.id).is_ok_and(|s| !s.is_empty());
    let mood = nobody_to_ask || w.f.mood;
    let s = |key, why, tool, profile, needs_operator| Suggestion {
        key,
        why,
        tool,
        profile,
        needs_operator,
    };
    [
        // First: the best moment to choose is while the agent and its
        // owner are talking (#1142).
        (
            w.f.rules_settled(),
            s(
                "rules",
                "Agree with your user on what deserves an alert, and propose an answer to each question from the drafts (`view: drafts`): when is the app used, and when is silence normal? After how long is silence a problem? Which actions must never fail? Who is told, where, and what may wait? Without an answer, a draft stays a draft; if they want none, record it (`action: decline`).",
                Some("alert_rules"),
                None,
                true,
            ),
        ),
        (
            w.f.deploys,
            s(
                "release_step",
                "Optional: each deploy recorded with its time and commit range, for release notes and the GitHub write-back (releases are already compared from the SDK's release).",
                Some("rotate_deploy_hook"),
                None,
                false,
            ),
        ),
        (
            maps,
            s(
                "source_maps",
                "Errors show the original file and line instead of minified code.",
                Some("record_release"),
                None,
                false,
            ),
        ),
        (
            flags,
            s(
                "flags",
                "Ship the next risky change to 10 % of users first.",
                Some("set_flag"),
                None,
                false,
            ),
        ),
        (
            surveys,
            s(
                "survey",
                "Ask one question right after the main success event, to learn why users stay.",
                Some("set_survey"),
                None,
                false,
            ),
        ),
        (
            mood,
            s(
                "mood",
                "Ask users how it is going, in one tap, at most once a month each (the mood check): a person approves it, since users see it.",
                Some("request_approval"),
                None,
                true,
            ),
        ),
        (
            alerts,
            s(
                "alerts",
                "Know when an app is down or an alert rule fires: one alert channel for the instance serves every project.",
                Some("set_alerts"),
                Some("ops"),
                true,
            ),
        ),
        (
            status_page,
            s(
                "status_page",
                "A public page that shows users whether the app is up.",
                Some("set_status_page"),
                Some("ops"),
                true,
            ),
        ),
        (
            facts.s3,
            s(
                "backups",
                "A second copy of the data on S3-compatible storage.",
                None,
                None,
                true,
            ),
        ),
        (
            facts.smtp,
            s(
                "email",
                "The weekly digest by email, and sign-in links for the team.",
                None,
                None,
                true,
            ),
        ),
        (
            facts.ai,
            s(
                "ask",
                "Ask, the chat that answers product questions from the numbers.",
                None,
                None,
                true,
            ),
        ),
    ]
    .into_iter()
    .filter(|(on, _)| !on)
    .map(|(_, s)| s)
    .collect()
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

    fn wiring(events: bool, roles: bool, map: bool, release: bool) -> Wiring {
        Wiring {
            id: "a".into(),
            name: "Shop".into(),
            f: checklist::Facts {
                events,
                roles,
                map_version: map.then_some(1),
                release,
                ..checklist::Facts::default()
            },
        }
    }

    fn steps(done: &[&'static str]) -> Vec<Step> {
        ["account", "agent", "first_app", "wired"]
            .into_iter()
            .map(|key| Step {
                key,
                label: key,
                done: done.contains(&key),
                detail: None,
                href: String::new(),
            })
            .collect()
    }

    /// The next step follows the card, then the project's own steps (#779).
    #[test]
    fn the_next_step_is_the_first_not_done() {
        let next =
            |done: &[&'static str], w: Option<&Wiring>| next_step(&steps(done), w).map(|n| n.key);
        assert_eq!(next(&[], None), Some("account"));
        assert_eq!(next(&["account"], None), Some("agent"));
        assert_eq!(next(&["account", "agent"], None), Some("first_app"));
        let w = wiring(true, false, true, false);
        assert_eq!(
            next(&["account", "agent", "first_app"], Some(&w)),
            Some("roles")
        );
        let n = next_step(&steps(&["account", "agent", "first_app"]), Some(&w));
        assert_eq!(
            n.as_ref().map(|n| (n.project.as_deref(), n.tool)),
            Some((Some("a"), Some("verify")))
        );
        let wired = wiring(true, true, true, true);
        assert_eq!(
            next(&["account", "agent", "first_app", "wired"], Some(&wired)),
            None
        );
        // #1236: people measured anonymously have no role to send.
        let mut anonymous = wiring(true, false, true, true);
        assert_eq!(anonymous.missing(), "users with a role");
        anonymous.f.anonymous_since = Some(0);
        assert!(anonymous.wired() && anonymous.missing().is_empty());
        assert_eq!(
            next(&["account", "agent", "first_app"], Some(&anonymous)),
            None
        );
        let s = wiring(true, false, true, false).setup();
        let how = |key: &str| {
            s.steps
                .iter()
                .find(|st| st.key == key)
                .and_then(|st| st.how)
        };
        assert!(
            how("events").is_none() && how("roles").is_some_and(|h| h.section == "3. Identify")
        );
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
        let mut w = wiring(true, true, false, false);
        assert!(!w.wired());
        assert_eq!(w.missing(), "a feature map, a release tagged by the SDK");
        w.f.map_version = Some(1);
        w.f.release = true;
        assert!(w.wired() && w.missing().is_empty());
        assert_eq!(w.score(), 4);
    }
}
