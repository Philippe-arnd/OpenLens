//! *Setup progress* (#799, points 5, 6, 11, 13): one project's setup for a
//! person who does not read code. The checklist of `setup.status` in
//! order, each step ticked or with who does it: what the coding agent is
//! doing, what waits for the person. On it, the app address when it is
//! empty and the other hosts seen without a rule, each with its
//! environment. Every step not done says what it does, who does it and
//! the exact action: for the agent's, the prompt to give it. No
//! JavaScript: while the agent works, the page refreshes itself every 5 s
//! (`<meta http-equiv="refresh">`) and stops once the app is wired or the
//! agent stopped, and while a form on it waits for the person (#842: a
//! reload would wipe what they type). Beside the checklist (under it on
//! a phone, #857), the *Now* line and what the agent did (#805,
//! `setup_activity`). Once the required steps are done, the page stops
//! refreshing and leads to Home (#857).

use openlens_engine::commands::setup::{Activity, By, ProjectSetup, ProjectStep};

use crate::project_settings::progress_bar;
use crate::*;

/// What the page shows besides the checklist.
#[derive(Debug, Default)]
pub struct SetupProgress<'a> {
    /// The coding agent's last call, in words ("Claude Code 2.1 · just
    /// now"), when one called.
    pub agent: Option<&'a str>,
    /// An agent called in the last 10 minutes.
    pub agent_active: bool,
    /// The viewer may change the project (the forms).
    pub admin: bool,
    /// Hosts stored as `unknown` with no rule, with their events.
    pub hosts: &'a [(String, i64)],
    /// What was just saved.
    pub notice: Option<&'a str>,
    /// Refresh the page every 5 s.
    pub refresh: bool,
    /// The approval requests waiting (#804), for instance admins (admin
    /// of every project), who decide them; empty for everyone else.
    pub approvals: &'a [openlens_engine::commands::approvals::Request],
    /// What the agent did and where the setup stands now (#805).
    pub activity: Option<&'a Activity>,
}

/// Who does a step, for a person.
#[must_use]
pub fn by_words(by: By) -> &'static str {
    match by {
        By::Agent => "Your coding agent",
        By::Human => "You",
    }
}

/// Where a step of project `id`'s setup card leads: the alert channels
/// for the alert step, else the step explained on *Setup progress*.
fn step_href(id: &str, key: &str) -> String {
    let id = url_enc(id);
    match key {
        "alerts" => format!("/p/{id}/settings/alerts"),
        _ => format!("/p/{id}/setup#step-{key}"),
    }
}

/// The project's setup card steps, from its checklist (#403, #799).
#[must_use]
pub fn project_setup_steps(s: &ProjectSetup) -> Vec<SetupStep> {
    s.steps
        .iter()
        .map(|st| SetupStep {
            label: st.label,
            done: st.done,
            required: st.required,
            href: step_href(&s.id, st.key),
            detail: st.detail.clone(),
            by: Some(st.by),
        })
        .collect()
}

/// What to ask the coding agent for the feature map of `name`; Home shows it
/// too while there is none (#1316).
pub(crate) fn map_prompt(name: &str, id: &str) -> String {
    format!(
        "Write openlens.features.yaml for {name} (OpenLens project `{id}`): features, entry points, success events and roles. Lint it, push it with `push_feature_map`, then read `map_health` and fix what it finds."
    )
}

