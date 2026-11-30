//! Who wires the apps (#841 A): on the admin's *Get started*, two actions
//! (*Wire an app*, or *Create a team member*, #857); the page
//! that invites App maintainers (#844); and the *Get started* of an App
//! maintainer or a viewer (#860): their own steps, then the projects
//! shared with them.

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
                    span.small.muted { "You can open the app's code: connect your coding agent, it does the wiring." }
                }
                a.choice href="/setup/maintainers" {
                    span.choice-icon aria-hidden="true" { (icon("users")) }
                    b { "Create a team member" }
                    span.small.muted { "Invite the people who own the apps' code: each connects their own agent." }
                }
            }
        }
    }
}

/// `/setup/maintainers`: invite an App maintainer. The form posts to the
/// Team's invite (`/users`) with the role set.
pub fn invite_maintainers_page(projects: &[String]) -> Markup {
    layout(
        "Create a team member",
        None,
        html! {
            div.heading { div {
                h1 { (icon("users")) "Create a team member" }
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

/// One project shared with an App maintainer or a viewer (#860 C).
#[derive(Debug, Clone)]
pub struct SharedProject {
    /// Project id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Required setup steps done.
    pub done: usize,
    /// Required setup steps in all.
    pub total: usize,
    /// It received its first event (its Focus board has data).
    pub events: bool,
}

impl SharedProject {
    fn set_up(&self) -> bool {
        self.done >= self.total
    }
}

/// What the *Get started* of an App maintainer or a viewer shows (#860):
/// the admin's look and steps, without what only an admin does.
#[derive(Debug, Default)]
pub struct MemberStart<'a> {
    /// An App maintainer (else a viewer).
    pub maintainer: bool,
    /// Their sign-in exists (a password or a company account).
    pub account: bool,
    /// Their agent's last call ("Claude Code · last call …"), once it
    /// called (maintainers).
    pub agent: Option<&'a str>,
    /// The projects shared with them, with their setup.
    pub projects: &'a [SharedProject],
}

/// *Projects shared with you*: each project with the person's role on it
/// and its setup state; maintainers follow its *Setup progress*, viewers
/// open its Focus board once it has data.
fn shared_card(v: &MemberStart<'_>) -> Markup {
    let role = if v.maintainer {
        "App maintainer"
    } else {
        "Viewer"
    };
    html! {
        section.card.wide aria-labelledby="shared-h" {
            div.section-head { h2 #shared-h { (icon("layers")) "Projects shared with you" } }
            @if v.projects.is_empty() {
                p { "No project shared with you yet: ask an admin." }
                @if v.maintainer {
                    div.actions { a.btn.primary href="/setup/app" { (icon("plus")) "Connect an app" } }
                }
            } @else {
                ul.plain-list.shared-projects {
                    @for p in v.projects {
                        @let id = url_enc(&p.id);
                        li {
                            img.picon src={ "/p/" (id) "/icon" } alt="" width="24" height="24";
                            b { (p.name) }
                            span.muted.small { " · " (role) " · " }
                            @if p.set_up() {
                                span.status.good { "Set up" }
                            } @else if v.maintainer {
                                a href={ "/p/" (id) "/setup" } { (p.done) " of " (p.total) " steps" }
                            } @else {
                                span.status { (p.done) " of " (p.total) " steps" }
                            }
                            " "
                            @if p.events {
                                a.btn.sm href={ "/p/" (id) } { "Focus board" }
                            } @else {
                                span.muted.small { "Waiting for its first events" }
                            }
                        }
                    }
                }
                // #860 B: a maintainer can still connect a new app.
                @if v.maintainer {
                    div.actions { a.btn href="/setup/app" { (icon("plus")) "Connect another app" } }
                }
            }
        }
    }
}

/// `/setup` for an App maintainer or a viewer (#860): the admin's *Get
/// started* with their own steps (their sign-in; a maintainer's coding
/// agent and, optional, an app), then the projects shared with them. No
/// *Create a team member*, no instance-level step.
pub fn member_start_page(v: &MemberStart<'_>) -> Markup {
    let mut steps = vec![SetupStep {
        label: "Your account",
        done: v.account,
        required: true,
        href: if v.account {
            "/me/sign-in"
        } else {
            "/welcome/account"
        }
        .to_owned(),
        detail: None,
        by: None,
    }];
    if v.maintainer {
        steps.push(SetupStep {
            label: "Connect your coding agent",
            done: v.agent.is_some(),
            required: true,
            href: "/setup/agent".to_owned(),
            detail: v.agent.map(str::to_owned),
            by: None,
        });
        steps.push(SetupStep {
            label: "Connect an app",
            done: !v.projects.is_empty(),
            required: false,
            href: "/setup/app".to_owned(),
            detail: (!v.projects.is_empty())
                .then(|| "Your admin may have wired your apps already: see below".to_owned()),
            by: None,
        });
    }
    let req: Vec<&SetupStep> = steps.iter().filter(|s| s.required).collect();
    let (done, total) = (req.iter().filter(|s| s.done).count(), req.len());
    let first_todo = steps.iter().position(|s| !s.done);
    let all_set = req.iter().all(|s| s.done)
        && !v.projects.is_empty()
        && v.projects.iter().all(SharedProject::set_up);
    let intro = if v.maintainer {
        "You are an App maintainer: your sign-in, your coding agent, then your apps. Each step ticks itself when OpenLens sees it done."
    } else {
        "You are a viewer: your sign-in, then the projects shared with you."
    };
    layout(
        "Get started",
        None,
        html! {
            div.heading { div {
                h1 { "Get started" }
                p.muted { (intro) }
            } }
            section.card.wide.setup aria-label="Get started" {
                div.setup-head {
                    div.section-head {
                        h2 { (icon("spark")) (if done == total { "Set up" } else { "Get started" }) }
                        span.muted.num { (done) " of " (total) " done" }
                    }
                    (crate::project_settings::progress_bar(done, total, &format!("{done} of {total} steps done")))
                }
                div.steps {
                    @for (i, st) in steps.iter().enumerate() { (setup_step(i + 1, st, first_todo == Some(i))) }
                }
            }
            (shared_card(v))
            @if all_set {
                div.actions {
                    @match v.projects {
                        [one] => { a.btn.primary href={ "/p/" (url_enc(&one.id)) } { (icon("board")) "Go to the Focus board" } }
                        _ => { a.btn.primary href="/projects" { "Your projects" } }
                    }
                }
            }
        },
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn shop(done: usize, events: bool) -> SharedProject {
        SharedProject {
            id: "shop".into(),
            name: "Shop".into(),
            done,
            total: 5,
            events,
        }
    }

    /// #860: a maintainer's *Get started* has their agent and an optional
    /// app, never *Create a team member*; a viewer's has neither, only
    /// the projects shared with them; once every project is set up it
    /// ends on the Focus board.
    #[test]
    fn a_member_starts_with_their_own_steps_and_their_projects() {
        let projects = [shop(2, true)];
        let m = MemberStart {
            maintainer: true,
            account: true,
            agent: None,
            projects: &projects,
        };
        let html = member_start_page(&m).into_string();
        assert!(
            html.contains("Connect your coding agent") && html.contains("href=\"/setup/agent\"")
        );
        assert!(html.contains("Optional") && html.contains("href=\"/setup/app\""));
        assert!(!html.contains("Create a team member") && !html.contains("/setup/maintainers"));
        assert!(
            html.contains("Projects shared with you") && html.contains("href=\"/p/shop/setup\"")
        );
        let viewer = MemberStart {
            maintainer: false,
            ..m
        };
        let html = member_start_page(&viewer).into_string();
        assert!(!html.contains("/setup/agent") && !html.contains("/setup/app"));
        assert!(html.contains("Shop") && !html.contains("href=\"/p/shop/setup\""));
        assert!(!html.contains("Go to the Focus board"));
        let done = [shop(5, true)];
        let set_up = MemberStart {
            projects: &done,
            ..viewer
        };
        assert!(
            member_start_page(&set_up)
                .into_string()
                .contains("Go to the Focus board")
        );
        let none = MemberStart {
            projects: &[],
            ..viewer
        };
        assert!(
            member_start_page(&none)
                .into_string()
                .contains("No project shared with you yet")
        );
        let invite = invite_maintainers_page(&["shop".to_owned()]).into_string();
        assert!(invite.contains("name=\"role\" value=\"maintainer\""));
        assert!(invite.contains("action=\"/users\""));
        let choices = who_wires().into_string();
        assert!(
            choices.contains("href=\"/setup/maintainers\"")
                && choices.contains("Create a team member")
        );
    }
}
