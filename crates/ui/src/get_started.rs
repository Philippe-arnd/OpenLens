//! *Get started* (#777): the instance's first setup as one card with a
//! progress bar and four numbered steps (the #403 setup component), a
//! compact line atop the projects and the Focus board while it is not
//! done, and `/setup/agent`, which makes the coding agent's token and
//! shows what to paste into the agent.

use openlens_engine::commands::setup::Status;

use crate::project_settings::{progress_bar, setup_step};
use crate::*;

fn steps_of(s: &Status) -> Vec<SetupStep> {
    s.steps
        .iter()
        .map(|st| SetupStep {
            label: st.label,
            done: st.done,
            required: true,
            href: st.href.clone(),
            detail: st.detail.clone(),
            by: None,
        })
        .collect()
}

/// The warning when an agent holds the admin token (#778): the one nudge
/// away from the super-token. `who`: the client and when.
pub fn admin_token_warning(who: &str) -> Markup {
    html! {
        p.alert role="alert" {
            "An agent uses the admin token (" (who) "): create an agent token on "
            a href="/setup/agent" { "Get started" }
            ", and change the admin token if it was pasted into a chat or a file."
        }
    }
}

/// The card: "Get started · n of 4" with its steps, or one "Set up" line
/// once every step is done (the project's own card takes over then).
pub fn get_started_card(s: &Status) -> Markup {
    html! {
        @if let Some(who) = &s.admin_token_agent { (admin_token_warning(who)) }
        (steps_card(s))
    }
}

/// "2 waiting for you": the approval requests of the agent (#804),
/// linking to the first one's *Setup progress*; nothing when none waits.
fn waiting_line(s: &Status) -> Markup {
    html! {
        @if let Some(first) = s.waiting_on_human.first() {
            p.small {
                a href=(first.approve_at) { (s.waiting_on_human.len()) " waiting for you" }
                ": changes your agent prepared, to approve or decline."
            }
        }
        @if !s.waiting_unread.is_empty() {
            p.small { "The approval requests of " (s.waiting_unread.join(", ")) " could not be read now: some may be waiting." }
        }
    }
}

fn steps_card(s: &Status) -> Markup {
    if s.complete() {
        return html! {
            section.card.wide.setup aria-label="Get started" {
                div.setup-head {
                    div.section-head {
                        h2 { (icon("task")) "Set up" }
                        span.muted { "Your account, your agent and a wired app. Each project's Settings track the rest." }
                    }
                    (waiting_line(s))
                }
            }
        };
    }
    let steps = steps_of(s);
    let first_todo = steps.iter().position(|st| !st.done);
    html! {
        section.card.wide.setup aria-label="Get started" {
            div.setup-head {
                div.section-head {
                    h2 { (icon("spark")) "Get started" }
                    span.muted.num { (s.done) " of " (s.total) " done" }
                }
                (progress_bar(s.done, s.total, &format!("{} of {} steps done", s.done, s.total)))
                @if let Some(w) = &s.watch_url {
                    p.small { "Follow what your agent does, step by step: " a href=(w) { "Setup progress" } "." }
                }
                (waiting_line(s))
            }
            div.steps {
                @for (i, st) in steps.iter().enumerate() { (setup_step(i + 1, st, first_todo == Some(i))) }
            }
        }
    }
}

/// The compact line, for admins, while the setup is not done; nothing
/// once it is.
pub fn get_started_line(s: &Status) -> Markup {
    get_started_counts(Some((s.done, s.total)))
}

/// [`get_started_line`] from its counts (the Focus board keeps only them).
pub(crate) fn get_started_counts(counts: Option<(usize, usize)>) -> Markup {
    let Some((done, total)) = counts.filter(|(d, t)| d < t) else {
        return html! {};
    };
    html! {
        a.card.get-started-line href="/setup" {
            b { "Get started" }
            span.muted.num { (done) " of " (total) }
            (progress_bar(done, total, &format!("{done} of {total} steps done")))
            span.btn.sm { "Continue" }
        }
    }
}

/// `/setup` and `/` before the first project: the card alone.
pub fn get_started_page(s: &Status) -> Markup {
    layout(
        "Get started",
        None,
        html! {
            div.heading { div {
                h1 { "Get started" }
                p.muted { "Four steps from this first login to an app your coding agent has wired. Each one ticks itself when OpenLens sees it done." }
            } }
            (get_started_card(s))
            // #841: the admin wires apps, or lets their maintainers do it.
            @if !s.complete() { (crate::maintainers::who_wires()) }
        },
    )
}

