//! Alerts as commands (#256, #227, #266, #410), moved out of the server as
//! is (#499): a project's alert settings, the app's status and its uptime,
//! a test message, and the logic of the minute pass (incidents that open
//! and close with one message each, and quiet hours).
//!
//! These alerts are facts (#1143, D-204): the app does not answer, a
//! certificate expires, an error budget the owner set is spent. What is
//! too much, too late or too silent is a rule of the project
//! ([`crate::rules`]); the alerts that judged it on limits of our own
//! became drafts ([`crate::rules::upgrade`]).
//!
//! The process that runs them (the server) keeps the transports: the
//! probe of the app address, the certificate check, and sending a message
//! by email, webhook or ntfy ([`Host::send_alert`]). It also keeps the
//! schedule: its minute job calls the functions here.
//!
//! A non-production environment with a monitor (#410, Settings →
//! Environments) gets its own probe and certificate check, as incidents
//! `env:<env>:down|cert|cert_expired`, announced only at the `notify`
//! level; at `log` they are recorded on Uptime and never sent.

use openlens_meta::{Check, Meta, MetaError, Project};
use serde::{Deserialize, Serialize};

use super::maintenance::MaintenanceWindow;
use super::{Access, Caller, Command, Error, Host};
use crate::environments::{NOTIFY, incident_rule, split_incident_rule};
use crate::maintenance::{PRODUCTION, counted, overlap_seconds, running_at};

pub mod change;
pub mod email;
pub mod health;
mod quiet;
mod unwatched;
pub use quiet::{flush_queue, notify};
pub use unwatched::close_unwatched;

/// One project's alert settings (`project:<id>:alerts`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    /// Probe the app address every minute and alert when it is down.
    pub down: bool,
    /// Minutes an incident lasts before it is announced.
    pub down_wait: u32,
    /// Warn when the app's TLS certificate expires within 14 days (#266).
    pub cert: bool,
    /// Alert when an environment with an availability target has spent
    /// its 30-day error budget (#560).
    pub budget_spent: bool,
    /// Quiet hours in UTC (`[start, end)`, hours 0–23, D-137):
    /// non-urgent alerts raised then wait until they end. *Down* and an
    /// expired certificate are never held.
    pub quiet: Option<(u8, u8)>,
    /// Path the probe asks for. `/` (the default) leaves it to detection
    /// among the fixed health routes, `/` when none qualifies (#863,
    /// [`health`]); any other path is the override.
    pub health_path: String,
    /// Email the alerts (when SMTP is set). Webhooks and ntfy topics are
    /// alert channels, N per project and per instance (#800,
    /// [`super::alert_channels`]).
    pub email: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            down: true,
            down_wait: 2,
            cert: true,
            budget_spent: true,
            quiet: None,
            health_path: "/".into(),
            email: true,
        }
    }
}

/// The settings that were alerts on limits of our own (#1143): rules
/// replace them.
pub const REPLACED: [&str; 4] = ["traffic", "regressions", "failing", "budget_burn"];

/// Why the setting `name` cannot be set any more; none for the others.
#[must_use]
pub fn replaced(name: &str) -> Option<String> {
    REPLACED.contains(&name).then(|| {
        format!(
            "`{name}` is not a setting any more, nothing was changed: alert rules replace it (#1143). If it was on, its former values wait as a draft: `alert_rules` with view: drafts, or GET /api/projects/{{id}}/alert-rule-drafts"
        )
    })
}

impl Settings {
    /// The project's settings, or the defaults when it set none.
    ///
    /// # Errors
    /// They cannot be read: that is not a project that set none.
    pub fn read(meta: &Meta, project: &str) -> Result<Self, MetaError> {
        Self::parse(meta.project_setting(project, "alerts")?)
    }

    /// The settings from what is stored.
    fn parse(stored: Option<String>) -> Result<Self, MetaError> {
        stored.map_or_else(
            || Ok(Self::default()),
            |j| {
                serde_json::from_str(&j)
                    .map_err(|_| MetaError::Invalid("the stored alert settings cannot be read"))
            },
        )
    }

    /// [`Self::read`] for the passes, which go on with the defaults.
    #[must_use]
    pub fn load(meta: &Meta, project: &str) -> Self {
        Self::read(meta, project).unwrap_or_default()
    }

