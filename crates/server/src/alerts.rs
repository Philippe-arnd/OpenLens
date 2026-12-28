//! Is the app down? (#256) The transports and the schedule of alerts:
//! the probe of the app address every minute ([`crate::probes`]), the
//! certificate check, and sending one message by email and on the alert channels (webhooks,
//! Slack- and Discord-compatible, and ntfy topics: `alert_send`, #800). The logic (settings, incidents, quiet hours, the checks behind
//! *traffic stopped*, *failing requests* and regressions) is the engine's
//! `alerts` commands and pass (#499).
//!
//! A non-production environment with a monitor (#410, Settings →
//! Environments) gets its own probe and certificate check, as incidents
//! `env:<env>:down|cert|cert_expired`, announced only at the `notify`
//! level; at `log` they are recorded on Uptime and never sent.
//!
//! A probe without an answer while the server itself has no network is not
//! recorded (#1162, [`crate::network`]): the app may be fine.

use openlens_engine::commands::alert_channels::{Message, Pass};
use openlens_engine::commands::alerts::{self as cmd, Settings, health};
use openlens_engine::commands::uptime;

use crate::AppState;

/// The user agent of every request the uptime check sends: the SDKs drop
/// these requests from route stats (#861).
pub(crate) const PROBE_AGENT: &str = "OpenLens uptime probe";

/// Find the app's health route among the fixed ones (#863): each asked
/// once, 5 seconds at most, the first 4 KiB of its body read. Returns what
/// was found and whether the app answered at all.
fn detect_health(origin: &str) -> (Option<&'static str>, bool) {
    use std::io::Read as _;
    let agent = crate::icon::public_agent(PROBE_AGENT, 5, false);
    let mut answered = false;
    let found = health::detect(|path| {
        let mut r = agent.get(format!("{origin}{path}")).call().ok()?;
        answered = true;
        let code = r.status().as_u16();
        let content_type = r
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let mut body = Vec::new();
        let _ = r.body_mut().as_reader().take(4096).read_to_end(&mut body);
        Some((code, content_type, body))
    });
    (found, answered)
}

/// Start a detection of the health route when one is due, in the
/// background: the minute pass never waits on it, and the probe uses its
/// result from the next minute on.
pub(crate) fn detect_if_due(state: &AppState, project: &str, s: &Settings, origin: &str) {
    let now = chrono::Utc::now().timestamp();
    if !health::detection_due(&state.meta, project, s, origin, now) {
        return;
    }
    // Marked first, so the next minutes do not start it again.
    health::mark_detection(&state.meta, project, origin, now);
    let (meta, project, origin) = (state.meta.clone(), project.to_owned(), origin.to_owned());
    drop(tokio::task::spawn_blocking(move || {
        let (found, answered) = detect_health(&origin);
        let now = chrono::Utc::now().timestamp();
        if found.is_some() || answered {
            health::record_detection(&meta, &project, &origin, found, now);
        }
    }));
}

/// Send one message on every channel that serves the project and whose
/// routing takes it (#800), and by email to the alert list when SMTP is
/// set, unless quiet hours hold email (`Pass::Quiet`). Returns what was
/// tried and how it went. The engine's alerts send through it
/// (`Host::send_alert`).
pub(crate) async fn deliver(state: &AppState, msg: &Message) -> Vec<cmd::Delivery> {
    let (project, title, body) = (msg.project.as_str(), &msg.title, &msg.body);
    let s = Settings::load(&state.meta, project);
    let mut out = Vec::new();
    if s.email
        && msg.pass != Pass::Quiet
        && let Some((url, from)) = crate::digest::login_mail()
    {
        let mut to: Vec<String> = std::env::var("OPENLENS_ALERT_TO")
            .or_else(|_| std::env::var("OPENLENS_DIGEST_TO"))
            .unwrap_or_default()
            .split(',')
            .map(|x| x.trim().to_owned())
            .filter(|x| x.contains('@'))
            .collect();
        if to.is_empty() {
            to = state
                .meta
                .users()
                .unwrap_or_default()
                .into_iter()
                .filter(|u| u.role == "admin" && !u.disabled)
                .map(|u| u.email)
                .collect();
        }
        if !to.is_empty() {
            let r = crate::digest::send_mail(&url, &from, &to, title, body).await;
            out.push(("email".to_owned(), r));
        }
    }
    for (ch, r) in &out {
        if let Err(e) = r {
            tracing::warn!(project, channel = %ch, %e, "alert not delivered");
        }
    }
    let mut sent: Vec<cmd::Delivery> = out
        .into_iter()
        .map(|(channel, r)| cmd::Delivery {
            channel,
            error: r.err(),
            target: None,
            status: None,
            retrying: false,
        })
        .collect();
    // Webhooks and ntfy topics: the project's channels and the instance's
    // it inherits, as their routing says (#800).
    sent.extend(crate::alert_send::deliver(state, msg).await);
    sent
}

/// Whether a probe without an answer (`code`) says nothing about the app,
/// because the server itself has no network (#1162).
pub(crate) async fn unmeasured(state: &AppState, ok: bool, code: Option<u16>) -> bool {
    let answered = ok || code.is_some();
    let caches = state.caches.clone();
    tokio::task::spawn_blocking(move || {
        if answered {
            caches.network.works();
            return false;
        }
        caches.network.offline()
    })
    .await
    .unwrap_or(false)
}