/// What `/setup/agent` shows.
#[derive(Debug, Default)]
pub struct AgentSetup<'a> {
    /// This server's public address (`https://analytics.example.com`).
    pub url: &'a str,
    /// The token just made: shown once, on the answer to the POST (or to
    /// `/welcome`, which makes it with the account).
    pub token: Option<&'a str>,
    /// Where step 2 stands ("Claude Code 2.1 · just now").
    pub state: Option<&'a str>,
    /// Step 2 is done: the same `setup.status` as the MCP `onboarding`.
    pub connected: bool,
    /// A token exists and none has been used yet: the page waits for the
    /// agent.
    pub waiting: bool,
    /// The form for another token was asked for.
    pub new: bool,
    /// Why the token could not be made.
    pub error: Option<&'a str>,
    /// The *Setup progress* page of the project nearest to wired
    /// (`/p/{id}/setup`), once a project exists.
    pub watch: Option<&'a str>,
    /// The reader is an App maintainer (#841, #844): the token is theirs,
    /// limited to their projects.
    pub maintainer: bool,
}

impl AgentSetup<'_> {
    /// The page refreshes itself (#799): it waits for the agent's first
    /// call and holds no token, form or error that a reload would wipe.
    #[must_use]
    pub fn refreshes(&self) -> bool {
        self.waiting && !self.connected && self.token.is_none() && !self.new && self.error.is_none()
    }
}

/// Where the human follows the setup once the agent is connected and
/// before it created a project: the Get started card. Once a project
/// exists, its *Setup progress* page (#805).
pub const SETUP_PROGRESS: &str = "/setup";

/// The MCP command for Claude Code, with this server and `token`: MCP
/// over HTTP (#780), nothing to install.
#[must_use]
pub fn mcp_add_command(url: &str, token: &str) -> String {
    format!(
        "claude mcp add --transport http openlens {url}/mcp --header \"Authorization: Bearer {token}\""
    )
}

/// The prompt to paste into the agent (#841): it does not assume the
/// agent was opened in the app's repository.
#[must_use]
pub fn agent_prompt(url: &str) -> String {
    format!(
        "Wire an app to OpenLens at {url}. If you are in the app's repository, wire that app; if the workspace holds several apps, or none, ask me which app and where its code is first. Start with the MCP tool `onboarding`, then `guide` (or {url}/agents.md), and tell me what you could not do."
    )
}

/// The prompt for a project the person already created (#841, step 3):
/// it names the project, so the agent wires it instead of making another
/// one, and the addresses the person gave with their environment.
#[must_use]
pub fn project_prompt(url: &str, id: &str, name: &str, hosts: &[(String, String)]) -> String {
    let served = if hosts.is_empty() {
        String::new()
    } else {
        let list: Vec<String> = hosts.iter().map(|(u, e)| format!("{u} ({e})")).collect();
        format!(", served at {}", list.join(", "))
    };
    format!(
        "Wire the app {name}{served} to OpenLens at {url}: its project `{id}` already exists, so do not create another one (no `init`); its address and host rules are set. Find the app's code (ask me where it is if you are not in its repository). Start with the MCP tool `onboarding` with project `{id}`, then `guide` (or {url}/agents.md), and tell me what you could not do."
    )
}

/// The one block to paste into the coding agent (#799): the MCP
/// connection over HTTP with `token`, then the prompt.
#[must_use]
pub fn agent_block(url: &str, token: &str) -> String {
    format!(
        "Add the OpenLens MCP server, then wire an app.\n\n\
         1. Add the MCP server (MCP over HTTP, nothing to install). In Claude Code, run:\n\
         {cmd}\n\
         In another client, add an HTTP MCP server named openlens at {url}/mcp with the header \"Authorization: Bearer {token}\".\n\
         If its tools do not show up yet, ask me to reload the MCP servers (in Claude Code: /mcp), then go on.\n\n\
         2. {prompt}",
        cmd = mcp_add_command(url, token),
        prompt = agent_prompt(url),
    )
}

/// The block, selected whole by one click (`user-select: all`); with the
/// real token, a Copy button too (D-135), which the script reveals.
fn paste_block(url: &str, token: &str, copy: bool) -> Markup {
    html! {
        pre.snippet id=[copy.then_some("agent-block")] aria-label="The block to paste into your coding agent" { code { (agent_block(url, token)) } }
        @if copy { (crate::copy_button::button("agent-block")) (crate::copy_button::script()) }
        p.small.muted { "Click the block to select all of it, then copy it (Ctrl+C, or ⌘C on a Mac) and paste it into your coding agent." }
    }
}

