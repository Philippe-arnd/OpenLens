//! A project's settings: General, Install, Alerts, Sharing, Environments,
//! Data (#219, #438).
//!
//! Moved out of `team.rs` as is (#546).

use super::*;

mod alerts;
mod data;
mod deploy_hook;
mod general;
mod github;
mod install;
mod sharing;

use alerts::alerts;
pub(crate) use alerts::{switch_button, switch_form};
use data::data;
pub use deploy_hook::DeployHook;
pub use general::CountsAs;
use general::general;
pub use github::{GITHUB_LINE, Github};
pub use install::Via;
use install::install;
use sharing::sharing;

/// The tabs of a project's settings (#438).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    /// Name, app address, time zone, setup progress.
    #[default]
    General,
    /// Snippets, capture key, wiring check.
    Install,
    /// Alerts.
    Alerts,
    /// Share links.
    Sharing,
    /// Hosts per environment and the host rules (#410).
    Environments,
    /// Explore, export, delete.
    Data,
}

impl SettingsTab {
    /// The tab of `/p/<id>/settings/<slug>`.
    pub fn from_slug(slug: &str) -> Option<Self> {
        Some(match slug {
            "install" => Self::Install,
            "alerts" => Self::Alerts,
            "sharing" => Self::Sharing,
            "environments" => Self::Environments,
            "data" => Self::Data,
            _ => return None,
        })
    }

    /// The page title, as the sidebar's tabs name it.
    fn title(self) -> &'static str {
        match self {
            Self::General => "Settings",
            Self::Install => "Install",
            Self::Alerts => "Alert settings",
            Self::Sharing => "Share links",
            Self::Environments => "Environments",
            Self::Data => "Project data",
        }
    }
}

/// What the settings page shows of a project (#219).
/// The server reads what the open tab shows: the rest is left empty.
pub struct SettingsView<'a> {
    /// The tab shown (#438).
    pub tab: SettingsTab,
    /// The reader's time zone (D-137): where the times shown fall.
    pub timezone: &'a str,
    /// The app address set by an admin, if any.
    pub app_url: Option<&'a str>,
    /// The app address seen in recent pageviews.
    pub detected_url: Option<&'a str>,
    /// This server's public address (for the snippets).
    pub host: &'a str,
    /// The deploy hook, on the *Install* tab (#1369).
    pub hook: DeployHook<'a>,
    /// What arrived in the last 24 hours, on the *Install* tab; none when it
    /// could not be read.
    pub arrivals: Option<openlens_engine::commands::setup::Arrivals>,
    /// How to connect an app: the choice of the *Install* tab.
    pub via: Via,
    /// The board that Home counted last, for what OpenLens sees (#1317).
    pub home: Option<&'a Board>,
    /// The GitHub connection, read for the *Install* tab only (#1336).
    pub github: Option<Github<'a>>,
    /// Admins see the forms.
    pub admin: bool,
    /// Those who may wire the app, App maintainers too, see the forms of
    /// *Environments*.
    pub wire: bool,
    /// A notice to show at the top (after an action).
    pub notice: Option<&'a str>,
    /// Yesterday, in UTC (default export day).
    pub yesterday: &'a str,
    /// Alert settings (#256).
    pub alerts: AlertsView,
    /// Share links (#229).
    pub shares: Vec<openlens_meta::ShareLink>,
    /// The address of the share link just made, on this one page only.
    pub made: Option<&'a str>,
    /// A random value for the share-link form, new on each page.
    pub once: &'a str,
    /// The line of the tab that is open on its form (`?edit=`, #1417).
    pub edit: Option<&'a str>,
    /// What *Left* and the other words count as, on the *General* tab; none
    /// when it could not be read.
    pub counts: Option<CountsAs>,
    /// Setup steps (#403).
    pub setup: Vec<SetupStep>,
    /// The latest releases, suggested for a share link (#403).
    pub releases: &'a [String],
    /// Hosts and rules, read only for the *Environments* tab (#410).
    pub environments: Option<openlens_engine::environments::Environments>,
    /// Whether each environment answers now, on the same tab (#1422).
    pub env_states: Vec<openlens_engine::commands::status_page::EnvironmentState>,
    /// The dry run of a re-labelling, or why it was refused (#484).
    pub relabel: Option<Result<openlens_engine::environments::Relabelled, String>>,
    /// The host allow-list and what it dropped (#485).
    pub allow: Option<openlens_engine::environments::AllowReport>,
    /// The preview of a new allow-list, or why it was refused (#485).
    pub allow_preview: Option<Result<openlens_engine::environments::AllowPreview, String>>,
    /// The public status page's card (#561), on the *Sharing* tab.
    pub status_page: Option<crate::StatusPageCard>,
    /// The destructive action to confirm in a dialog (`?confirm=`, #545):
    /// the project's deletion, on the *Data* tab, or rotating the capture
    /// key, on the *Install* tab (#681).
    pub confirm: Option<Confirm>,
    /// The errors of the form just posted, with what was typed (#683):
    /// *General* (`project-name`, `project-url`) and the
    /// host rule of *Environments* (`rule-host`, `rule-env`).
    pub errors: crate::FormErrors,
    /// A row's destructive action to confirm (`?confirm=revoke&item=`,
    /// #681): revoking a share link, on the *Sharing* tab, or rotating the
    /// deploy hook's URL, on the *Install* tab.
    pub pending: Option<Pending>,
}