    /// Check the settings before they are stored.
    ///
    /// # Errors
    /// What is wrong, for the person.
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=60).contains(&self.down_wait) {
            return Err("wait 1 to 60 minutes".into());
        }
        if !self.health_path.starts_with('/')
            || self.health_path.len() > 200
            || self.health_path.contains(['\n', ' ', '#'])
        {
            return Err("the health path starts with / (for example /healthz)".into());
        }
        if self.quiet.is_some_and(|(a, b)| a > 23 || b > 23 || a == b) {
            return Err("quiet hours: two different hours, 0 to 23".into());
        }
        Ok(())
    }
}

/// The app's state for the status chip and the API.
#[derive(Debug, Clone, Serialize)]
pub struct Status {
    /// `up`, `down` (the probe says so; missing traffic never does,
    /// D-196), `maintenance` (a planned window covers production now,
    /// #563), `unknown` (no probe yet) or `off` (no address).
    pub state: &'static str,
    /// Since when (Unix seconds), when known.
    pub since: Option<i64>,
    /// Open incidents: (rule, started_at, cause).
    pub open: Vec<(String, i64, String)>,
    /// Maintenance windows running now or starting within 7 days, any
    /// component (#563), dates in UTC (D-137).
    pub maintenance: Vec<MaintenanceWindow>,
    /// Alert channels serving the project that failed their last 5
    /// messages (#800): their label or masked target.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub failing_channels: Vec<String>,
    /// When production's last event arrived (Unix seconds), over the last
    /// 28 days: a figure, never a state. None when it was not read
    /// ([`status`] reads no event, [`status_now`] does) or there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_event: Option<i64>,
    /// Drafts made from the alerts an upgrade stopped (#1143) that nobody
    /// has decided on yet.
    #[serde(skip_serializing_if = "none_left")]
    pub stopped_alerts: usize,
}

fn none_left(n: &usize) -> bool {
    *n == 0
}

/// [`status`], with when production's last event arrived.
pub async fn status_now<H: Host>(host: &H, project: &str) -> Status {
    let last_event = crate::reads::last_event(host.query(), project).await;
    Status {
        last_event,
        ..status(host.meta(), project)
    }
}

/// [`status`] for a page of a kept board, with the last event `kept` with
/// it: the state is read now, no event is.
#[must_use]
pub fn status_kept(m: &Meta, project: &str, kept: Option<&Status>) -> Status {
    Status {
        last_event: kept.and_then(|s| s.last_event),
        ..status(m, project)
    }
}

/// The app's state now: *down* only when the probe says so.
#[must_use]
pub fn status(m: &Meta, project: &str) -> Status {
    let now = chrono::Utc::now().timestamp();
    let open: Vec<(String, i64, String)> = m
        .incidents(project, now)
        .unwrap_or_default()
        .into_iter()
        .filter(|i| i.2.is_none())
        .map(|i| (i.0, i.1, i.3))
        .collect();
    let has_url = m
        .project_setting(project, "app_url")
        .ok()
        .flatten()
        .is_some();
    let last = m.checks(project, now - 600).unwrap_or_default();
    // Dates in UTC: a project owns no zone (D-137).
    let tz = "UTC";
    let windows = m
        .maintenance_windows(project, now, now + 7 * 86400)
        .unwrap_or_default();
    let planned = running_at(&windows, PRODUCTION, now);
    let st = if planned.is_some() {
        "maintenance"
    } else if open.iter().any(|o| o.0 == "down") {
        "down"
    } else if !has_url && last.is_empty() {
        "off"
    } else if last.is_empty() {
        "unknown"
    } else {
        "up"
    };
    Status {
        state: st,
        since: planned.map(|w| w.starts_at).or_else(|| {
            // Missing traffic says nothing about the app (#1151, D-196).
            open.iter()
                .find(|o| o.0 == "down")
                .or(open.first())
                .map(|o| o.1)
        }),
        maintenance: windows
            .iter()
            .map(|w| MaintenanceWindow::of(w, now, tz))
            .collect(),
        open,
        failing_channels: super::alert_channels::routing::failing(m, project),
        last_event: None,
        stopped_alerts: crate::rules::upgrade::to_review(m, project),
    }
}

async fn project<H: Host>(host: &H, id: &str) -> Result<Project, Error> {
    host.project(id).await.ok_or(Error::NotFound)
}

/// A project, for the commands that only name it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectInput {
    /// Project id.
    pub project: String,
}

/// `alerts.status`: up, down, unknown or off, with the open incidents.
pub struct GetStatus;

impl Command for GetStatus {
    const NAME: &'static str = "alerts.status";
    const ACCESS: Access = Access::Read;
    type Input = ProjectInput;
    type Output = Status;

