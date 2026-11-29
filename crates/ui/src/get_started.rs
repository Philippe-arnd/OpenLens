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

fn steps_card(s: &Status) -> Markup {
    if s.complete() {
        return html! {
            section.card.wide.setup aria-label="Get started" {
                div.setup-head { div.section-head {
                    h2 { (icon("task")) "Set up" }
                    span.muted { "Your account, your agent and a wired app. Each project's Settings track the rest." }
                } }
            }
        };
    }
    let steps = steps_of(s);
    let first_todo = steps.iter().position(|st| !st.done);
    html! {
        section.card.wide.setup aria-label="Get started" {
            div.setup-head {
                div.section-head {
                    h2 { "Get started" }
                    span.muted.num { (s.done) " of " (s.total) " done" }
                }
                (progress_bar(s.done, s.total, &format!("{} of {} steps done", s.done, s.total)))
                @if let Some(w) = &s.watch_url {
                    p.small { "Follow what your agent does, step by step: " a href=(w) { "Setup progress" } "." }
                }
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
        },
    )
}

/// What `/setup/agent` shows.
#[derive(Debug, Default)]
pub struct AgentSetup<'a> {
    /// This server's public address (`https://analytics.example.com`).
    pub url: &'a str,
    /// The token just made: shown once, on the answer to the POST.
    pub token: Option<&'a str>,
    /// Where step 2 stands ("Waiting for the agent…").
    pub state: Option<&'a str>,
    /// Step 2 is done.
    pub connected: bool,
    /// Why the token could not be made.
    pub error: Option<&'a str>,
}

/// The MCP command for Claude Code, with this server and `token`: MCP
/// over HTTP (#780), nothing to install.
#[must_use]
pub fn mcp_add_command(url: &str, token: &str) -> String {
    format!(
        "claude mcp add --transport http openlens {url}/mcp --header \"Authorization: Bearer {token}\""
    )
}

/// The prompt to paste into the agent.
#[must_use]
pub fn agent_prompt(url: &str) -> String {
    format!(
        "Connect this app to OpenLens at {url}: the app in the current repository; if this workspace holds several apps, ask me which one first. Start with the MCP tool `onboarding`, then `guide` (or {url}/agents.md), and tell me what you could not do."
    )
}

/// `/setup/agent`: make the agent's token, then three blocks to copy.
pub fn setup_agent(v: &AgentSetup<'_>) -> Markup {
    let token = v.token.unwrap_or("<the agent token>");
    let json = format!(
        "{{\"mcpServers\": {{\"openlens\": {{\"type\": \"http\", \"url\": \"{}/mcp\", \"headers\": {{\"Authorization\": \"Bearer {token}\"}}}}}}}}",
        v.url
    );
    layout(
        "Connect your coding agent",
        None,
        html! {
            div.heading { div {
                h1 { "Connect your coding agent" }
                p.muted { "Your coding agent wires each app: it creates the project, adds the SDK with roles, writes the feature map and records releases. It needs its own token, never the admin token." }
            } }
            @if let Some(e) = v.error { p.alert role="alert" { (e) } }
            @if let Some(t) = v.token {
                section.card.wide {
                    h2.mint { (icon("task")) "The agent's token" }
                    p { "Copy it now: it is stored hashed and will not be shown again. It may create projects and wire them (" code { "write" } "), not manage the team; revoke it in Settings → API tokens." }
                    pre.snippet { code { (t) } }
                }
            } @else {
                form.card.wide.form-card method="post" action="/setup/agent" aria-labelledby="agent-token-h" {
                    div.section-head { h2 #agent-token-h { (icon("code")) "Create the agent token" } }
                    div.form-grid {
                        label.field { "Label" input type="text" name="label" value="coding agent" maxlength="100" required; small { "Shown in Settings → API tokens, never the token itself." } }
                    }
                    (crate::project_settings::form_foot("Create the agent token", html! { "A " code { "write" } " token for every project, shown once." }))
                }
            }
            section.card.wide.agent-blocks aria-labelledby="agent-blocks-h" {
                h2 #agent-blocks-h { "Then, in your coding agent" }
                h3 { "1. Add the MCP server" }
                p.small { "Claude Code, in the app's checkout (nothing to install: OpenLens serves MCP over HTTP):" }
                pre.snippet { code { (mcp_add_command(v.url, token)) } }
                p.small { "Another client (" code { "mcp.json" } "):" }
                pre.snippet { code { (json) } }
                h3 { "2. Paste this prompt into the agent" }
                pre.snippet { code { (agent_prompt(v.url)) } }
                h3 { "Later, in the app's CI" }
                p.small { "Recording releases, uploading source maps and checking the map against the code use " code { "openlens-cli" } ": it is in the release archive (Linux, amd64 and arm64), or the GitHub Action does it for you." }
            }
            section.card.wide aria-label="Agent" {
                p {
                    @if v.connected { span.status.good { "Connected" } " " } @else { span.status { "Not yet" } " " }
                    (v.state.unwrap_or("Waiting for the agent's first call. Reload this page to check."))
                }
                div.actions { a.btn href="/setup" { "Back to Get started" } }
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
    fn the_agent_page_shows_the_token_once_and_the_blocks_always() {
        let url = "https://ol.example.com";
        let before = setup_agent(&AgentSetup {
            url,
            ..AgentSetup::default()
        })
        .into_string();
        assert!(before.contains("action=\"/setup/agent\""));
        assert!(before.contains("&lt;the agent token&gt;"));
        assert!(before.contains("--transport http openlens https://ol.example.com/mcp"));
        assert!(before.contains("Connect this app to OpenLens at https://ol.example.com"));
        // #799: from a workspace of several apps, the agent asks first.
        assert!(before.contains("ask me which one first"));
        let after = setup_agent(&AgentSetup {
            url,
            token: Some("olt_abc"),
            ..AgentSetup::default()
        })
        .into_string();
        assert!(!after.contains("action=\"/setup/agent\""));
        assert!(after.contains("Bearer olt_abc"));
    }
}