fn agent_token_form(maintainer: bool) -> Markup {
    html! {
        form.card.wide.form-card method="post" action="/setup/agent" aria-labelledby="agent-token-h" {
            div.section-head { h2 #agent-token-h { (icon("code")) "Create the agent token" } }
            div.form-grid {
                label.field { "Label" input type="text" name="label" value="coding agent" maxlength="100" required; small { "Shown in Settings → API tokens, never the token itself." } }
            }
            @if maintainer {
                (crate::project_settings::form_foot("Create the agent token", html! { "Your own " code { "write" } " token, for your projects (and the ones your agent creates), shown once in the block to paste." }))
            } @else {
                (crate::project_settings::form_foot("Create the agent token", html! { "A " code { "write" } " token for every project, shown once in the block to paste." }))
            }
        }
    }
}

/// `/setup/agent`: the agent's token in one block to paste, then the wait
/// for its first call (the page refreshes itself), then the connected
/// screen.
pub fn setup_agent(v: &AgentSetup<'_>) -> Markup {
    let connected = v.connected && v.token.is_none() && !v.new;
    let title = if connected {
        "Your coding agent is connected"
    } else {
        "Connect your coding agent"
    };
    layout(
        title,
        None,
        html! {
            div.heading { div {
                h1 { (icon("code")) (title) }
                p.muted { "Your coding agent wires each app: it creates the project, adds the SDK with roles, writes the feature map and records releases. It needs its own token, never the admin token." }
            } }
            @if let Some(e) = v.error { p.alert role="alert" { (e) } }
            @if let Some(t) = v.token {
                section.card.wide aria-labelledby="agent-paste-h" {
                    h2.mint id="agent-paste-h" { (icon("task")) "Paste this into your coding agent" }
                    p { "It holds the agent's token: copy it now, it is stored hashed and will not be shown again. The token may create projects and wire them (" code { "write" } "), not manage the team; revoke it in Settings → API tokens." }
                    (paste_block(v.url, t, true))
                    div.actions { a.btn.primary href="/setup/agent" { "I pasted it: wait for the agent" } }
                    p.small.muted { "The next page checks every 5 seconds and changes on its own once the agent is connected." }
                }
            } @else if connected {
                section.card.wide aria-label="Agent" {
                    p { span.status.good { "Connected" } " " (v.state.unwrap_or_default()) }
                    p { "Your agent now creates the project and wires the app. Each step ticks itself on Get started as OpenLens sees it, and the agent asks you when it needs you." }
                    div.actions {
                        @match v.watch {
                            Some(w) => { a.btn.primary href=(w) { "See the setup progress" } a.btn href="/setup/app" { "Connect another app" } }
                            None => { a.btn.primary href="/setup/app" { "Connect an app" } a.btn href=(SETUP_PROGRESS) { "Back to Get started" } }
                        }
                        a.btn href="/setup/agent?new=1" { "Connect another agent" }
                    }
                }
            } @else if v.waiting && !v.new {
                section.card.wide aria-label="Agent" {
                    p { span.status { "Waiting" } " Waiting for the agent's first call. This page checks every 5 seconds and changes on its own once the agent is connected." }
                    p.small { "The agent connects with its first MCP call, once you pasted the block. The token was shown once: lost it? " a href="/setup/agent?new=1" { "Create another token" } "." }
                    div.actions { a.btn href="/setup" { "Back to Get started" } }
                }
            } @else {
                (agent_token_form(v.maintainer))
                section.card.wide aria-labelledby="agent-paste-h" {
                    h2 #agent-paste-h { (icon("copy")) "What you will paste" }
                    p.small { "One block for your coding agent: the MCP connection with its token, then the prompt. The token is filled in once it is made." }
                    (paste_block(v.url, "<the agent token>", false))
                }
            }
            section.card.wide aria-labelledby="agent-ci-h" {
                h2 #agent-ci-h { (icon("release")) "Later, in the app's CI" }
                p.small { "Recording releases, uploading source maps and checking the map against the code use " code { "openlens-cli" } ": it is in the release archive (Linux, amd64 and arm64), or the GitHub Action does it for you." }
            }
        },
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use openlens_engine::commands::setup::Step;

    use super::*;

    fn status(done: usize) -> Status {
        let step = |i: usize, key| Step {
            key,
            label: "A step",
            done: i < done,
            detail: (i == 1).then(|| "coding agent · last call 3 min ago".to_owned()),
            href: "/setup/agent".into(),
        };
        Status {
            steps: vec![
                step(0, "account"),
                step(1, "agent"),
                step(2, "first_app"),
                step(3, "wired"),
            ],
            done,
            total: 4,
            project: None,
            admin_token_agent: None,
            projects: Vec::new(),
            watch_url: None,
            agent_active: false,
            next: None,
            suggestions: Vec::new(),
            waiting_on_human: Vec::new(),
            waiting_unread: Vec::new(),
        }
    }

    #[test]
    fn the_card_counts_its_steps_and_folds_once_done() {
        let half = get_started_card(&status(2)).into_string();
        assert!(half.contains("Get started") && half.contains("2 of 4 done"));
        assert!(half.contains("last call 3 min ago"));
        assert_eq!(half.matches("Set it up").count(), 2);
        let line = get_started_line(&status(2)).into_string();
        assert!(line.contains("href=\"/setup\"") && line.contains("2 of 4"));
        assert!(!half.contains("could not be read"));
        let mut unread = status(2);
        unread.waiting_unread = vec!["shop".into()];
        let unread = get_started_card(&unread).into_string();
        assert!(unread.contains("requests of shop could not be read now"));
        let mut warned = status(2);
        warned.admin_token_agent = Some("Claude Code 2.1 · 3 min ago".into());
        let warned = get_started_card(&warned).into_string();
        assert!(warned.contains("An agent uses the admin token (Claude Code 2.1"));
        assert!(!half.contains("An agent uses the admin token"));
        let done = get_started_card(&status(4)).into_string();
        assert!(done.contains("Set up") && !done.contains("Set it up"));
        assert!(get_started_line(&status(4)).into_string().is_empty());
    }

    #[test]
    fn the_agent_page_gives_one_block_with_the_token_once() {
        let url = "https://ol.example.com";
        let before = AgentSetup {
            url,
            ..AgentSetup::default()
        };
        let page = setup_agent(&before).into_string();
        assert!(page.contains("action=\"/setup/agent\""));
        assert!(page.contains("&lt;the agent token&gt;"));
        assert!(!before.refreshes(), "nothing to wait for before a token");
        let made = AgentSetup {
            url,
            token: Some("olt_abc"),
            ..AgentSetup::default()
        };
        let page = setup_agent(&made).into_string();
        assert!(!page.contains("action=\"/setup/agent\""));
        assert!(!made.refreshes(), "a reload would lose the token");
        // #799: one block holds the MCP connection with the token and the
        // prompt.
        assert_eq!(page.matches("<pre").count(), 1);
        let block = page.split("<pre").nth(1).unwrap();
        let block = block.split("</pre>").next().unwrap();
        assert!(block.contains("--transport http openlens https://ol.example.com/mcp"));
        assert!(block.contains("Bearer olt_abc"));
        assert!(block.contains("Wire an app to OpenLens at https://ol.example.com"));
        // #841: no assumption that the agent sits in the app's repository.
        assert!(block.contains("or none, ask me which app and where its code is"));
        assert!(!block.contains("current repository"));
    }

    /// A project made on step 3 (#841) is named, with its addresses, so
    /// the agent does not create a second one.
    #[test]
    fn the_project_prompt_names_the_project_and_its_addresses() {
        let hosts = [
            (
                "https://shop.example.com".to_owned(),
                "production".to_owned(),
            ),
            (
                "https://staging.shop.example.com".to_owned(),
                "staging".to_owned(),
            ),
        ];
        let p = project_prompt("https://ol.example.com", "shop", "Shop", &hosts);
        assert!(p.contains("project `shop`") && p.contains("no `init`"));
        assert!(p.contains("https://staging.shop.example.com (staging)"));
        assert!(
            !project_prompt("https://ol.example.com", "shop", "Shop", &[]).contains("served at")
        );
    }

    #[test]
    fn the_agent_page_waits_then_shows_the_connected_agent() {
        let url = "https://ol.example.com";
        let waiting = AgentSetup {
            url,
            waiting: true,
            ..AgentSetup::default()
        };
        assert!(waiting.refreshes());
        let page = setup_agent(&waiting).into_string();
        assert!(page.contains("checks every 5 seconds"));
        assert!(!page.contains("action=\"/setup/agent\""));
        let another = AgentSetup {
            new: true,
            ..waiting
        };
        assert!(!another.refreshes(), "a reload would wipe the form");
        assert!(
            setup_agent(&another)
                .into_string()
                .contains("action=\"/setup/agent\"")
        );
        let connected = AgentSetup {
            url,
            connected: true,
            state: Some("Claude Code 2.1 · just now"),
            ..AgentSetup::default()
        };
        assert!(!connected.refreshes());
        let page = setup_agent(&connected).into_string();
        assert!(page.contains("Your coding agent is connected"));
        assert!(page.contains("Claude Code 2.1 · just now"));
        assert!(page.contains(&format!("href=\"{SETUP_PROGRESS}\"")));
        assert!(!page.contains("action=\"/setup/agent\""));
        assert!(!page.contains("Connect your coding agent"));
        // Once the agent made a project, the link follows that project.
        let with_project = AgentSetup {
            watch: Some("/p/shop/setup"),
            ..connected
        };
        let page = setup_agent(&with_project).into_string();
        assert!(page.contains("href=\"/p/shop/setup\""));
    }
}