    async fn run<H: Host>(host: &H, _: &Caller, input: ProjectInput) -> Result<Status, Error> {
        let p = project(host, &input.project).await?;
        Ok(status_now(host, &p.id).await)
    }
}

/// An incident on the Uptime page.
#[derive(Debug, Clone, Serialize)]
pub struct UptimeIncident {
    /// Its rule (`down`, `traffic`, `insight:…`, `env:<env>:down`…).
    pub rule: String,
    /// Start (Unix seconds).
    pub start: i64,
    /// End (Unix seconds), while it is not open.
    pub end: Option<i64>,
    /// How long it lasted, or has lasted so far, in minutes.
    pub minutes: i64,
    /// What happened.
    pub cause: String,
    /// It started during planned maintenance of its component (#563): it
    /// was not announced while the window ran.
    pub planned: bool,
}

/// What the Uptime page shows (#256).
#[derive(Debug, Clone, Serialize)]
pub struct Uptime {
    /// The app's state now.
    pub status: Status,
    /// The address the probe asks for, when the probe is on.
    pub url: Option<String>,
    /// Availability of production over the last day and week: time up
    /// over time measured, the figure of the Availability block (D-145),
    /// planned maintenance left out (#563, D-076); with the project's
    /// switch on, a declared run missed or a failed run counts as down time
    /// (#609, D-204).
    /// `None` until half the window is measured.
    pub avail: (Option<f64>, Option<f64>),
    /// The figures behind [`Self::avail`] (`24h`, then `7d`): time
    /// measured, whether the window is fully measured. Empty when the
    /// store could not be read.
    pub windows: Vec<crate::slo::WindowFigure>,
    /// Seconds of planned maintenance of production left out of the
    /// availability of the last day and week.
    pub maintenance_left_out: (i64, i64),
    /// Planned and running maintenance windows, and those ended within 7
    /// days, by start (dates in UTC, D-137).
    pub maintenance: Vec<MaintenanceWindow>,
    /// Median and 95th percentile response time over the last day (ms).
    pub ms: (Option<i64>, Option<i64>),
    /// Incidents of the last 30 days.
    pub incidents: Vec<UptimeIncident>,
    /// The last 15 checks, latest first.
    pub last: Vec<Check>,
    /// What could not be read, so that nobody takes it for fine: `checks`,
    /// `incidents`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<&'static str>,
}

impl Uptime {
    /// Since when the app answers again (Unix seconds): the end of the last
    /// time it was down, over the last 30 days. None when it is not up, or
    /// when nothing says it was down.
    #[must_use]
    pub fn up_since(&self) -> Option<i64> {
        (self.status.state == "up")
            .then(|| {
                self.incidents
                    .iter()
                    .filter(|i| i.rule == "down")
                    .filter_map(|i| i.end)
                    .max()
            })
            .flatten()
    }
}

/// `alerts.uptime`: the status, availability, response times, incidents
/// and last checks of a project.
pub struct GetUptime;

impl Command for GetUptime {
    const NAME: &'static str = "alerts.uptime";
    const ACCESS: Access = Access::Read;
    type Input = ProjectInput;
    type Output = Uptime;

    async fn run<H: Host>(host: &H, _: &Caller, input: ProjectInput) -> Result<Uptime, Error> {
        let p = project(host, &input.project).await?;
        let status = status_now(host, &p.id).await;
        Ok(uptime(host.meta(), &p.id, status))
    }
}