/// A project's alert settings as the page shows them (#256).
#[derive(Debug, Clone, Default)]
pub struct AlertsView {
    /// Probe and alert when down.
    pub down: bool,
    /// Minutes before announcing.
    pub down_wait: u32,
    /// Certificate expiry.
    pub cert: bool,
    /// Error budget spent (#560).
    pub budget_spent: bool,
    /// Drafts made from the alerts an upgrade stopped, still to review
    /// (#1143).
    pub stopped: usize,
    /// Quiet hours (start, end).
    pub quiet: Option<(u8, u8)>,
    /// Probe path.
    pub health_path: String,
    /// The health route found on the app while the path is left to
    /// detection (#863).
    pub health_detected: Option<String>,
    /// The app has an address to ask.
    pub address: bool,
    /// The project has an uptime goal; none when it could not be read.
    pub uptime_goal: Option<bool>,
    /// The project's own alert rules; none when they could not be read.
    pub rules: Option<usize>,
    /// *Where alerts go*: email, the project's own channels and those of the
    /// administration it uses; none when it could not be read.
    pub channels: Option<Markup>,
}

/// A project's settings: name, app address, time zone, capture key and
/// snippets, wiring check, export, and deletion (#219). A setting reads
/// as its value with an *Edit* opening its form in a dialog (v3 B6); the
/// danger zone comes last. Once the required setup steps are done, the
/// setup folds into a chip in the page header.
pub fn project_settings(p: &ProjectInfo<'_>, v: &SettingsView<'_>) -> Markup {
    let base = format!("/p/{}/settings", p.id);
    let tab = v.tab;
    let chip = if tab == SettingsTab::General {
        setup_chip(&v.setup, &format!("/p/{}/setup", url_enc(p.id)))
    } else {
        None
    };
    layout(
        tab.title(),
        Some(p),
        html! {
            (crate::page_head::page_head(&crate::page_head::PageHead {
                title: "Project settings",
                about: Some(html! { "These settings are for this project only. Your coding agent can change them too, with the command line, the API or MCP. Every change is in the audit log." }),
                line: html! { (p.name) },
                actions: html! { @if let Some(c) = chip { (c) } },
            }))
            @if let Some(n) = v.notice { (crate::alert_channels::channel_notice(n)) }
            // An open line, or the open dialog of Sharing, says its errors.
            @if v.edit.is_none() && !matches!(tab, SettingsTab::General | SettingsTab::Sharing) { (v.errors.summary()) }
            @match tab {
                SettingsTab::General => (general(p, v, &base)),
                SettingsTab::Install => (install(p, v, &base)),
                SettingsTab::Alerts => (alerts(p, v, &base)),
                SettingsTab::Sharing => (sharing(p, v, &base)),
                SettingsTab::Environments => {
                    @if let Some(e) = &v.environments {
                        (crate::environments::tab(&base, v, e))
                    } @else {
                        section.card { p.muted { "The environments could not be read just now." } }
                    }
                }
                SettingsTab::Data => (data(p, v, &base)),
            }
        },
    )
}

/// The foot of a form card: its submit button and one line of text.
pub(crate) fn form_foot(button: &str, line: Markup) -> Markup {
    html! {
        div.form-foot {
            button.btn.primary type="submit" { (button) }
            p { (line) }
        }
    }
}

/// Every required setup step is done (and there is one).
fn setup_complete(steps: &[SetupStep]) -> bool {
    steps.iter().any(|s| s.required) && steps.iter().all(|s| s.done || !s.required)
}

