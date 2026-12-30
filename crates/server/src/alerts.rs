//! Is the app down? (#256) The transports and the schedule of alerts:
//! the probe of the app address every minute ([`crate::probes`]), the
//! certificate check, and sending one message by email and on the alert channels (webhooks,
//! Slack- and Discord-compatible, and ntfy topics: `alert_send`, #800). The
//! logic (settings, incidents, quiet hours) is the engine's `alerts`
//! commands and pass (#499), and what is too much is an alert rule of the
//! project (`rules::pass`, #1139).
//!
//! A non-production environment with a monitor (#410, Settings →
//! Environments) gets its own probe and certificate check, as incidents
//! `env:<env>:down|cert|cert_expired`, announced only at the `notify`
//! level; at `log` they are recorded on Uptime and never sent.
//!
//! A probe without an answer while the server itself has no network is not
//! recorded (#1162, [`crate::network`]): the app may be fine.

use std::collections::BTreeSet;

use openlens_engine::commands::alert_channels::{Message, Pass};
use openlens_engine::commands::alerts::{self as cmd, Settings, health};
use openlens_engine::commands::uptime;

use crate::AppState;

/// The user agent of every request the uptime check sends: the SDKs drop
/// these requests from route stats (#861).
pub(crate) const PROBE_AGENT: &str = "OpenLens uptime probe";

/// Find the app's health route among the fixed ones (#863), the one found
/// `before` first: each asked once or twice, 5 seconds at most, the first
/// 4 KiB of its body read. Returns what was found and whether the app
/// answered at all.
fn detect_health(origin: &str, before: Option<&str>) -> (Option<String>, bool) {
    use std::io::Read as _;
    let agent = crate::icon::public_agent(PROBE_AGENT, 5, false);
    let mut answered = false;
    let found = health::detect_again(before, |path| {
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
        let before = health::detected(&meta, &project, &origin);
        let (found, answered) = detect_health(&origin, before.as_deref());
        let now = chrono::Utc::now().timestamp();
        if found.is_some() || answered {
            health::record_detection(&meta, &project, &origin, found.as_deref(), now);
        }
    }));
}

/// The emails of the admins of `project`.
fn admins(users: Vec<openlens_meta::User>, project: &str) -> Vec<String> {
    let of_it = |u: &openlens_meta::User| {
        let limit = u.projects.as_ref();
        limit.is_none_or(|only| only.iter().any(|p| p == project))
    };
    users
        .into_iter()
        .filter(|u| u.role == "admin" && !u.disabled && of_it(u))
        .map(|u| u.email)
        .collect()
}

/// Who receives the alert emails of a project: the alert list, else the
/// digest's, else its admins.
pub(crate) fn recipients(state: &AppState, project: &str) -> Vec<String> {
    let listed: Vec<String> = crate::env_var("OPENLENS_ALERT_TO")
        .or_else(|| crate::env_var("OPENLENS_DIGEST_TO"))
        .unwrap_or_default()
        .split(',')
        .map(|x| x.trim().to_owned())
        .filter(|x| x.contains('@'))
        .collect();
    if listed.is_empty() {
        admins(state.meta.users().unwrap_or_default(), project)
    } else {
        listed
    }
}

/// Email one alert, and log how it went for the project (#1407). The error
/// answered and logged holds no address.
pub(crate) async fn send_email(
    state: &AppState,
    url: &str,
    from: &str,
    to: &[String],
    msg: &Message,
) -> Result<(), String> {
    let sent = crate::digest::send_mail(url, from, to, &msg.title, &msg.body, None).await;
    if let Err(e) = &sent {
        tracing::warn!(project = %msg.project, channel = "email", %e, "alert not delivered");
    }
    let failed = sent.err();
    let line = openlens_meta::AlertDelivery {
        at: chrono::Utc::now().timestamp(),
        project: msg.project.clone(),
        rule: msg.rule.clone(),
        attempt: 1,
        status: failed.as_ref().and_then(|e| e.status).map(i64::from),
        error: failed.as_ref().map(|e| e.reason.clone()),
        excerpt: None,
    };
    if let Err(e) = state.meta.record_alert_email(&line) {
        tracing::warn!(project = %msg.project, %e, "alert email not logged");
    }
    failed.map_or(Ok(()), |e| Err(e.reason))
}