/// What the Uptime page shows of a project whose state is `status`: what is
/// stored, no event is read.
#[must_use]
pub fn uptime(meta: &Meta, project: &str, status: Status) -> Uptime {
    let at = chrono::Utc::now();
    let now = at.timestamp();
    let settings = Settings::load(meta, project);
    let url = meta
        .project_setting(project, "app_url")
        .ok()
        .flatten()
        .filter(|_| settings.down)
        .map(|o| format!("{o}{}", health::probe_path(meta, project, &settings)));
    let mut unread = Vec::new();
    let all = meta.checks(project, now - 7 * 86400).unwrap_or_else(|_| {
        unread.push("checks");
        Vec::new()
    });
    let incidents = meta
        .incidents(project, now - 30 * 86400)
        .unwrap_or_else(|_| {
            unread.push("incidents");
            Vec::new()
        });
    // Planned maintenance is not counted (#563, D-076).
    let windows = meta
        .maintenance_windows(
            project,
            now - 7 * 86400,
            now + super::maintenance::MAX_AHEAD_DAYS * 86400,
        )
        .unwrap_or_default();
    let week_refs = counted(&all, &windows, PRODUCTION);
    let day: Vec<&Check> = week_refs
        .iter()
        .copied()
        .filter(|c| c.0 >= now - 86400)
        .collect();
    let incident_windows = meta
        .maintenance_windows(project, now - 30 * 86400, now)
        .unwrap_or_default();
    // One definition on the page (D-145): the tiles read the
    // Availability block's figures (job check-ins in them when the
    // project says so, #609, D-086).
    let figures: Vec<crate::slo::WindowFigure> =
        crate::slo::day_and_week(meta, project, PRODUCTION, at)
            .map(|(d, w)| vec![d, w])
            .unwrap_or_default();
    let of = |label: &str| {
        figures
            .iter()
            .find(|w| w.label == label)
            .and_then(|w| w.availability)
    };
    let avail = (of("24h"), of("7d"));
    let mut ms: Vec<i64> = day.iter().filter_map(|c| c.3).collect();
    ms.sort_unstable();
    let pct = |q: f64| {
        (!ms.is_empty())
            .then(|| {
                ms.get(((ms.len() - 1) as f64 * q).round() as usize)
                    .copied()
            })
            .flatten()
    };
    Uptime {
        status,
        url,
        avail,
        windows: figures,
        maintenance_left_out: (
            overlap_seconds(&windows, PRODUCTION, now - 86400, now),
            overlap_seconds(&windows, PRODUCTION, now - 7 * 86400, now),
        ),
        maintenance: windows
            .iter()
            .map(|w| MaintenanceWindow::of(w, now, "UTC"))
            .collect(),
        ms: (pct(0.5), pct(0.95)),
        incidents: incidents
            .into_iter()
            .map(|(rule, start, end, cause, _)| UptimeIncident {
                minutes: (end.unwrap_or(now) - start).max(0) / 60,
                planned: crate::maintenance::held_component(&rule)
                    .is_some_and(|c| running_at(&incident_windows, c, start).is_some()),
                rule,
                start,
                end,
                cause,
            })
            .collect(),
        last: all.iter().rev().take(15).cloned().collect(),
        unread,
    }
}

/// What `alerts.settings` answers: the settings, and how the last email went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SettingsAnswer {
    /// The settings.
    #[serde(flatten)]
    pub settings: Settings,
    /// The last alert email of the project (#1407). It is read, never set.
    pub email_delivery: email::LastEmail,
}

/// `alerts.settings`: a project's alert settings (the defaults when it
/// set none), and its last alert email.
pub struct GetSettings;

impl Command for GetSettings {
    const NAME: &'static str = "alerts.settings";
    const ACCESS: Access = Access::Read;
    type Input = ProjectInput;
    type Output = SettingsAnswer;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: ProjectInput,
    ) -> Result<SettingsAnswer, Error> {
        let settings = Settings::read(host.meta(), &input.project)
            .map_err(|e| Error::Storage(e.to_string()))?;
        let sent = host
            .meta()
            .alert_emails(&input.project)
            .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(SettingsAnswer {
            settings,
            email_delivery: email::last(host.instance_facts().smtp, sent.into_iter().next()),
        })
    }
}

/// The input of `alerts.set`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetSettingsInput {
    /// Project id.
    pub project: String,
    /// The settings to change, by name; the others stay as they are.
    #[serde(flatten)]
    pub change: serde_json::Map<String, serde_json::Value>,
}

/// `alerts.set`: change some of a project's alert settings, once checked,
/// and answer them all.
pub struct SetSettings;

impl Command for SetSettings {
    const NAME: &'static str = "alerts.set";
    const ACCESS: Access = Access::Write;
    type Input = SetSettingsInput;
    type Output = Settings;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: SetSettingsInput,
    ) -> Result<Settings, Error> {
        let p = project(host, &input.project).await?;
        change::store(host.meta(), &p.id, &input.change)
    }
}

/// How one channel took a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Delivery {
    /// `email`, `webhook` or `ntfy`.
    pub channel: String,
    /// Why it was not delivered.
    pub error: Option<String>,
    /// The alert channel's id and masked target (#800); none for email.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<(i64, String)>,
    /// The HTTP status the target answered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    /// It failed with a 5xx or a timeout and is tried again (#800).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub retrying: bool,
}

/// `alerts.test`: one message on every channel that serves the project
/// (email, its own and inherited alert channels). Empty when none does.
pub struct Test;

