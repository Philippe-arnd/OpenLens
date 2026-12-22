//! A project's settings: General, Install, Alerts, Sharing, Environments,
//! Data (#219, #438).
//!
//! Moved out of `team.rs` as is (#546).

use super::*;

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
    /// Wiring check over the last 24 hours, as (label, count, hint).
    pub checks: &'a [(&'a str, i64, &'a str)],
    /// Version of the feature map, if one was pushed.
    pub map_version: Option<i64>,
    /// Admins see the forms.
    pub admin: bool,
    /// A notice to show at the top (after an action).
    pub notice: Option<&'a str>,
    /// Yesterday, in UTC (default export day).
    pub yesterday: &'a str,
    /// Alert settings (#256).
    pub alerts: AlertsView,
    /// Share links (#229).
    pub shares: Vec<openlens_meta::ShareLink>,
    /// Setup steps (#403).
    pub setup: Vec<SetupStep>,
    /// The latest releases, suggested for a share link (#403).
    pub releases: &'a [String],
    /// Hosts and rules, read only for the *Environments* tab (#410).
    pub environments: Option<openlens_engine::environments::Environments>,
    /// The dry run of a re-labelling, or why it was refused (#484).
    pub relabel: Option<Result<openlens_engine::environments::Relabelled, String>>,
    /// The host allow-list and what it dropped (#485).
    pub allow: Option<openlens_engine::environments::AllowReport>,
    /// The preview of a new allow-list, or why it was refused (#485).
    pub allow_preview: Option<Result<openlens_engine::environments::AllowPreview, String>>,
    /// The public status page's card (#561), on the *Sharing* tab.
    pub status_page: Option<Markup>,
    /// The destructive action to confirm in a dialog (`?confirm=`, #545):
    /// the project's deletion, on the *Data* tab, or rotating the capture
    /// key, on the *Install* tab (#681).
    pub confirm: Option<Confirm>,
    /// The errors of the form just posted, with what was typed (#683):
    /// *General* (`project-name`, `project-url`) and the
    /// host rule of *Environments* (`rule-host`, `rule-env`).
    pub errors: crate::FormErrors,
    /// A row's destructive action to confirm (`?confirm=revoke&item=`,
    /// #681): revoking a share link, on the *Sharing* tab.
    pub pending: Option<Pending>,
}