/// What a step does, and the action: a prompt for the agent's steps (the
/// app and project named), a sentence and a link for the person's.
fn explain(s: &ProjectSetup, key: &str) -> (&'static str, Action) {
    let (name, id) = (&s.name, &s.id);
    let prompt = Action::Prompt;
    let link =
        |text: &'static str, href: String, label: &'static str| Action::Link { text, href, label };
    match key {
        "events" => (
            "The SDK sends the app's page views and clicks. The first one shows the app is connected.",
            prompt(format!(
                "Add the OpenLens SDK to {name} (OpenLens project `{id}`): start with the MCP tool `onboarding`, follow step 2 of `guide`, deploy, then load a page and run `verify`."
            )),
        ),
        "app_url" => (
            "The address where your users open the app. Its host counts as production, and the events it already sent are re-classified.",
            Action::AppUrl,
        ),
        "roles" => (
            "The app says who signs in. In detail: each user is identified with their role, numbers split by role, and earlier visits join the person. Anonymously: only that somebody is signed in.",
            prompt(format!(
                "In {name} (OpenLens project `{id}`), call openlens.identify(user.id, {{ role }}) right after sign-in and account creation, with the app's real role field, and leave the SDK's `mode` as it is: the anonymous mode sends neither the id nor the role. Then run the MCP tool `verify`."
            )),
        ),
        "map" => (
            "The feature map names the app's features, their pages and their success events. Every number about a feature is read through it.",
            prompt(map_prompt(name, id)),
        ),
        "release" => (
            "The SDK tags every event with the app's release (its version or commit), so each release is compared with the days before it.",
            prompt(format!(
                "In {name} (OpenLens project `{id}`), pass the build's release (git SHA or version) to the OpenLens SDK as `release` (step 2 of `guide`), deploy, load a page, then run the MCP tool `verify`."
            )),
        ),
        "deploys" => (
            "Optional: each deploy recorded with its time and commit range adds release notes and the finding written back to GitHub. Releases are compared without it.",
            prompt(format!(
                "Optional: record each deploy of {name} (OpenLens project `{id}`): the deploy hook (MCP tool `rotate_deploy_hook`), or `openlens-cli release <version> --project {id} --commit <sha>` in the deploy step, with the same release the SDK sends. A push made with GITHUB_TOKEN (an auto-merge bot) starts no `on: push` workflow, so the GitHub Action would never run behind one: use the deploy hook or a `workflow_dispatch` call then."
            )),
        ),
        "alerts" => (
            "Where OpenLens tells you the app is down, or that one of your alert rules fires: an email, a webhook or an ntfy topic. A channel set for the instance serves every project.",
            link(
                "Add a channel for this project, or one for every project.",
                format!("/p/{}/settings/alerts", url_enc(id)),
                "Alert channels",
            ),
        ),
        "rules" => (
            "What deserves an alert is your choice: when silence is normal, after how long it is a problem, which actions must never fail. Your agent proposes rules from the app's own numbers and asks you.",
            prompt(format!(
                "For {name} (OpenLens project `{id}`), agree with me on the alert rules (step 8h of `guide`): read the drafts with the MCP tool `alert_rules` (view `drafts`), ask me the questions of that step with a proposed answer for each, set the rules I confirm with `set_alert_rule`, then tell me in plain words what is watched. If I want none, record it (action `decline`)."
            )),
        ),
        "source_maps" => (
            "Errors show the original file and line instead of minified code.",
            prompt(format!(
                "In the deploy step of {name} (OpenLens project `{id}`), upload each build's source maps with its release: `openlens-cli release <version> --project {id} --sourcemaps <build dir>`, or the `openlens-release` GitHub Action."
            )),
        ),
        "mood" => (
            "Optional: the app asks its users one question, \"How's it going today?\", with three answers, at most once a month in each browser. It changes what users see, so a person approves it; it is off until then.",
            prompt(format!(
                "Propose the mood check for {name} (OpenLens project `{id}`): call `request_approval` with command `mood.set`, input {{\"on\": true}} and a one-sentence why, then send me to approve it at `approve_at`."
            )),
        ),
        "s3" => (
            "A second copy of the data on S3-compatible storage, in case the server's disk is lost.",
            link(
                "Whoever runs the server sets the S3 variables and restarts it; Storage shows whether the copy is on.",
                "/settings/storage".to_owned(),
                "Storage",
            ),
        ),
        "smtp" => (
            "Emails: the weekly digest, alerts by email and sign-in links for the team.",
            link(
                "Whoever runs the server sets the SMTP variables and restarts it; Storage shows whether email is on.",
                "/settings/storage".to_owned(),
                "Storage",
            ),
        ),
        _ => (
            "Ask answers product questions from the numbers, with a model you choose.",
            link(
                "Add a model and its key.",
                "/settings/ai".to_owned(),
                "AI settings",
            ),
        ),
    }
}

