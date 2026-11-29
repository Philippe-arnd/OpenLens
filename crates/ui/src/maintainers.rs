//! Who wires the apps (#841 A): on the admin's *Get started*, two actions
//! (wire an app yourself, or give the apps' maintainers access); the page
//! that invites App maintainers (#844); and a maintainer's own *Get
//! started*, their coding agent then, optional, an app.

use crate::project_settings::setup_step;
use crate::*;

/// The two actions of the admin's step 2: either, then the other.
pub(crate) fn who_wires() -> Markup {
    html! {
        section.card.wide.who-wires aria-labelledby="who-wires-h" {
            h2 #who-wires-h { "Who wires your apps?" }
            p.small { "Do one, then the other if you like: you can wire some apps yourself and let their maintainers wire the others." }
            div.choices {
                a.choice href="/setup/agent" {
                    span.choice-icon aria-hidden="true" { (icon("code")) }
                    b { "Wire an app" }
                    span.small.muted { "You have maintainer access to the app's repository: connect your coding agent, it does the wiring." }
                }
                a.choice href="/setup/maintainers" {
                    span.choice-icon aria-hidden="true" { (icon("users")) }
                    b { "Give app maintainers access to OpenLens" }
                    span.small.muted { "Invite the people who own the apps' code as App maintainers: each connects their own agent with their own token." }
                }
            }
        }
    }
}

/// `/setup/maintainers`: invite an App maintainer. The form posts to the
/// Team's invite (`/users`) with the role set.
pub fn invite_maintainers_page(projects: &[String]) -> Markup {
    layout(
        "Give app maintainers access",
        None,
        html! {
            div.heading { div {
                h1 { (icon("users")) "Give app maintainers access to OpenLens" }
                p.muted { "An App maintainer wires their apps: the app address, host rules, feature map, releases, flags and surveys, with their own coding agent and token. They cannot change alerts, the status page or the team." }
            } }
            form.card.wide.form-card method="post" action="/users" aria-labelledby="invite-m-h" {
                div.section-head { h2 #invite-m-h { "Invite an App maintainer" } }
                input type="hidden" name="role" value="maintainer";
                div.form-grid {
                    label.field { "Email" input type="email" name="email" required maxlength="200"; }
                    label.field { "Name" input type="text" name="name" maxlength="80"; }
                    label.field { "Their projects"
                        input type="text" name="projects" list="project-ids" placeholder="none yet";
                        small { "Comma-separated ids of the apps they wire, or none: they then create their app's project themselves." }
                    }
                }
                datalist #project-ids { @for p in projects { option value=(p) {} } }
                (crate::project_settings::form_foot("Create their login link", html! { "Send it to them: their first sign-in opens their own Get started, where they connect their agent. Their token is shown to them only; you can revoke it in Settings → API tokens." }))
            }
            div.actions { a.btn href="/setup" { "Back to Get started" } }
        },
    )
}

/// What an App maintainer's *Get started* shows.
#[derive(Debug, Default)]
pub struct MaintainerStart<'a> {
    /// Their agent's last call ("Claude Code · last call …"), once it
    /// called.
    pub agent: Option<&'a str>,
    /// Projects they wire.
    pub apps: usize,
}

/// `/setup` for an App maintainer: their agent, then an app (optional).
pub fn maintainer_start_page(v: &MaintainerStart<'_>) -> Markup {
    let agent = SetupStep {
        label: "Connect your coding agent",
        done: v.agent.is_some(),
        required: true,
        href: "/setup/agent".to_owned(),
        detail: v.agent.map(str::to_owned),
        by: None,
    };
    let app = SetupStep {
        label: "Connect an app",
        done: v.apps > 0,
        required: false,
        href: "/setup/app".to_owned(),
        detail: (v.apps > 0).then(|| format!("{} project(s)", v.apps)),
        by: None,
    };
    let next = usize::from(agent.done);
    layout(
        "Get started",
        None,
        html! {
            div.heading { div {
                h1 { "Get started" }
                p.muted { "You are an App maintainer: connect your coding agent, then wire your apps with it. Each step ticks itself when OpenLens sees it done." }
            } }
            section.card.wide.setup aria-label="Get started" {
                div.steps {
                    (setup_step(1, &agent, next == 0))
                    (setup_step(2, &app, next == 1))
                }
            }
            @if v.apps > 0 { div.actions { a.btn href="/projects" { "Your projects" } } }
        },
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_maintainer_starts_with_their_agent_and_an_optional_app() {
        let html = maintainer_start_page(&MaintainerStart::default()).into_string();
        assert!(
            html.contains("Connect your coding agent") && html.contains("href=\"/setup/agent\"")
        );
        assert!(html.contains("Optional") && html.contains("href=\"/setup/app\""));
        let invite = invite_maintainers_page(&["shop".to_owned()]).into_string();
        assert!(invite.contains("name=\"role\" value=\"maintainer\""));
        assert!(invite.contains("action=\"/users\""));
        assert!(
            who_wires()
                .into_string()
                .contains("href=\"/setup/maintainers\"")
        );
    }
}
