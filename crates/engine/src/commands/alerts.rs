//! Alerts as commands (#256, #227, #266, #410), moved out of the server as
//! is (#499): a project's alert settings, the app's status and its uptime,
//! a test message, and the logic of the minute pass (incidents that open
//! and close with one message each, quiet hours, and the checks behind
//! *traffic stopped*, *failing requests* and the board's regressions).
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

use openlens_meta::{Check, Meta, Project};
use openlens_query::QueryEngine;
use serde::{Deserialize, Serialize};

use super::maintenance::MaintenanceWindow;
use super::{Access, Caller, Command, Error, Host, short_hash};
use crate::environments::{NOTIFY, incident_rule, split_incident_rule};
use crate::maintenance::{PRODUCTION, counted, overlap_seconds, running_at};

pub mod health;
mod quiet;
pub use quiet::{flush_queue, notify};

/// One project's alert settings (`project:<id>:alerts`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    /// Probe the app address every minute and alert when it is down.
    pub down: bool,
    /// Minutes an incident lasts before it is announced.
    pub down_wait: u32,
    /// Alert when the traffic stops for much longer than usual.
    pub traffic: bool,
    /// Alert on regressions the board finds (a release or flag with more
    /// errors, pages turning slow) and on new error groups (#227).
    pub regressions: bool,
    /// Warn when the app's TLS certificate expires within 14 days (#266).
    pub cert: bool,
    /// Alert on a spike of failing requests and errors across users (#266).
    pub failing: bool,
    /// Alert when an environment with an availability target has spent
    /// its 30-day error budget (#560).
    pub budget_spent: bool,
    /// Alert when, at the last day's rate, the error budget left is gone
    /// within two days (#560).
    pub budget_burn: bool,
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
            traffic: true,
            regressions: true,
            cert: true,
            failing: true,
            budget_spent: true,
            budget_burn: true,
            quiet: None,
            health_path: "/".into(),
            email: true,
        }
    }
}

impl Settings {
    /// The project's settings, or the defaults.
    #[must_use]
    pub fn load(meta: &Meta, project: &str) -> Self {
        meta.project_setting(project, "alerts")
            .ok()
            .flatten()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default()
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
    /// `up`, `down`, `maintenance` (a planned window covers production
    /// now, #563), `unknown` (no probe yet) or `off` (no address).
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
}

/// The app's state now.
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
    } else if open.iter().any(|o| o.0 == "down" || o.0 == "traffic") {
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
            open.iter()
                .find(|o| o.0 == "down" || o.0 == "traffic")
                .or(open.first())
                .map(|o| o.1)
        }),
        maintenance: windows
            .iter()
            .map(|w| MaintenanceWindow::of(w, now, tz))
            .collect(),
        open,
        failing_channels: super::alert_channels::routing::failing(m, project),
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
        Ok(status(host.meta(), &p.id))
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
    /// switch on, a job's missed or failed run counts as down time (#609).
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
        let meta = host.meta();
        let at = chrono::Utc::now();
        let now = at.timestamp();
        let st = status(meta, &p.id);
        let settings = Settings::load(meta, &p.id);
        let url = meta
            .project_setting(&p.id, "app_url")
            .ok()
            .flatten()
            .filter(|_| settings.down)
            .map(|o| format!("{o}{}", health::probe_path(meta, &p.id, &settings)));
        let all = meta.checks(&p.id, now - 7 * 86400).unwrap_or_default();
        // Planned maintenance is not counted (#563, D-076).
        let windows = meta
            .maintenance_windows(
                &p.id,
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
            .maintenance_windows(&p.id, now - 30 * 86400, now)
            .unwrap_or_default();
        // One definition on the page (D-145): the tiles read the
        // Availability block's figures (job check-ins in them when the
        // project says so, #609, D-086).
        let figures: Vec<crate::slo::WindowFigure> =
            crate::slo::day_and_week(meta, &p.id, PRODUCTION, at)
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
        Ok(Uptime {
            status: st,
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
            incidents: meta
                .incidents(&p.id, now - 30 * 86400)
                .unwrap_or_default()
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
        })
    }
}

/// `alerts.settings`: a project's alert settings (the defaults when it
/// set none).
pub struct GetSettings;

impl Command for GetSettings {
    const NAME: &'static str = "alerts.settings";
    const ACCESS: Access = Access::Read;
    type Input = ProjectInput;
    type Output = Settings;

    async fn run<H: Host>(host: &H, _: &Caller, input: ProjectInput) -> Result<Settings, Error> {
        Ok(Settings::load(host.meta(), &input.project))
    }
}

/// The input of `alerts.set`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetSettingsInput {
    /// Project id.
    pub project: String,
    /// The new settings.
    #[serde(flatten)]
    pub settings: Settings,
}