/// How a step is done.
enum Action {
    /// The prompt to give the agent.
    Prompt(String),
    /// The app address form.
    AppUrl,
    /// A sentence and the page where it is done.
    Link {
        text: &'static str,
        href: String,
        label: &'static str,
    },
}

/// The app address form.
fn app_url_form(id: &str, admin: bool) -> Markup {
    if !admin {
        return html! { p.small { "An admin of the project enters it." } };
    }
    html! {
        form.form-body method="post" action={ "/p/" (url_enc(id)) "/setup/app-url" } {
            div.form-grid {
                label.field { "App address"
                    input type="url" name="app_url" required maxlength="300" placeholder="https://app.example.com";
                    small { "Where your users open the app, starting with https://." }
                }
            }
            button.btn.primary type="submit" { "Save the address" }
        }
    }
}

/// One step: ticked or numbered, who does it, where it stands, and while
/// not done what it does and the action.
fn step(
    s: &ProjectSetup,
    n: usize,
    st: &ProjectStep,
    v: &SetupProgress<'_>,
    current: bool,
) -> Markup {
    let state = match (st.done, st.by) {
        (true, _) => "Done",
        (false, By::Human) => "Waiting for you",
        (false, By::Agent) if current && v.agent_active => "Your agent is on it",
        (false, By::Agent) => "Waiting for your agent",
    };
    html! {
        div class={ "step " (if st.done { "done" } else { "todo" }) (if !st.done && current { " next" } else { "" }) (if !st.done && st.by == By::Human { " you" } else { "" }) } id={ "step-" (st.key) } {
            span.state {
                @if st.done { (icon("task")) span.sr-only { "Done:" } } @else { (n) }
            }
            div {
                b { (st.label) }
                p.small { (by_words(st.by)) @if let Some(d) = &st.detail { " · " (d) } }
                @if !st.done {
                    @let e = explain(s, st.key);
                    p { (e.0) }
                    @match e.1 {
                        Action::Prompt(text) => {
                            p.small { "Give your agent this prompt:" }
                            pre.snippet id={ "prompt-" (st.key) } { code { (text) } }
                            (crate::copy_button::button(&format!("prompt-{}", st.key)))
                        }
                        Action::AppUrl => { (app_url_form(&s.id, v.admin)) }
                        Action::Link { text, href, label } => {
                            p.small { (text) " " a href=(href) { (label) } }
                        }
                    }
                }
            }
            @if st.done { span.status.good { "Done" } } @else { span.status { (state) } }
        }
    }
}

/// The hosts seen without a rule, each with its environment.
fn hosts_card(id: &str, v: &SetupProgress<'_>) -> Markup {
    let action = format!("/p/{}/settings/environments", url_enc(id));
    html! {
        section.card.wide aria-labelledby="hosts-h" {
            h2 #hosts-h { (icon("route")) "Other addresses sending events" }
            p.small { "These hosts send events but nothing says which environment they are, so they count in no production number. Say what each one is: its events already received are re-classified too." }
            @for (host, events) in v.hosts {
                @if v.admin {
                    form.inline method="post" action=(action) {
                        input type="hidden" name="action" value="rule";
                        input type="hidden" name="back" value="setup";
                        input type="hidden" name="relabel" value="1";
                        input type="hidden" name="host" value=(host);
                        span.mono { (host) } " "
                        span.muted.small { (compact(*events)) " events" } " "
                        select name="env" aria-label={ "Environment of " (host) } {
                            @for n in ["production", "staging", "preview", "development", "ignore"] { option value=(n) { (n) } }
                        }
                        " "
                        button.ghost type="submit" { "Save" }
                    }
                } @else {
                    p.small { span.mono { (host) } " · " (compact(*events)) " events" }
                }
            }
        }
    }
}

/// Something on the page waits for the person to type or choose (#842):
/// the app address form, a host's environment, an approval to decide. A
/// reload every 5 s would wipe it, so the page then does not refresh.
fn waits_for_input(s: &ProjectSetup, v: &SetupProgress<'_>) -> bool {
    let app_url = s.steps.iter().any(|st| st.key == "app_url" && !st.done);
    (v.admin && (app_url || !v.hosts.is_empty())) || !v.approvals.is_empty()
}