impl Command for Test {
    const NAME: &'static str = "alerts.test";
    const ACCESS: Access = Access::Write;
    type Input = ProjectInput;
    type Output = Vec<Delivery>;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: ProjectInput,
    ) -> Result<Vec<Delivery>, Error> {
        let p = project(host, &input.project).await?;
        let msg = super::alert_channels::Message {
            title: format!("🔔 Test alert for {}", p.name),
            body: "This is a test from OpenLens: alerts reach you here.".into(),
            project: p.id,
            rule: "test".into(),
            ..Default::default()
        };
        Ok(host.send_alert(&msg).await)
    }
}

// The minute pass: plain functions the server's job calls (a schedule,
// not a command, like goals' hourly pass).

fn label(rule: &str) -> &'static str {
    if let Some((_, check)) = split_incident_rule(rule) {
        return label(check);
    }
    match rule {
        "down" => "is down",
        r if r.starts_with("guardrail:") => "has a goal guardrail breached",
        "cert" => "has a certificate about to expire",
        "cert_expired" => "has an expired certificate",
        "budget_spent" => "has spent its error budget",
        r if r.starts_with("job:") && r.ends_with(":missed") => "has a job that did not run",
        r if r.starts_with("job:") && r.ends_with(":failed") => "has a job that failed",
        _ => "has a problem",
    }
}

/// An error budget rule (#560): announced once, never reminded.
fn budget(rule: &str) -> bool {
    split_incident_rule(rule)
        .map_or(rule, |(_, c)| c)
        .starts_with("budget_")
}

/// Is an incident of this rule announced? Production's always are; a
/// monitored environment's only at the `notify` level (#410).
fn announced<H: Host>(host: &H, project: &str, rule: &str) -> bool {
    split_incident_rule(rule).is_none_or(|(env, _)| host.alert_level(project, env) == NOTIFY)
}

/// Open the rule's incident when `failing`, close it when not; announce
/// it once it has lasted `wait` seconds, and announce its end if it was.
/// During a planned maintenance window of its component (#563, D-076)
/// the incident opens but is neither announced nor reminded; still
/// failing when the window ends, it is announced from then.
pub async fn track<H: Host>(
    host: &H,
    project: &str,
    name: &str,
    rule: &str,
    failing: bool,
    cause: &str,
    wait: i64,
) {
    let now = chrono::Utc::now().timestamp();
    let seen = Seen {
        rule,
        failing,
        cause,
        wait,
    };
    track_at(host, project, name, &seen, now).await;
}

/// One check's result, as [`track`] takes it.
#[derive(Debug, Clone, Copy)]
pub struct Seen<'a> {
    /// The incident rule.
    pub rule: &'a str,
    /// Failing now.
    pub failing: bool,
    /// What happened.
    pub cause: &'a str,
    /// Seconds an incident lasts before it is announced.
    pub wait: i64,
}