/// `alerts.set`: store a project's alert settings, once checked.
pub struct SetSettings;

impl Command for SetSettings {
    const NAME: &'static str = "alerts.set";
    const ACCESS: Access = Access::Write;
    type Input = SetSettingsInput;
    type Output = ();

    async fn run<H: Host>(host: &H, _: &Caller, input: SetSettingsInput) -> Result<(), Error> {
        let p = project(host, &input.project).await?;
        input.settings.validate().map_err(Error::Invalid)?;
        let j =
            serde_json::to_string(&input.settings).map_err(|e| Error::Storage(e.to_string()))?;
        let _ = host.meta().set_project_setting(&p.id, "alerts", &j);
        Ok(())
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
        "traffic" => "gets no traffic",
        r if r.starts_with("insight:") => "has a regression",
        r if r.starts_with("guardrail:") => "has a goal guardrail breached",
        "cert" => "has a certificate about to expire",
        "cert_expired" => "has an expired certificate",
        "failing" => "has many failing requests",
        r if r.starts_with("key:") => "has a key action failing",
        r if r.starts_with("route:") => "has a failing route",
        r if r.starts_with("dep:") => "has a dependency failing",
        "budget_spent" => "has spent its error budget",
        "budget_burn" => "is burning its error budget fast",
        r if r.starts_with("job:") && r.ends_with(":missed") => "has a job that did not run",
        r if r.starts_with("job:") && r.ends_with(":failed") => "has a job that failed",
        r if r.starts_with("job:") && r.ends_with(":slower") => "has a job running slower",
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
                let body = format!("Since {since} UTC: {cause}{after}\nSee Uptime in OpenLens.");
                notify(host, project, &title, &body, rule, false).await;
            } else if notified
                && !rule.starts_with("insight:")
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
                let body = format!("Since {since} UTC: {cause}");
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
                let body = format!("The incident lasted {mins} min ({what}).");
                notify(host, project, &title, &body, rule, true).await;
            }
        }
        (None, false) => {}
    }
}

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
    let recent = meta.checks(project, now - 150).unwrap_or_default();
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

/// The two certificate checks of `origin`, whose certificate expires at
/// `at` (Unix seconds): `(rule, failing, cause)` for *about to expire*
/// (within 14 days) and *expired*. `env` names a monitored environment's
/// rules (#410); `None` is production's.
#[must_use]
pub fn cert_checks(env: Option<&str>, origin: &str, at: i64) -> [(String, bool, String); 2] {
    let days = (at - chrono::Utc::now().timestamp()) / 86400;
    let when = chrono::DateTime::from_timestamp(at, 0)
        .map_or_else(String::new, |t| t.format("%Y-%m-%d").to_string());
    let rule = |check: &str| env.map_or_else(|| check.to_owned(), |e| incident_rule(e, check));
    [
        (
            rule("cert"),
            (0..=14).contains(&days),
            format!("{origin}: the certificate expires on {when} ({days} days)"),
        ),
        (
            rule("cert_expired"),
            days < 0,
            format!("{origin}: the certificate expired on {when}"),
        ),
    ]
}

/// Insight kinds that are alerts: something got worse.
const REGRESSIONS: [&str; 3] = ["release_regression", "flag_regression", "slow_pages"];

/// Hourly (#227): the board's regression cards become incidents (one
/// message when one appears, one when it is gone), and a new error group
/// hitting at least two users in the last hour is announced once.
pub async fn regressions<H: Host>(host: &H, p: &Project) {
    let map = host.feature_map(&p.id).await;
    let f = crate::Filters::default();
    let Ok(board) = host
        .board(&p.id, &f, map.as_ref().map(|(m, v)| (m, *v)))
        .await
    else {
        return;
    };
    if board.total_events == 0 {
        return;
    }
    let now_cards: Vec<&crate::Insight> = board
        .insights
        .iter()
        .filter(|i| REGRESSIONS.contains(&i.kind))
        .collect();
    for c in &now_cards {
        let rule = format!("insight:{}:{}", c.kind, c.subject);
        Box::pin(track(
            host,
            &p.id,
            &p.name,
            &rule,
            true,
            &format!("{} — {}. {}", c.title, c.evidence, c.next_step),
            0,
        ))
        .await;
    }
    let meta = host.meta();
    // Cards that went away close their incident.
    let since = chrono::Utc::now().timestamp() - 90 * 86400;
    for (rule, _, end, cause, _) in meta.incidents(&p.id, since).unwrap_or_default() {
        if end.is_none()
            && rule.starts_with("insight:")
            && !now_cards
                .iter()
                .any(|c| rule == format!("insight:{}:{}", c.kind, c.subject))
        {
            Box::pin(track(host, &p.id, &p.name, &rule, false, &cause, 0)).await;
        }
    }
    // New error groups: first seen in the last hour, two users or more.
    let src = crate::source(map.as_ref().map(|(m, _)| m));
    let Ok(groups) = crate::error_groups(host.query(), &p.id, &src, &f).await else {
        return;
    };
    let hour_ago = (chrono::Utc::now() - chrono::Duration::hours(1))
        .format("%Y-%m-%d %H:%M:%S")
        .to_string();
    for g in groups
        .iter()
        .filter(|g| g.users >= 2 && g.first_seen.replace('T', " ") >= hour_ago)
    {
        let rule = format!("error:{}", short_hash(&g.fingerprint));
        if meta.open_incident(&p.id, &rule).ok().flatten().is_some()
            || meta
                .incidents(&p.id, 0)
                .unwrap_or_default()
                .iter()
                .any(|i| i.0 == rule)
        {
            continue;
        }
        let now = chrono::Utc::now().timestamp();
        let cause = format!(
            "{} — {} users, {} times{}",
            g.sample,
            g.users,
            g.count,
            g.last_release
                .as_deref()
                .map(|r| format!(", release {r}"))
                .unwrap_or_default()
        );
        if let Ok(id) = meta.start_incident(&p.id, &rule, now, &cause) {
            let _ = meta.incident_notified(id, now);
            let _ = meta.end_incident(id, now);
            Box::pin(notify(
                host,
                &p.id,
                &format!("🟠 {}: a new error", p.name),
                &format!("{cause}\nSee Errors in OpenLens."),
                &rule,
                false,
            ))
            .await;
        }
    }
}