/// `/p/{id}/setup`.
pub fn setup_progress_page(p: &ProjectInfo<'_>, s: &ProjectSetup, v: &SetupProgress<'_>) -> Markup {
    let req: Vec<&ProjectStep> = s.steps.iter().filter(|st| st.required).collect();
    let opt: Vec<&ProjectStep> = s.steps.iter().filter(|st| !st.required).collect();
    let current = req.iter().position(|st| !st.done && st.by == By::Agent);
    let human_left = req
        .iter()
        .filter(|st| !st.done && st.by == By::Human)
        .count();
    let prompts = s
        .steps
        .iter()
        .any(|st| !st.done && matches!(explain(s, st.key).1, Action::Prompt(_)));
    let held = v.refresh && waits_for_input(s, v);
    // #857: once the required steps are done there is nothing to follow.
    let refresh = v.refresh && !held && !s.complete();
    layout(
        "Setup progress",
        Some(p),
        html! {
            @if refresh { meta http-equiv="refresh" content="5"; }
            div.heading { div {
                h1 { (icon("route")) "Setup progress" }
                p.muted { "What your coding agent does for " (s.name) " and what waits for you. Each step ticks itself when OpenLens sees it done." }
            } }
            @if let Some(n) = v.notice { (crate::components::flash(n)) }
            @if !v.approvals.is_empty() { (crate::approvals_card(p.id, v.approvals)) }
            // #857: what the agent does sits to the right of the steps on a
            // wide screen, under them on a phone (CSS only).
            div.setup-grid {
                section.card.wide.setup aria-label="Setup progress" {
                    div.setup-head {
                        div.section-head {
                            h2 { (icon("task")) (if s.complete() { "Set up" } else { "Required steps" }) }
                            span.muted.num { (s.done) " of " (s.total) " done" }
                        }
                        (progress_bar(s.done, s.total, &format!("{} of {} required steps done", s.done, s.total)))
                        p.small {
                            @match v.agent {
                                Some(a) => { "Your agent: " (a) "." }
                                None => { "No coding agent has called yet: " a href="/setup/agent" { "connect it" } "." }
                            }
                            @if human_left > 0 { " " (human_left) " step(s) wait for you." }
                            @if refresh {
                                " This page refreshes itself while your agent works ("
                                a href={ "/p/" (url_enc(p.id)) "/setup?still=1" } { "stop refreshing" } ")."
                            }
                            @if held {
                                " This page waits while you fill in the form below: "
                                a href={ "/p/" (url_enc(p.id)) "/setup" } { "refresh it" } " to see what your agent did."
                            }
                        }
                    }
                    div.steps {
                        @for (i, st) in req.iter().enumerate() { (step(s, i + 1, st, v, current == Some(i))) }
                    }
                    @if s.complete() {
                        div.actions.setup-done {
                            a.btn.primary href={ "/p/" (url_enc(p.id)) } { (icon("board")) "Go to Home" }
                        }
                    }
                }
                @if let Some(a) = v.activity {
                    div.setup-side {
                        (crate::setup_activity::now_card(p.id, a))
                        (crate::setup_activity::timeline_card(a))
                    }
                }
            }
            @if !v.hosts.is_empty() { (hosts_card(p.id, v)) }
            section.card.wide.setup aria-labelledby="optional-h" {
                div.section-head { h2 #optional-h { (icon("layers")) "Optional" } }
                div.steps {
                    @for (i, st) in opt.iter().enumerate() { (step(s, req.len() + i + 1, st, v, false)) }
                }
            }
            div.actions { a.btn href={ "/p/" (url_enc(p.id)) "/settings" } { "Project settings" } }
            // The Copy buttons of the prompts (D-135), once.
            @if prompts { (crate::copy_button::script()) }
        },
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn st(key: &'static str, by: By, required: bool, done: bool) -> ProjectStep {
        ProjectStep {
            key,
            label: key,
            by,
            required,
            done,
            detail: None,
            how: None,
        }
    }

    fn setup(app_url: bool) -> ProjectSetup {
        let steps = vec![
            st("events", By::Agent, true, true),
            st("app_url", By::Human, true, app_url),
            st("map", By::Agent, true, false),
            st("source_maps", By::Agent, false, false),
            st("s3", By::Human, false, false),
        ];
        ProjectSetup {
            id: "shop".into(),
            name: "Shop".into(),
            done: 1 + usize::from(app_url),
            total: 3,
            steps,
            watch_url: "/p/shop/setup".into(),
            map_coverage: None,
            map_warnings: None,
        }
    }

    /// Each step not done says who does it and the exact action: the
    /// agent's a prompt naming the project, never an unrelated page.
    #[test]
    fn steps_say_who_does_them_and_the_action() {
        let hosts = [("kanban.example.com".to_owned(), 22)];
        let v = SetupProgress {
            admin: true,
            agent_active: true,
            agent: Some("Claude Code 2.1 · just now"),
            hosts: &hosts,
            refresh: true,
            notice: None,
            ..SetupProgress::default()
        };
        let p = ProjectInfo {
            id: "shop",
            name: "Shop",
            key: "pk",
        };
        let html = setup_progress_page(&p, &setup(false), &v).into_string();
        // #842: the address form and the hosts wait for the person, so the
        // page holds still instead of wiping what they type.
        assert!(!html.contains("http-equiv=\"refresh\""));
        assert!(html.contains("refresh it"));
        assert!(html.contains("Your agent is on it") && html.contains("Waiting for you"));
        assert!(html.contains("push_feature_map") && html.contains("project `shop`"));
        assert!(html.contains("action=\"/p/shop/setup/app-url\""));
        assert!(
            html.contains("<select name=\"env\"") && html.contains("name=\"back\" value=\"setup\"")
        );
        assert!(html.contains("id=\"step-source_maps\"") && html.contains("--sourcemaps"));
        // Nothing to fill in: the page follows the agent again.
        let watching = SetupProgress { hosts: &[], ..v };
        let html2 = setup_progress_page(&p, &setup(true), &watching).into_string();
        assert!(html2.contains("http-equiv=\"refresh\"") && !html2.contains("refresh it"));
        // A viewer has no form to fill: the page refreshes for them.
        let viewer = SetupProgress {
            admin: false,
            hosts: &[],
            ..v
        };
        let html3 = setup_progress_page(&p, &setup(false), &viewer).into_string();
        assert!(html3.contains("http-equiv=\"refresh\""));
        let still = SetupProgress {
            refresh: false,
            ..v
        };
        let done = setup_progress_page(&p, &setup(true), &still).into_string();
        assert!(!done.contains("http-equiv") && !done.contains("/setup/app-url"));
        // The card's steps lead to their explanation, never to the tokens.
        let card = project_setup_steps(&setup(false));
        assert!(card.iter().all(|c| !c.href.contains("/settings/tokens")));
        assert!(card.iter().any(|c| c.href == "/p/shop/setup#step-s3"));
    }

    /// #857: what the agent does comes after the steps in the page (so a
    /// phone shows the steps first), and once the required steps are done
    /// the page leads to Home and stops refreshing.
    #[test]
    fn a_set_up_project_leads_to_the_focus_board_and_holds_still() {
        use openlens_engine::commands::setup::activity::{Now, NowState};
        let a = Activity {
            project: "shop".into(),
            entries: Vec::new(),
            now: Now {
                state: NowState::Working,
                note: None,
                minutes: None,
                for_you: Vec::new(),
                agent_step: Some("map"),
            },
            active: true,
            refresh: true,
        };
        let v = SetupProgress {
            refresh: true,
            activity: Some(&a),
            ..SetupProgress::default()
        };
        let p = ProjectInfo {
            id: "shop",
            name: "Shop",
            key: "pk",
        };
        let mut s = setup(true);
        let html = setup_progress_page(&p, &s, &v).into_string();
        let steps = html.find("aria-label=\"Setup progress\"");
        assert!(steps.is_some() && steps < html.find("id=\"now-h\""));
        assert!(!html.contains("Go to Home"));
        for st in &mut s.steps {
            st.done = true;
        }
        s.done = s.total;
        let html = setup_progress_page(&p, &s, &v).into_string();
        assert!(html.contains("href=\"/p/shop\"") && html.contains("Go to Home"));
        assert!(!html.contains("http-equiv=\"refresh\""));
    }
}