/// [`track`] at `now` (Unix seconds).
pub async fn track_at<H: Host>(host: &H, project: &str, name: &str, seen: &Seen<'_>, now: i64) {
    let Seen {
        rule,
        failing,
        cause,
        wait,
    } = *seen;
    let m = host.meta();
    let open = m.open_incident(project, rule).ok().flatten();
    let env_name;
    let name = match split_incident_rule(rule) {
        Some((env, _)) => {
            env_name = format!("{name} ({env})");
            env_name.as_str()
        }
        None => name,
    };
    // At the `log` level an incident is recorded, never announced.
    let announce = announced(host, project, rule);
    // Planned maintenance holds it: recorded, not announced (#563).
    let held = crate::maintenance::holding(m, project, rule, now).is_some();
    // An alert rule speaks in its own words (#1139).
    let words = crate::rules::pass::title(m, project, rule);
    match (open, failing) {
        (None, true) => {
            let _ = m.start_incident(project, rule, now, cause);
        }
        (Some(_), true) if !announce || held => {}
        (Some((id, started, notified)), true) => {
            let since = chrono::DateTime::from_timestamp(started, 0)
                .map_or_else(String::new, |t| t.format("%Y-%m-%d %H:%M").to_string());
            if !notified && now - started >= wait {
                let _ = m.incident_notified(id, now);
                let title = words.map_or_else(
                    || format!("🔴 {name} {}", label(rule)),
                    |w| format!("🔴 {name}: {w}"),
                );
                let after = crate::maintenance::ended_between(m, project, rule, started, now)
                    .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
                    .map(|t| {
                        format!(
                            "\nStill failing after the planned maintenance that ended at {} UTC.",
                            t.format("%H:%M")
                        )
                    })
                    .unwrap_or_default();
                // Who to ask, when it is about a feature (#1113).
                let owner = crate::owners::line(host, project, rule).await;
                let body =
                    format!("Since {since} UTC: {cause}{after}{owner}\nSee Uptime in OpenLens.");
                notify(host, project, &title, &body, rule, false).await;
            } else if notified
                && !budget(rule)
                // A job's incident is announced once (#609, D-086).
                && !rule.starts_with("job:")
                && !rule.starts_with(crate::rules::PREFIX)
                && m.incident_last_notified(id)
                    .ok()
                    .flatten()
                    .is_some_and(|t| now - t >= 3600)
            {
                // Still going: a reminder at most every hour.
                let _ = m.incident_notified(id, now);
                let mins = (now - started).max(0) / 60;
                let title = format!(
                    "🔴 {name} still {} ({mins} min)",
                    label(rule)
                        .trim_start_matches("is ")
                        .trim_start_matches("has ")
                );
                let owner = crate::owners::line(host, project, rule).await;
                let body = format!("Since {since} UTC: {cause}{owner}");
                notify(host, project, &title, &body, rule, false).await;
            }
        }
        (Some((id, started, notified)), false) => {
            let _ = m.end_incident(id, now);
            if notified {
                let mins = (now - started).max(0) / 60;
                let title = match &words {
                    Some(w) => format!("✅ {name}, over: {w}"),
                    None if budget(rule) => format!("✅ {name}: error budget back on track"),
                    None => format!("✅ {name} is back"),
                };
                let what = words.as_deref().unwrap_or_else(|| label(rule));
                let owner = crate::owners::line(host, project, rule).await;
                let body = format!("The incident lasted {mins} min ({what}).{owner}");
                notify(host, project, &title, &body, rule, true).await;
            }
        }
        (None, false) => {}
    }
}

/// How old the check before may be to count as "in a row", in seconds:
/// several minutes, so a late or skipped round does not hide an outage
/// (#1158); past it, the app counts as not checked meanwhile.
const IN_A_ROW: i64 = 600;

/// Record a probe of production's app address and say whether it is
/// down: after two failed checks in a row; up after one success.
pub fn record_probe(
    meta: &Meta,
    project: &str,
    ok: bool,
    code: Option<u16>,
    ms: Option<i64>,
    err: Option<&str>,
) -> bool {
    let now = chrono::Utc::now().timestamp();
    let _ = meta.record_check(project, now, ok, code, ms, err);
    let recent = meta.checks(project, now - IN_A_ROW).unwrap_or_default();
    recent.len() >= 2 && recent.iter().rev().take(2).all(|c| !c.1)
}

/// Add a probe of a monitored environment to its last results (kept by
/// the caller, at most two) and say whether it is down: two failed checks
/// in a row, as for production.
pub fn push_env_check(last: &mut Vec<bool>, ok: bool) -> bool {
    last.push(ok);
    if last.len() > 2 {
        last.remove(0);
    }
    last.len() == 2 && last.iter().all(|ok| !ok)
}

/// The certificate checks of `origin`, whose certificate expires at `at`
/// (Unix seconds): `(rule, failing, cause)` for *about to expire* (within
/// 14 days) and *expired*. `env` names a monitored environment's rules
/// (#410); `None` is production's.
///
/// An expired certificate says nothing on the warning: one that is open
/// ends when the certificate is renewed, not when it runs out.
#[must_use]
pub fn cert_checks(env: Option<&str>, origin: &str, at: i64) -> Vec<(String, bool, String)> {
    let left = at - chrono::Utc::now().timestamp();
    let when = chrono::DateTime::from_timestamp(at, 0)
        .map_or_else(String::new, |t| t.format("%Y-%m-%d").to_string());
    let rule = |check: &str| env.map_or_else(|| check.to_owned(), |e| incident_rule(e, check));
    let expired = (
        rule("cert_expired"),
        left <= 0,
        format!("{origin}: the certificate expired on {when}"),
    );
    if left <= 0 {
        return vec![expired];
    }
    let days = left / 86_400;
    let expires = (
        rule("cert"),
        days <= 14,
        format!("{origin}: the certificate expires on {when} ({days} days)"),
    );
    vec![expires, expired]
}

#[cfg(test)]
mod tests;