/// A project's alert settings as the page shows them (#256).
#[derive(Debug, Clone, Default)]
pub struct AlertsView {
    /// Probe and alert when down.
    pub down: bool,
    /// Minutes before announcing.
    pub down_wait: u32,
    /// Alert when traffic stops.
    pub traffic: bool,
    /// Alert on regressions and new errors.
    pub regressions: bool,
    /// Certificate expiry.
    pub cert: bool,
    /// Failing-requests spike.
    pub failing: bool,
    /// Error budget spent (#560).
    pub budget_spent: bool,
    /// Error budget burning fast (#560).
    pub budget_burn: bool,
    /// Quiet hours (start, end).
    pub quiet: Option<(u8, u8)>,
    /// Probe path.
    pub health_path: String,
    /// The health route found on the app while the path is left to
    /// detection (#863).
    pub health_detected: Option<String>,
    /// Email alerts.
    pub email: bool,
    /// SMTP is configured.
    pub smtp: bool,
    /// The alert channels card (#800): the project's own webhooks and
    /// ntfy topics, and the instance's it inherits.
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
            (crate::components::page_header("Project settings",
                html! { "Everything agents do with " code { "openlens-cli" } " for this project, here too." },
                html! { @if let Some(c) = chip { (c) } }))
            @if let Some(n) = v.notice { (crate::components::flash(n)) }
            // The errors of General and Sharing are in their dialogs,
            // rendered open; the other tabs' above their forms.
            @if !matches!(tab, SettingsTab::General | SettingsTab::Sharing) { (v.errors.summary()) }
            @match tab {
                SettingsTab::General => (general(p, v, &base)),
                SettingsTab::Install => (install(p, v, &base)),
                SettingsTab::Alerts => (alerts(p, v, &base)),
                SettingsTab::Sharing => (sharing(v, &base)),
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

/// The chip of [`setup_chip`] from its counts (the Focus board keeps only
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

/// *General*: the setup steps while some are left, then the project's
/// name and address as values, edited in a dialog (v3 B6).
fn general(p: &ProjectInfo<'_>, v: &SettingsView<'_>, base: &str) -> Markup {
    use crate::components::{ActionDialog, Edit, summary_card};
    let er = &v.errors;
    let detected = html! {
        "The app address gives the project its icon (the app's favicon). Empty: "
        @match v.detected_url { Some(u) => { "detected from pageviews, " span.mono { (u) } "." }, None => "detected from pageviews once some arrive." }
    };
    let address = html! {
        @match (v.app_url, v.detected_url) {
            (Some(u), _) => span.mono { (u) },
            (None, Some(u)) => { span.mono { (u) } span.muted { " · detected from pageviews" } },
            (None, None) => span.muted { "Not known yet: detected once pageviews arrive" },
        }
    };
    let edit = v.admin.then(|| Edit {
        dialog: ActionDialog {
            id: "project-edit",
            icon: "edit",
            label: "Edit the project",
            action: base,
            submit: "Save",
            note: html! { "Changes apply to every board of this project." },
            open: !er.is_empty(),
        },
        fields: html! {
            (er.summary())
            div.form-grid {
                label.field { "Name" (er.message("project-name"))
                    input #project-name type="text" name="name" value=[er.value("project-name", Some(p.name))] required maxlength="80"
                        aria-invalid=[er.invalid("project-name")] aria-describedby=[er.described_by("project-name")]; }
                label.field { "App address"
                    (er.message("project-url"))
                    input #project-url type="url" name="app_url" value=[er.value("project-url", v.app_url)] placeholder=(v.detected_url.unwrap_or("https://app.example.com")) maxlength="200"
                        aria-invalid=[er.invalid("project-url")] aria-describedby=[er.described_by("project-url")];
                    small { (detected) }
                }
            }
        },
        more: html! {},
    });
    html! {
        @if !v.setup.is_empty() && !setup_complete(&v.setup) {
            (setup_progress(&v.setup, Some(&format!("/p/{}/setup", url_enc(p.id)))))
        }
        // Links to `#project` land on the card, for admins and viewers.
        (summary_card("project", "gear", "Project", &[("Name", html! { (p.name) }), ("App address", address)], edit.as_ref()))
    }
}

/// *Install*: one card per method, the wiring check, and the key.
fn install(p: &ProjectInfo<'_>, v: &SettingsView<'_>, base: &str) -> Markup {
    let script = format!(
        r#"<script src="{}/c.js" data-key="{}" defer></script>"#,
        v.host, p.key
    );
    let npm = format!(
        "import {{ init }} from '@openlens-obs/web';\ninit({{ host: '{}', key: '{}' }});",
        v.host, p.key
    );
    let server = format!("OPENLENS_HOST={}\nOPENLENS_KEY={}", v.host, p.key);
    // Events arriving: the snippets are done with; the check leads and
    // the snippets fold under one line, for the next app.
    let receiving = v.checks.iter().any(|(_, n, _)| *n > 0);
    let snippets = html! {
        section.card.wide #install {
            h2.sky { (icon("code")) "Script tag" }
            p.small { "In every page's " code { "<head>" } ". Capture key " code.mono { (p.key) } " (public: it only sends events)." }
            pre.snippet { code { (script) } }
            p.muted.small { "One click selects the whole snippet. Agents: " a href={ (v.host) "/agents.md" } { "the wiring guide" } "." }
        }
        section.card.wide {
            h2.sky { (icon("code")) "npm" }
            pre.snippet { code { (npm) } }
        }
        section.card.wide {
            h2.sky { (icon("code")) "Server SDKs (Node, Python, Go, Ruby, PHP)" }
            pre.snippet { code { (server) } }
        }
    };
    let check = html! {
        section.card.wide {
            h2.mint { (icon("task")) "Wiring check" }
            p.muted.small { "Last 24 hours, all environments (what " code { "openlens-cli verify" } " checks)." }
            ul.checks {
                @for (label, n, hint) in v.checks {
                    li.ok[*n > 0] {
                        (icon(if *n > 0 { "task" } else { "alert" }))
                        span { strong { (label) } " " (compact(*n)) }
                        @if *n == 0 { span.muted.small { " · " (hint) } }
                    }
                }
                li.ok[v.map_version.is_some()] {
                    (icon(if v.map_version.is_some() { "task" } else { "alert" }))
                    span { strong { "Feature map" } " " @match v.map_version { Some(n) => { "v" (n) }, None => "none" } }
                    @if v.map_version.is_none() { span.muted.small { " · push one with " code { "openlens-cli map push" } } }
                }
            }
        }
    };
    html! {
        @if receiving {
            (check)
            details.install-more {
                summary { "Install snippets · script tag, npm, server SDKs · capture key " code.mono { (p.key) } }
                (snippets)
            }
        } @else {
            (snippets)
            (check)
        }
        @if v.admin {
            // Rotating is confirmed in the same dialog as every destructive
            // action (#681): `?confirm=rotate`, then `rotate` typed.
            @let page = format!("{base}/install");
            @let what = "The old key stops working at once: every app must get the new one. Events sent with the old key are refused from then on.";
            (crate::detail::danger_zone("key-h", "Danger zone", crate::detail::danger_item("Rotate the capture key",
                html! { "Now " code.mono { (p.key) } ". A new key replaces it everywhere at once; events sent with the old one are refused from then on." },
                html! { a.btn.danger-btn href=(crate::detail::confirm_href(&page, Confirm::Rotate)) { "Rotate the key…" } })))
            @if v.confirm == Some(Confirm::Rotate) {
                (crate::detail::word_dialog("Rotate the capture key?", html! { (what) },
                    &format!("{base}/rotate-key"), Confirm::Rotate, "Rotate the key", &page))
            }
        }
    }
}

/// One alert type: its on/off switch, what it watches, and its fields.
fn alert_row(name: &str, on: bool, label: &str, help: &str, fields: Markup) -> Markup {
    html! {
        li {
            label.switch {
                input type="checkbox" role="switch" name=(name) checked[on];
                span { b { (label) } small { (help) } }
            }
            div.form-grid { (fields) }
        }
    }
}

/// *Alerts* (#256): what is watched, the quiet hours and email as values,
/// edited in a dialog (v3 B6) with one row per alert type; the channels.
fn alerts(p: &ProjectInfo<'_>, v: &SettingsView<'_>, base: &str) -> Markup {
    use crate::components::{ActionDialog, Edit, summary_card};
    let a = &v.alerts;
    let mut watched = [
        (a.down, "app down"),
        (a.traffic, "traffic stopped"),
        (a.regressions, "regressions and new errors"),
        (a.failing, "failing requests"),
        (a.cert, "certificate expiring"),
        (a.budget_spent, "error budget spent"),
        (a.budget_burn, "error budget burning fast"),
    ]
    .into_iter()
    .filter_map(|(on, name)| on.then_some(name))
    .collect::<Vec<_>>()
    .join(", ");
    if let Some(c) = watched.get_mut(..1) {
        c.make_ascii_uppercase();
    }
    let watching = html! {
        @if watched.is_empty() { span.muted { "Nothing" } }
        @else {
            (watched)
            @if a.down { span.muted { " · down announced after " (a.down_wait) " min" } }
        }
    };
    let health = html! {
        @match (&a.health_detected, a.health_path.as_str()) {
            (Some(d), "" | "/") => { code { (d) } span.muted { " · found on the app" } },
            (_, path) => code { (if path.is_empty() { "/" } else { path }) },
        }
    };
    let quiet = html! {
        @match a.quiet {
            Some((from, to)) => (format!("{from:02}:00 to {to:02}:00 UTC")),
            None => span.muted { "None" },
        }
    };
    let email = html! {
        @match (a.email, a.smtp) {
            (true, true) => "On",
            (true, false) => { "On" span.muted { " · SMTP not set: no email goes out" } },
            (false, _) => "Off",
        }
    };
    let action = format!("{base}/alerts");
    // A refused save (v3 B6) keeps what was typed under `alerts-<name>`:
    // the dialog comes back open with it, the rows above still say what
    // is saved.
    let er = &v.errors;
    let failed = er.value("alerts-down_wait", None).is_some();
    let typed;
    let a = if failed {
        let on = |name: &str| er.value(&format!("alerts-{name}"), None) == Some("on");
        let hour = |name: &str| {
            er.value(&format!("alerts-{name}"), None)
                .and_then(|h| h.parse::<u8>().ok())
        };
        typed = AlertsView {
            down: on("down"),
            down_wait: er
                .value("alerts-down_wait", None)
                .and_then(|w| w.parse().ok())
                .unwrap_or(a.down_wait),
            traffic: on("traffic"),
            regressions: on("regressions"),
            cert: on("cert"),
            failing: on("failing"),
            budget_spent: on("budget_spent"),
            budget_burn: on("budget_burn"),
            quiet: hour("quiet_start").zip(hour("quiet_end")),
            health_path: er
                .value("alerts-health_path", None)
                .unwrap_or_default()
                .to_owned(),
            email: on("email"),
            channels: None,
            ..a.clone()
        };
        &typed
    } else {
        a
    };
    let edit = v.admin.then(|| Edit {
        dialog: ActionDialog {
            id: "alerts-edit",
            icon: "edit",
            label: "Edit the alerts",
            action: &action,
            submit: "Save",
            note: html! { "One message when an incident starts, one when it ends." },
            open: failed,
        },
        fields: html! {
            ul.alert-rows {
                (alert_row("down", a.down, "App down", "Checked every minute at the app address (needed).", html! {
                    label.field { "Announce after (min)" input type="number" name="down_wait" min="1" max="60" value=(a.down_wait); small { "A shorter outage stays quiet." } }
                    label.field { "Health path" input type="text" name="health_path" value=(a.health_path) maxlength="200" list="health-paths"; small { @if let Some(d) = &a.health_detected { "Auto: " code { (d) } ". Set a path to override it." } @else { "Leave / to let OpenLens find a health route. A 4xx counts as down." } } }
                }))
                (alert_row("traffic", a.traffic, "Traffic stopped", "Much longer than usual, after four weeks of history.", html! {}))
                (alert_row("regressions", a.regressions, "Regressions and new errors", "Checked every hour: more errors after a release or a flag, pages turning slow, a new error hitting several users.", html! {}))
                (alert_row("failing", a.failing, "Failing requests spike", "Many more failed requests than usual.", html! {}))
                (alert_row("cert", a.cert, "Certificate expiring", "14 days before it ends.", html! {}))
                (alert_row("budget_spent", a.budget_spent, "Error budget spent", "With an availability target (Uptime): once, when its 30-day budget is used up.", html! {}))
                (alert_row("budget_burn", a.budget_burn, "Error budget burning fast", "At the last day's rate, what is left of the budget is gone within 2 days.", html! {}))
            }
            datalist id="health-paths" { option value="/api/health" {} option value="/health" {} option value="/healthz" {} option value="/readyz" {} option value="/" {} }
            fieldset {
                legend { "Quiet hours" }
                div.form-grid {
                    label.field { "From" (hour_select("quiet_start", a.quiet.map(|q| q.0))) small { "In UTC." } }
                    label.field { "To" (hour_select("quiet_end", a.quiet.map(|q| q.1))) small { "Down and an expired certificate always go out." } }
                }
            }
            fieldset {
                legend { "Channels" }
                label.switch {
                    input type="checkbox" role="switch" name="email" checked[a.email];
                    span { b { "Email" } small { @if a.smtp { "To the alert list, the digest list, or the admins." } @else { "SMTP not set: no email goes out." } } }
                }
                p.small.muted { "Webhooks and ntfy topics are alert channels, in their card below." }
            }
        },
        more: html! {},
    });
    html! {
        // Each value says what is watched; the line, how often.
        (summary_card("alerts", "bolt", "Alerts", &[
            ("Watching", watching),
            ("Health path", health),
            ("Quiet hours", quiet),
            ("Email", email),
        ], edit.as_ref()))
        p.small.muted { "OpenLens checks the app address every minute (" a href={ "/p/" (p.id) "/uptime" } { "Uptime" } ") and reads the board every hour. One message when an incident starts, one when it ends." }
        @if let Some(c) = &a.channels { (c) }
        @if v.admin {
            section.card.wide {
                form.inline method="post" action={ (base) "/alerts/test" } { button.soft type="submit" { "Send a test alert on every channel" } }
                details {
                    summary.muted.small { "Where alerts go, and when they wait" }
                    p.muted.small { "Emails go to " code { "OPENLENS_ALERT_TO" } " (or the digest list, or the admins). ntfy: a topic on ntfy.sh, or a full https:// topic URL of your own server; install the ntfy app to get pushes on a phone. Quiet hours (UTC) hold non-urgent alerts until they end; " em { "down" } " and an expired certificate always go out. An incident that lasts is repeated at most once an hour." }
                }
            }
        }
    }
}

/// *Sharing* (#229): the share links as a table, a new one made in a
/// dialog (v3 B6).
fn sharing(v: &SettingsView<'_>, base: &str) -> Markup {
    let page = format!("{base}/sharing");
    let make = format!("{base}/share");
    // A refused link (v3 B6) comes back with its dialog open, the error
    // inside and what was typed.
    let er = &v.errors;
    let failed = !er.is_empty();
    let scope = er.value("share-scope", None).unwrap_or("board");
    html! {
        @if let Some(card) = &v.status_page { (card) }
        @if !v.admin { section.card { p.muted { "Admins make and revoke share links." } } }
        @if v.admin {
            p.small #share { "A read-only link to the Focus board or the weekly digest, for people without an account: no SQL, people, replays or settings behind it. Filters are fixed when the link is made." }
            (crate::components::action_dialog(
                &crate::components::ActionDialog {
                    id: "share-new",
                    icon: "plus",
                    label: "Make a share link",
                    action: &make,
                    submit: "Make a link",
                    note: html! { "Anyone with the link reads what it shows, until it expires or is revoked." },
                    open: failed,
                },
                html! {
                    (er.summary())
                    div.form-grid {
                        fieldset.field {
                            legend { "What" }
                            div.seg {
                                label { input type="radio" name="scope" value="board" checked[scope != "digest"]; "Focus board" }
                                label { input type="radio" name="scope" value="digest" checked[scope == "digest"]; "Weekly digest" }
                            }
                        }
                        label.field { "Release" input #share-release type="text" name="release" placeholder="all" maxlength="100" list="share-releases" value=[er.value("share-release", None)]; small { "Empty: every release." } }
                        label.field { "Expires after (days)" (er.message("share-days"))
                            input #share-days type="number" name="days" min="0" max="366" value=(er.value("share-days", None).unwrap_or("30"))
                                aria-invalid=[er.invalid("share-days")] aria-describedby=[er.described_by("share-days")];
                            small { "0: never." } }
                        label.field { "May be embedded on" (er.message("share-embed"))
                            input #share-embed type="text" name="embed" placeholder="https://intranet.example.com" maxlength="500" list="embed-on" value=[er.value("share-embed", None)]
                                aria-invalid=[er.invalid("share-embed")] aria-describedby=[er.described_by("share-embed")];
                            small { "Empty: it cannot be embedded in another site." } }
                    }
                    datalist id="share-releases" { @for r in v.releases { option value=(r) {} } }
                    datalist id="embed-on" { @if let Some(u) = v.app_url.or(v.detected_url) { option value=(u) {} } }
                },
            ))
            @if !v.shares.is_empty() {
                section.card.wide {
                    h2.sky { (icon("route")) "Links" }
                    div.table-scroll { table.plain {
                        thead { tr { th { "What" } th { "Release" } th { "Embed" } th { "Expires" } th { "By" } th { span.sr-only { "Actions" } } } }
                        tbody { @for l in &v.shares {
                            tr {
                                td { (l.scope) } td.small { (l.release.as_deref().unwrap_or("all")) } td.small { (l.embed.as_deref().unwrap_or("no")) }
                                td.small { @match l.expires_at { Some(t) => (chrono::DateTime::from_timestamp(t, 0).map_or_else(String::new, |d| d.format("%Y-%m-%d").to_string())), None => "never" } }
                                td.small { (l.created_by) }
                                td { a.btn.ghost href=(crate::detail::confirm_item_href(&page, Confirm::Revoke, &l.id)) { "Revoke…" } }
                            }
                        } }
                    } }
                }
            }
            // `?confirm=revoke&item=<id>`: the dialog revoking that link (#681).
            @for l in v.shares.iter().filter(|l| Pending::asks(v.pending.as_ref(), Confirm::Revoke, &l.id)) {
                (crate::detail::word_dialog(&format!("Revoke this {} link?", l.scope),
                    html! { "Whoever has it can no longer read what it shows. There is no undo: make a new link to share again." },
                    &format!("{base}/share/{}/revoke", crate::url_enc(&l.id)), Confirm::Revoke, "Revoke", &page))
            }
        }
    }
}

/// *Data*: explore, export, and the project's deletion.
fn data(p: &ProjectInfo<'_>, v: &SettingsView<'_>, base: &str) -> Markup {
    html! {
        @if v.admin {
            section.card.wide {
                h2.violet { (icon("code")) "Explore the data" }
                p { a.btn href={ "/p/" (p.id) "/sql" } { "Read-only SQL" } " " a.btn href={ "/p/" (p.id) "/breakdown?by=role" } { "Break down" } }
            }
        }
        form.card.wide.form-card method="get" action={ "/p/" (p.id) "/export" } aria-labelledby="export-h" {
            div.section-head { h2 #export-h { (icon("down")) "Export" } }
            div.form-grid {
                label.field { "Day" input type="date" name="date" value=(v.yesterday) required; small { "A UTC day: one partition of events." } }
            }
            (form_foot("Download NDJSON", html! { "One line per event of that day, up to 500,000." }))
        }
        @if v.admin {
            @let page = format!("{base}/data");
            @let what = "Removes its events, replays, source maps, people, flags, surveys and feature map. There is no undo (backups excepted).";
            (crate::detail::danger_zone("data-danger", "Danger zone", crate::detail::danger_item("Delete the project",
                html! { (what) },
                html! { a.btn.danger-btn href=(crate::detail::confirm_href(&page, Confirm::Delete)) { "Delete the project…" } })))
            @if v.confirm == Some(Confirm::Delete) {
                (crate::detail::confirm_dialog(&format!("Delete {}?", p.name), html! { (what) },
                    crate::detail::typed_form(&format!("{base}/delete"), p.name, "Delete forever", &page)))
            }
        }
    }
}

#[cfg(test)]
#[path = "project_settings_tests.rs"]
pub(crate) mod tests;