/// Every 10 minutes (#594, D-083): each production route failing over the
/// last hour opens its incident (`key:` for a feature's key action, which
/// is urgent, `route:` otherwise); a route that recovered closes it.
pub async fn failing_routes<H: Host>(host: &H, p: &Project) {
    let map = host.feature_map(&p.id).await;
    let Ok(now) =
        crate::routes::failing_routes(host.query(), &p.id, map.as_ref().map(|(m, _)| m)).await
    else {
        return;
    };
    let rule_of = |f: &crate::routes::Failing| {
        let kind = if f.key_of.is_some() { "key" } else { "route" };
        format!("{kind}:{}", f.route)
    };
    for f in &now {
        Box::pin(track(host, &p.id, &p.name, &rule_of(f), true, &f.cause, 0)).await;
    }
    let since = chrono::Utc::now().timestamp() - 90 * 86400;
    for (rule, _, end, cause, _) in host.meta().incidents(&p.id, since).unwrap_or_default() {
        if end.is_none()
            && (rule.starts_with("route:") || rule.starts_with("key:"))
            && !now.iter().any(|f| rule_of(f) == rule)
        {
            Box::pin(track(host, &p.id, &p.name, &rule, false, &cause, 0)).await;
        }
    }
}

/// Every 5 minutes (#608, D-090): each external host of production
/// failing in the latest closed window opens its incident (`dep:<host>`),
/// announced once it has failed for 15 minutes; a host that recovered
/// closes it.
pub async fn failing_dependencies<H: Host>(host: &H, p: &Project) {
    let Ok(now) = crate::dependencies::failing_hosts(host.query(), &p.id).await else {
        return;
    };
    track_dependencies_at(host, p, &now, chrono::Utc::now().timestamp()).await;
}

/// [`failing_dependencies`] with the hosts failing at `now` (Unix
/// seconds): open or keep each one's incident, close the others'.
pub async fn track_dependencies_at<H: Host>(
    host: &H,
    p: &Project,
    failing: &[crate::dependencies::Failing],
    now: i64,
) {
    for f in failing {
        let rule = crate::dependencies::rule(&f.host);
        let seen = Seen {
            rule: &rule,
            failing: true,
            cause: &f.cause,
            wait: crate::dependencies::FAILING_WAIT_SECS,
        };
        Box::pin(track_at(host, &p.id, &p.name, &seen, now)).await;
    }
    let since = now - 90 * 86400;
    for (rule, _, end, cause, _) in host.meta().incidents(&p.id, since).unwrap_or_default() {
        if end.is_none()
            && rule.starts_with("dep:")
            && !failing
                .iter()
                .any(|f| crate::dependencies::rule(&f.host) == rule)
        {
            let seen = Seen {
                rule: &rule,
                failing: false,
                cause: &cause,
                wait: crate::dependencies::FAILING_WAIT_SECS,
            };
            Box::pin(track_at(host, &p.id, &p.name, &seen, now)).await;
        }
    }
}

/// Many users hitting failing requests or errors in the last 15 minutes,
/// against the same quarter-hour of the same weekday over four weeks.
pub async fn failing_spike(query: &QueryEngine, project: &str) -> Option<(bool, String)> {
    failing_spike_at(query, project, chrono::Utc::now()).await
}