/// Send one message on every channel that serves the project and whose
/// routing takes it (#800), and by email to the alert list when SMTP is
/// set, unless quiet hours hold email (`Pass::Quiet`). Returns what was
/// tried and how it went. The engine's alerts send through it
/// (`Host::send_alert`).
pub(crate) async fn deliver(state: &AppState, msg: &Message) -> Vec<cmd::Delivery> {
    let project = msg.project.as_str();
    let s = Settings::load(&state.meta, project);
    let mut out = Vec::new();
    if s.email
        && msg.pass != Pass::Quiet
        && let Some((url, from)) = crate::digest::login_mail()
    {
        let to = recipients(state, project);
        if !to.is_empty() {
            let r = send_email(state, &url, &from, &to, msg).await;
            out.push(("email".to_owned(), r));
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

/// Once per instance (#1143): the alerts that judged an app on limits of
/// our own stop, and those that were on become drafts. False when the
/// store refused: it is tried again a minute later.
pub(crate) async fn stop_judged(state: &AppState) -> bool {
    let meta = state.meta.clone();
    let now = chrono::Utc::now().timestamp();
    let done =
        tokio::task::spawn_blocking(move || openlens_engine::rules::upgrade::run(&meta, now)).await;
    match done {
        Ok(Ok(0)) => true,
        Ok(Ok(drafts)) => {
            tracing::info!(
                drafts,
                "former alerts are drafts now: review them on each project's Alert rules page"
            );
            true
        }
        Ok(Err(err)) => {
            tracing::warn!(%err, "former alerts not turned into drafts; will retry");
            false
        }
        Err(err) => {
            tracing::warn!(%err, "former alerts not turned into drafts; will retry");
            false
        }
    }
}

/// The minutes' slower work, one pass at a time: two together would announce
/// the same error twice.
#[derive(Default)]
pub(crate) struct Passes {
    running: tokio::sync::Mutex<()>,
    /// The minutes that came while a pass ran: the next pass does what was
    /// due then, at most an hour of them.
    owed: std::sync::Mutex<BTreeSet<u64>>,
}

impl Passes {
    /// The turn of `minute`, held until dropped, with the minutes whose work
    /// it does; none while another pass runs.
    fn begin(&self, minute: u64) -> Option<(tokio::sync::MutexGuard<'_, ()>, BTreeSet<u64>)> {
        let turn = self.running.try_lock().ok();
        let mut owed = self
            .owed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        owed.insert(minute);
        while owed.len() > 60 {
            owed.pop_first();
        }
        turn.map(|t| (t, std::mem::take(&mut *owed)))
    }
}

/// Every minute (background loop): probe every app and environment with an
/// address, all at once ([`crate::probes`], #1158), then the slower work of
/// each project; every five minutes, its alert rules. The slower work never
/// runs twice at once ([`Passes`]); the probes do not wait for it.
pub(crate) async fn tick(state: &AppState, minute: u64) {
    let Ok(projects) = state.meta.projects() else {
        return;
    };
    let now = chrono::Utc::now().timestamp();
    for p in &projects {
        if let Err(err) = cmd::close_unwatched(&state.meta, &p.id, now) {
            tracing::warn!(project = %p.id, %err, "incidents without a check not closed; will retry");
        }
    }
    Box::pin(crate::probes::round(state, &projects)).await;
    let Some((_running, minutes)) = state.caches.alert_passes.begin(minute) else {
        tracing::warn!("the previous alert pass still runs: its work is done by the next one");
        return;
    };
    let due = |every: u64, at: u64| minutes.iter().any(|m| m % every == at);
    for p in projects {
        // Uptime history (#559): the days of the last week after a start,
        // then yesterday and today every hour.
        if minutes.contains(&1) {
            uptime::rebuild_recent(&state.meta, &p.id, chrono::Utc::now());
        } else if due(60, 6) {
            uptime::close_days(&state.meta, &p.id, chrono::Utc::now());
        }
        let s = Settings::load(&state.meta, &p.id);
        if s.cert && due(60, 2) {
            Box::pin(environment_certs(state, &p)).await;
        }
        // Job check-ins (#609): failed runs, missed declared schedules.
        Box::pin(openlens_engine::commands::jobs::alert_pass(state, &p)).await;
        if due(60, 3) {
            Box::pin(crate::goals::hourly(state, &p)).await;
        }
        if due(60, 4) {
            Box::pin(openlens_engine::commands::tickets::hourly(state, &p)).await;
            // What each shipped change did, a closed day at a time (D-386).
            let read = Box::pin(openlens_engine::commands::tickets::results(state, &p)).await;
            if let Err(err) = read {
                tracing::warn!(project = %p.id, %err, "the measures of shipped changes not all read; will retry");
            }
        }
        // Whether anybody is still measured anonymously (D-323).
        if due(60, 7) {
            Box::pin(crate::cookieless::hourly(state, &p.id)).await;
        }
        // Release notes (#574, D-093): read a few recorded releases'
        // commit ranges from GitHub; a failure is retried next hour.
        if due(60, 5) {
            for e in Box::pin(openlens_engine::release_git::pass(state, &p.id)).await {
                tracing::warn!(project = %p.id, "release notes not read: {e}");
            }
        }
        // Write-back (#575): the finding on a production release to
        // GitHub, right after the read; a refusal is kept and shown.
        if due(60, 6) {
            for e in Box::pin(openlens_engine::release_write::pass(state, &p.id)).await {
                tracing::warn!(project = %p.id, "release finding not written back: {e}");
            }
        }
        if s.cert
            && due(60, 2)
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
        // Error budgets of the environments with a target (#560).
        if due(5, 2) {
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
        if due(5, 3) {
            // The first pass after a start is one of the hourly ones.
            if due(60, 3) {
                crate::documents::hourly(state, &p.id);
            }
            let now = chrono::Utc::now();
            Box::pin(openlens_engine::rules::pass::run(
                state,
                &p,
                now,
                state.caches.network.last_offline(),
                due(60, 3),
            ))
            .await;
            // What a person allowed OpenLens to do when one fires (#1090).
            let ran = Box::pin(openlens_engine::commands::orders::pass::run(state, &p, now)).await;
            if ran > 0 {
                crate::cohorts::refresh(state, &p.id).await;
            }
        }
        Box::pin(cmd::flush_queue(state, &p.id, &s)).await;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_alerts_of_a_project_go_to_its_admins() {
        let meta = openlens_meta::Meta::in_memory().unwrap();
        let email = |who: &str| format!("{who}{}example.com", '\u{40}');
        for (who, role, only) in [
            ("all", "admin", None),
            ("blog", "admin", Some("blog")),
            ("shop", "admin", Some("shop")),
            ("viewer", "viewer", None),
        ] {
            let only = only.map(|p: &str| vec![p.to_owned()]);
            meta.upsert_user(&email(who), role, only.as_deref())
                .unwrap();
        }
        let to = admins(meta.users().unwrap(), "shop");
        assert_eq!(to, [email("all"), email("shop")]);
    }

    #[test]
    fn a_pass_waits_for_the_one_before_and_does_its_work() {
        let p = Passes::default();
        let (turn, minutes) = p.begin(2).unwrap();
        assert_eq!(minutes, BTreeSet::from([2]));
        assert!(p.begin(3).is_none() && p.begin(4).is_none());
        drop(turn);
        let (turn, minutes) = p.begin(5).unwrap();
        assert_eq!(minutes, BTreeSet::from([3, 4, 5]), "nothing due is lost");
        drop(turn);
        assert_eq!(p.begin(6).unwrap().1, BTreeSet::from([6]));
    }

    /// The uptime checks keep their minute while a pass is slow.
    #[tokio::test]
    async fn a_slow_pass_does_not_stop_the_uptime_checks() {
        let dir = tempfile::tempdir().unwrap();
        let meta = openlens_meta::Meta::in_memory().unwrap();
        let p = meta.create_project("shop", None).unwrap().id;
        for (key, value) in [
            ("app_url", "https://shop.example"),
            ("alerts", r#"{"health_path":"/ping"}"#),
        ] {
            meta.set_project_setting(&p, key, value).unwrap();
        }
        let (writer, _) =
            openlens_storage::Writer::open(dir.path(), openlens_storage::FlushPolicy::default())
                .unwrap();
        let mut state = AppState {
            meta: std::sync::Arc::new(meta),
            writer: std::sync::Arc::new(std::sync::Mutex::new(writer)),
            query: openlens_query::QueryEngine::new(dir.path(), openlens_query::Limits::default()),
            data_dir: dir.path().to_path_buf(),
            admin_token_hash: "x".into(),
            session_key: "k".into(),
            boards: Default::default(),
            flushing: Default::default(),
            metrics: Default::default(),
            disk_space: crate::disk_space,
            session_gen: Default::default(),
            caches: Default::default(),
        };
        crate::probe_for_tests(&mut state, |_| (true, Some(200), Some(1), None));
        let slow = state.caches.alert_passes.begin(1).unwrap();
        // A minute without periodic work.
        tick(&state, 9).await;
        assert_eq!(state.meta.checks(&p, 0).unwrap().len(), 1);
        drop(slow);
    }
}