/// The setup once its required steps are done (v3 B6, #1028): a small
/// chip for the page header, "Setup 4 of 6" over every step, optional
/// ones included, linking to the checklist (`href`). Nothing while a
/// required step is left: the checklist itself shows then.
fn setup_chip(steps: &[SetupStep], href: &str) -> Option<Markup> {
    setup_complete(steps).then(|| {
        let done = steps.iter().filter(|s| s.done).count();
        steps_chip(done, steps.len(), href)
    })
}

/// The chip of [`setup_chip`] from its counts (Home keeps only
/// them).
pub(crate) fn steps_chip(done: usize, total: usize, href: &str) -> Markup {
    html! {
        a.tag.tone-good href=(href) title="The setup checklist" { (icon("task")) "Setup " (done) " of " (total) }
    }
}

/// The setup of a project (#403, #546) as numbered steps: the required
/// ones with a progress bar, the optional ones folded below. A done step
/// is ticked; a step to do keeps its one action. `watch`: the project's
/// *Setup progress* page (#799). Shown while a required step is left;
/// then [`setup_chip`] takes its place.
pub(crate) fn setup_progress(steps: &[SetupStep], watch: Option<&str>) -> Markup {
    let req: Vec<&SetupStep> = steps.iter().filter(|s| s.required).collect();
    let opt: Vec<&SetupStep> = steps.iter().filter(|s| !s.required).collect();
    let done = req.iter().filter(|s| s.done).count();
    let opt_done = opt.iter().filter(|s| s.done).count();
    let first_todo = req.iter().position(|s| !s.done);
    html! {
        section.card.wide.setup aria-label="Setup" {
            div.setup-head {
                div.section-head {
                    h2 { "Finish the setup" }
                    span.muted.num { (done) " of " (req.len()) " required · " (opt_done) " of " (opt.len()) " optional" }
                }
                (progress_bar(done, req.len(), &format!("{done} of {} required steps done", req.len())))
                @if let Some(w) = watch {
                    p.small { "What your coding agent does and what waits for you: " a href=(w) { "Setup progress" } "." }
                }
            }
            div.steps {
                @for (i, st) in req.iter().enumerate() { (setup_step(i + 1, st, first_todo == Some(i))) }
                @if !opt.is_empty() {
                    details {
                        summary {
                            (opt.len()) " optional steps"
                            span { @for (i, st) in opt.iter().enumerate() { @if i > 0 { " · " } (st.label) } }
                        }
                        div.steps {
                            @for (i, st) in opt.iter().enumerate() { (setup_step(req.len() + i + 1, st, false)) }
                        }
                    }
                }
            }
        }
    }
}

/// The progress bar of a setup card. Its width is an SVG attribute (the
/// CSP forbids style=), in the units of a 100-wide track, so it can never
/// pass the track.
pub(crate) fn progress_bar(done: usize, total: usize, label: &str) -> Markup {
    let width = if total == 0 {
        100.0
    } else {
        (done as f64 * 100.0 / total as f64).clamp(0.0, 100.0)
    };
    html! {
        svg.progress role="img" aria-label=(label) viewBox="0 0 100 6" preserveAspectRatio="none" {
            rect.track width="100" height="6" {}
            rect.bar width=(format!("{width:.1}")) height="6" {}
        }
    }
}

/// One setup step: its state (a tick, or its number), its label, where
/// it stands when known, and either "Done" or its action.
pub(crate) fn setup_step(n: usize, st: &SetupStep, next: bool) -> Markup {
    html! {
        div class={ "step " (if st.done { "done" } else { "todo" }) (if next && !st.done { " next" } else { "" }) (if !st.done && st.by == Some(openlens_engine::commands::setup::By::Human) { " you" } else { "" }) } {
            span.state {
                @if st.done { (icon("task")) span.sr-only { "Done:" } } @else { (n) }
            }
            div {
                b { (st.label) }
                @if let Some(d) = &st.detail { p { (d) } }
                @match (st.by, st.required) {
                    (Some(by), true) => { p { (crate::by_words(by)) } }
                    (Some(by), false) => { p { "Optional · " (crate::by_words(by)) } }
                    (None, false) => { p { "Optional" } }
                    (None, true) => {}
                }
            }
            @if st.done {
                span.status.good { "Done" }
            } @else {
                a class=(if next { "btn primary sm" } else { "btn sm" }) href=(st.href) { "Set it up" }
            }
        }
    }
}

#[cfg(test)]
mod install_tests;
#[cfg(test)]
mod sharing_tests;
#[cfg(test)]
pub(crate) mod tests;