/// [`failing_spike`] at `now`. Users whose failures all never reached the
/// server (the network or the device, #959, D-157) are left out and
/// named apart: they never raise it.
pub async fn failing_spike_at(
    query: &QueryEngine,
    project: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> Option<(bool, String)> {
    use chrono::{Datelike, Timelike};
    let since = (now - chrono::Duration::days(29)).format("%Y-%m-%d");
    let today = now.format("%Y-%m-%d");
    let (h, dow) = (now.hour(), now.weekday().num_days_from_sunday());
    let from = now - chrono::Duration::minutes(15);
    let at = |t: chrono::DateTime<chrono::Utc>| {
        format!(
            "CAST('{}' AS TIMESTAMP)",
            t.format("%Y-%m-%dT%H:%M:%S%.6fZ")
        )
    };
    let sql = format!(
        "SELECT count(DISTINCT CASE WHEN timestamp >= {from} AND timestamp <= {to} THEN distinct_id END) AS now_users, \
         count(DISTINCT CASE WHEN date < '{today}' AND date_part('hour', timestamp) = {h} AND date_part('dow', timestamp) = {dow} \
               THEN concat(distinct_id, '|', date) END) AS base \
         FROM events WHERE date >= '{since}' AND environment = 'production' AND event IN ('$request_failed', '$error') \
         AND NOT (event = '$request_failed' AND {interrupted})",
        interrupted = crate::errors::INTERRUPTED,
        from = at(from),
        to = at(now),
    );
    let r = query.sql(project, &sql).await.ok()?;
    let row = r.rows.first()?;
    let unreached = crate::reach::read::unreached_users(query, project, from, now)
        .await
        .unwrap_or(0);
    let now_users = (row
        .get("now_users")
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(0)
        - unreached)
        .max(0);
    // Users per hour on that weekday, over four weeks → per quarter-hour.
    let base = row
        .get("base")
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(0) as f64
        / 16.0;
    let spike = now_users >= 5 && now_users as f64 >= 3.0 * base + 1.0;
    let apart = if unreached > 0 {
        format!(
            "; {unreached} more whose requests never reached the server (network or device), not counted"
        )
    } else {
        String::new()
    };
    Some((
        spike,
        format!(
            "{now_users} users hit failing requests or errors in 15 minutes (usually about {base:.1}){apart}"
        ),
    ))
}

/// Has the traffic stopped for much longer than usual at this hour and
/// weekday? None when there is not enough history (4 weeks, 12 events an
/// hour at this time) to know.
///
/// `offline` is when the server itself was last without a network (Unix
/// seconds, #1162): no event could arrive before, so the silence starts
/// there.
pub async fn traffic_stopped(
    query: &QueryEngine,
    project: &str,
    offline: Option<i64>,
) -> Option<(bool, String)> {
    use chrono::{Datelike, Timelike};
    let now = chrono::Utc::now();
    let since = (now - chrono::Duration::days(29)).format("%Y-%m-%d");
    let today = now.format("%Y-%m-%d");
    let (h, dow) = (now.hour(), now.weekday().num_days_from_sunday());
    let sql = format!(
        "SELECT min(date) AS first, \
         count(CASE WHEN date < '{today}' AND date_part('hour', timestamp) = {h} AND date_part('dow', timestamp) = {dow} THEN 1 END) AS same, \
         CAST(max(timestamp) AS VARCHAR) AS last \
         FROM raw_events WHERE date >= '{since}' AND environment NOT IN ('bot', 'agent') AND event NOT IN ('$request_stats', '$runtime_stats', '$client_stats', '$trace_filter')"
    );
    let r = query.sql(project, &sql).await.ok()?;
    let row = r.rows.first()?;
    let first = row.get("first")?.as_str()?.to_owned();
    if first
        > (now - chrono::Duration::days(27))
            .format("%Y-%m-%d")
            .to_string()
    {
        return None;
    }
    let per_hour = row
        .get("same")
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(0) as f64
        / 4.0;
    if per_hour < 12.0 {
        return None;
    }
    let window = (5.0 * 60.0 / per_hour).clamp(3.0, 120.0);
    let last = row.get("last")?.as_str()?;
    let last = chrono::NaiveDateTime::parse_from_str(
        &last.replace('T', " ")[..19.min(last.len())],
        "%Y-%m-%d %H:%M:%S",
    )
    .ok()?;
    let last = offline
        .and_then(|at| chrono::DateTime::from_timestamp(at, 0))
        .map_or(last, |back| last.max(back.naive_utc()));
    let idle = (now.naive_utc() - last).num_seconds() as f64 / 60.0;
    Some((
        idle > window,
        format!("no event for {idle:.0} min; usually about {per_hour:.0} an hour at this time"),
    ))
}

#[cfg(test)]
mod tests;
