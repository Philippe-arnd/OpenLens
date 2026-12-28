//! One round of uptime checks (#256, #410, #1158): production's app
//! address and each monitored environment, asked at the same time so that
//! an app that does not answer never delays the check of another.
//!
//! At most [`AT_ONCE`] requests run together, and a target still queued or
//! running when the next round starts is left out of that round: it is
//! never asked twice at once.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use openlens_engine::commands::alerts::{self as cmd, Settings, health};
use openlens_engine::commands::uptime;
use openlens_engine::environments::incident_rule;
use openlens_meta::uptime_history::PRODUCTION;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::AppState;
use crate::cache::Caches;

/// Requests running together. A request lasts 10 seconds at most, so a
/// round of 190 targets that all time out still ends within its minute.
const AT_ONCE: usize = 32;

/// One probe: `(ok, status, ms, error)`.
pub(crate) type Found = (bool, Option<u16>, Option<i64>, Option<String>);

/// Ask `url` once. Up = a 2xx or 3xx answer after at most 3 redirects; a
/// 4xx is down too, since a proxy answers 404 for a stopped app (#863,
/// [`health::verdict`]).
fn probe(url: &str) -> Found {
    let agent = crate::icon::public_agent(crate::alerts::PROBE_AGENT, 10, false);
    let t = std::time::Instant::now();
    match agent.get(url).call() {
        Ok(r) => {
            let code = r.status().as_u16();
            let ms = i64::try_from(t.elapsed().as_millis()).unwrap_or(i64::MAX);
            let (up, cause) = health::verdict(code);
            (up, Some(code), Some(ms), cause)
        }
        Err(e) => (false, None, None, Some(e.to_string())),
    }
}

/// The uptime checks running now.
pub(crate) struct Probes {
    ask: fn(&str) -> Found,
    slots: Semaphore,
    /// Targets queued or running, as `project|env`.
    taken: Mutex<HashSet<String>>,
}

impl Default for Probes {
    fn default() -> Self {
        Self::asking(probe)
    }
}

impl Probes {
    /// Probes answered by `ask` (tests give their own).
    pub(crate) fn asking(ask: fn(&str) -> Found) -> Self {
        Self {
            ask,
            slots: Semaphore::new(AT_ONCE),
            taken: Mutex::default(),
        }
    }
}

/// A target taken by a round, given back when dropped.
struct Claim {
    caches: Arc<Caches>,
    key: String,
}

impl Claim {
    /// `None` while another round still holds the target.
    fn take(caches: &Arc<Caches>, key: String) -> Option<Self> {
        let free = caches
            .probes
            .taken
            .lock()
            .is_ok_and(|mut t| t.insert(key.clone()));
        free.then(|| Self {
            caches: caches.clone(),
            key,
        })
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if let Ok(mut t) = self.caches.probes.taken.lock() {
            t.remove(&self.key);
        }
    }
}

/// One address to ask.
struct Target {
    project: String,
    /// The project's name, for the alert.
    name: String,
    /// `None` is production.
    env: Option<String>,
    url: String,
    /// Seconds an outage lasts before it is announced.
    wait: i64,
}

impl Target {
    fn key(&self) -> String {
        let env = self.env.as_deref().unwrap_or(PRODUCTION);
        format!("{}|{env}", self.project)
    }
}

/// The addresses of `p` to ask: production's, then the monitored
/// environments'. Starts the detection of the health route when due.
fn targets(state: &AppState, p: &openlens_meta::Project) -> Vec<Target> {
    let s = Settings::load(&state.meta, &p.id);
    if !s.down {
        return Vec::new();
    }
    let origin = state.meta.project_setting(&p.id, "app_url").ok().flatten();
    if let Some(origin) = &origin {
        crate::alerts::detect_if_due(state, &p.id, &s, origin);
    }
    // The app's health route, detected on production (#863): the same
    // code runs in every environment.
    let path = health::probe_path(&state.meta, &p.id, &s);
    let target = |env: Option<String>, origin: &str| Target {
        project: p.id.clone(),
        name: p.name.clone(),
        env,
        url: format!("{origin}{path}"),
        wait: i64::from(s.down_wait) * 60,
    };
    let mut out: Vec<Target> = origin.iter().map(|o| target(None, o)).collect();
    let env = crate::environments::current(state, &p.id);
    out.extend(
        env.rules
            .monitors
            .iter()
            .map(|m| target(Some(m.env.clone()), &m.url)),
    );
    out
}

/// Ask one target, record the answer and open or close its incident.
async fn check(state: AppState, t: Target, _claim: Claim) {
    let (ok, code, ms, err) = {
        let Ok(_slot) = state.caches.probes.slots.acquire().await else {
            return;
        };
        let (ask, url) = (state.caches.probes.ask, t.url.clone());
        tokio::task::spawn_blocking(move || ask(&url))
            .await
            .unwrap_or((false, None, None, Some("probe crashed".into())))
    };
    // The server itself has no network: nothing was measured (#1162).
    if crate::alerts::unmeasured(&state, ok, code).await {
        return;
    }
    let (rule, failing) = match &t.env {
        None => (
            "down".to_owned(),
            cmd::record_probe(&state.meta, &t.project, ok, code, ms, err.as_deref()),
        ),
        Some(env) => {
            let found = openlens_meta::Probe {
                ok,
                status: code,
                ms,
                error: err.as_deref(),
            };
            uptime::record_env_probe(&state.meta, &t.project, env, &found);
            let key = t.key();
            let mut last = state.caches.env_checks.get(&key).unwrap_or_default();
            let failing = cmd::push_env_check(&mut last, ok);
            state.caches.env_checks.insert(key, last);
            (incident_rule(env, "down"), failing)
        }
    };
    if failing || ok {
        let cause = err.unwrap_or_else(|| "the probe failed".into());
        let cause = format!("{}: {cause}", t.url);
        Box::pin(cmd::track(
            &state, &t.project, &t.name, &rule, failing, &cause, t.wait,
        ))
        .await;
    }
}

/// Check every target of `projects` that no earlier round still holds, and
/// wait for the answers.
pub(crate) async fn round(state: &AppState, projects: &[openlens_meta::Project]) {
    let mut running = JoinSet::new();
    for t in projects.iter().flat_map(|p| targets(state, p)) {
        if let Some(claim) = Claim::take(&state.caches, t.key()) {
            running.spawn(check(state.clone(), t, claim));
        }
    }
    while let Some(done) = running.join_next().await {
        if let Err(err) = done {
            tracing::warn!(%err, "uptime check crashed");
        }
    }
}