/// Every minute (background loop): probe every app and environment with an
/// address, all at once ([`crate::probes`], #1158), then the slower work of
/// each project; every five minutes, whether its traffic stopped.
pub(crate) async fn tick(state: &AppState, minute: u64) {
    let Ok(projects) = state.meta.projects() else {
        return;
    };
    Box::pin(crate::probes::round(state, &projects)).await;
    for p in projects {
        // Uptime history (#559): the days of the last week after a start,
        // then yesterday and today every hour.
        if minute == 1 {
            uptime::rebuild_recent(&state.meta, &p.id, chrono::Utc::now());
        } else if minute % 60 == 6 {
            uptime::close_days(&state.meta, &p.id, chrono::Utc::now());
        }
        let s = Settings::load(&state.meta, &p.id);
        if s.cert && minute % 60 == 2 {
            Box::pin(environment_certs(state, &p)).await;
        }
        // Job check-ins (#609): missed, failed or slower runs.
        Box::pin(openlens_engine::commands::jobs::alert_pass(state, &p)).await;
        if s.regressions && minute % 60 == 1 {
            Box::pin(cmd::regressions(state, &p)).await;
        }
        if minute % 60 == 3 {
            Box::pin(crate::goals::hourly(state, &p, s.regressions)).await;
        }
        if minute % 60 == 4 {
            Box::pin(openlens_engine::commands::tickets::hourly(state, &p)).await;
        }
        // Release notes (#574, D-093): read a few recorded releases'
        // commit ranges from GitHub; a failure is retried next hour.
        if minute % 60 == 5 {
            for e in Box::pin(openlens_engine::release_git::pass(state, &p.id)).await {
                tracing::warn!(project = %p.id, "release notes not read: {e}");
            }
        }
        // Write-back (#575): a production release's final verdict to
        // GitHub, right after the read; a refusal is kept and shown.
        if minute % 60 == 6 {
            for e in Box::pin(openlens_engine::release_write::pass(state, &p.id)).await {
                tracing::warn!(project = %p.id, "release verdict not written back: {e}");
            }
        }
        if s.cert
            && minute % 60 == 2
            && let Some(origin) = state.meta.project_setting(&p.id, "app_url").ok().flatten()
            && origin.starts_with("https://")
        {
            let o = origin.clone();
            if let Ok(Ok(at)) = tokio::task::spawn_blocking(move || crate::tls::expiry(&o)).await {
                for (rule, failing, cause) in cmd::cert_checks(None, &origin, at) {
                    cmd::track(state, &p.id, &p.name, &rule, failing, &cause, 0).await;
                }
            }
        }
        if s.failing
            && minute.is_multiple_of(5)
            && let Some((failing, cause)) = Box::pin(cmd::failing_spike(&state.query, &p.id)).await
        {
            Box::pin(cmd::track(
                state, &p.id, &p.name, "failing", failing, &cause, 0,
            ))
            .await;
        }
        // Failing server routes (#594): every 10 minutes, the longest stats
        // window (#628).
        if s.failing && minute % 10 == 6 {
            Box::pin(cmd::failing_routes(state, &p)).await;
        }
        // Failing outgoing dependencies (#608): the latest closed window.
        if s.failing && minute % 5 == 1 {
            Box::pin(cmd::failing_dependencies(state, &p)).await;
        }
        // Error budgets of the environments with a target (#560).
        if minute % 5 == 2 {
            Box::pin(openlens_engine::slo::alert_pass(
                state,
                &p,
                &s,
                chrono::Utc::now(),
            ))
            .await;
        }
        // The rules the owner and the agent wrote (#1139): those over a day
        // or more once an hour.
        if minute % 5 == 3 {
            let now = chrono::Utc::now();
            Box::pin(openlens_engine::rules::pass::run(
                state,
                &p,
                now,
                state.caches.network.last_offline(),
                minute % 60 == 3,
            ))
            .await;
            // What a person allowed OpenLens to do when one fires (#1090).
            let ran = Box::pin(openlens_engine::commands::orders::pass::run(state, &p, now)).await;
            if ran > 0 {
                crate::cohorts::refresh(state, &p.id).await;
            }
        }
        Box::pin(cmd::flush_queue(state, &p.id, &s)).await;
        if s.traffic && minute.is_multiple_of(5) {
            let seen = Box::pin(cmd::traffic_stopped(
                &state.query,
                &p.id,
                state.caches.network.last_offline(),
            ))
            .await;
            // No event can arrive without a network (#1162).
            if !(seen.stopped() && unmeasured(state, false, None).await) {
                Box::pin(cmd::track_traffic(state, &p, &seen)).await;
            }
        }
    }
}

/// The certificate check of each monitored non-production environment
/// (#410), hourly.
async fn environment_certs(state: &AppState, p: &openlens_meta::Project) {
    let env = crate::environments::current(state, &p.id);
    for m in &env.rules.monitors {
        if !m.url.starts_with("https://") {
            continue;
        }
        let o = m.url.clone();
        if let Ok(Ok(at)) = tokio::task::spawn_blocking(move || crate::tls::expiry(&o)).await {
            for (rule, failing, cause) in cmd::cert_checks(Some(&m.env), &m.url, at) {
                Box::pin(cmd::track(state, &p.id, &p.name, &rule, failing, &cause, 0)).await;
            }
        }
    }
}
