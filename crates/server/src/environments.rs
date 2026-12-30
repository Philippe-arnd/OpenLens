//! Environments per project (#410, D-034): host rules and aliases applied
//! to every captured batch, the upgrade seed, and the API that reads and
//! changes them (rules, aliases, hidden environments, monitors), and the
//! re-labelling of past events after a rule changed (#484). The rules and their precedence live in the engine
//! ([`openlens_engine::environments`]); this module stores them, caches
//! them and runs them.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use openlens_engine::environments::{self as env, Resolution, Rules};
use openlens_event::Event;
use openlens_meta::MetaError;
use serde_json::json;

use crate::{AppState, auth};

/// The project setting holding the rules.
const RULES: &str = "environments";
/// The project setting recording when the upgrade seed ran.
const SEEDED: &str = "environments_seeded";

/// A project's rules, as ingestion uses them.
#[derive(Debug, Default)]
pub(crate) struct ProjectEnv {
    pub(crate) rules: Rules,
    /// The upgrade seed ran for this project: unclassified hosts become
    /// `unknown`. Until then they keep what they sent.
    pub(crate) seeded: bool,
}

/// The rules as stored now.
///
/// # Errors
/// They cannot be read: that is not a project without rules, and saving
/// over them would erase them.
pub(crate) fn load(state: &AppState, project: &str) -> Result<ProjectEnv, MetaError> {
    let rules = state.meta.project_setting(project, RULES)?;
    let seeded = state.meta.project_setting(project, SEEDED)?.is_some();
    Ok(ProjectEnv {
        rules: Rules::parse(rules.as_deref()),
        seeded,
    })
}

/// The project's rules, from the cache (a minute) or the metadata store.
///
/// # Errors
/// They cannot be read; nothing is cached then.
pub(crate) fn read(state: &AppState, project: &str) -> Result<Arc<ProjectEnv>, MetaError> {
    if let Some(p) = state.caches.env_rules.get(&project.to_owned()) {
        return Ok(p);
    }
    let p = Arc::new(load(state, project)?);
    state.caches.env_rules.insert(project.to_owned(), p.clone());
    Ok(p)
}

/// [`read`], with no rule while they cannot be read.
pub(crate) fn current(state: &AppState, project: &str) -> Arc<ProjectEnv> {
    read(state, project).unwrap_or_else(|err| {
        tracing::warn!(project, %err, "environments: rules not read");
        Arc::default()
    })
}

/// The refusal of a change whose rules cannot be read.
pub(crate) fn unread(err: &MetaError) -> (StatusCode, String) {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        format!("the environment settings could not be read now, nothing was changed: {err}"),
    )
}

/// The sister hosts of the page asking for its flags (#710, D-112): the
/// page's host comes from the request's `Origin`, else its `Referer`.
/// Empty when neither is sent or no rule classifies that host.
pub(crate) fn sister_hosts(state: &AppState, project: &str, headers: &HeaderMap) -> Vec<String> {
    let page = ["origin", "referer"]
        .iter()
        .filter_map(|k| headers.get(*k).and_then(|v| v.to_str().ok()))
        .find_map(openlens_event::host_of);
    match page {
        Some(h) => current(state, project).rules.sister_hosts(&h),
        None => Vec::new(),
    }
}

/// Held across each read-modify-write of the rules ([`load`] then
/// [`save`]): the upgrade seed runs in the background, and without it a
/// change stored between the seed's read and its write was lost.
pub(crate) fn write_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Store `rules` for `project`; ingestion uses them from the next batch.
pub(crate) fn save(state: &AppState, project: &str, rules: &Rules) -> Result<(), String> {
    let r = state
        .meta
        .set_project_setting(project, RULES, &rules.to_json())
        .map_err(|e| e.to_string());
    state.caches.env_rules.remove(&project.to_owned());
    state.caches.env_unknown.remove(&project.to_owned());
    r
}

/// Apply the project's rules to a captured batch: events of a host
/// outside an active allow-list (#485) or of an ignored host are dropped,
/// the others get the environment the rules give them.
/// Starts the upgrade seed the first time a project is seen.
pub(crate) fn apply(state: &AppState, project: &str, events: &mut Vec<Event>) {
    let p = current(state, project);
    if !p.seeded {
        spawn_seed(state, project);
    }
    crate::allowlist::screen(state, project, &p.rules.allow, events);
    events.retain_mut(|e| {
        match env::resolve(&p.rules, p.seeded, e.url.as_deref(), &e.environment) {
            Resolution::Keep => true,
            Resolution::Set(name) => {
                e.environment = name;
                true
            }
            Resolution::Drop => false,
        }
    });
}

/// Store the seed's rules (#831): rules set while the seed ran are kept,
/// since it merges into the stored value, not over it, under the write
/// lock. Blocking. Returns how many rules it added.
pub(crate) fn merge_seed(state: &AppState, project: &str, seeded: &Rules) -> Result<usize, String> {
    let _held = write_lock();
    let mut now = load(state, project).map_err(|e| e.to_string())?.rules;
    let mut added = 0;
    for r in &seeded.rules {
        if now.lookup(&r.host).is_none()
            && env::set_environment_rule(&mut now, &r.host, &r.env).is_ok()
        {
            added += 1;
        }
    }
    save(state, project, &now)?;
    state
        .meta
        .set_project_setting(project, SEEDED, &chrono::Utc::now().to_rfc3339())
        .map_err(|e| e.to_string())?;
    state.caches.env_rules.remove(&project.to_owned());
    Ok(added)
}

/// The upgrade seed (D-034), once per project, in the background: every
/// host that sent production events in the last 30 days and that nothing
/// classifies gets a `production` rule, so an upgrade moves no host out of
/// production. A failure is logged and retried ten minutes later.
pub(crate) fn spawn_seed(state: &AppState, project: &str) {
    let key = project.to_owned();
    if state.caches.env_seeding.get(&key).is_some() {
        return;
    }
    state.caches.env_seeding.insert(key.clone(), ());
    let st = state.behind_pages();
    tokio::spawn(async move {
        // Read again: rules that could not be read look unseeded.
        let before = match read(&st, &key) {
            Ok(p) if p.seeded => return,
            Ok(p) => p,
            Err(err) => {
                tracing::warn!(project = %key, %err, "environments: seed failed; retried later");
                return;
            }
        };
        match env::seed_rules(&st.query, &key, &before.rules).await {
            Ok(seeded) => {
                let (s, k) = (st.clone(), key.clone());
                let stored = tokio::task::spawn_blocking(move || merge_seed(&s, &k, &seeded)).await;
                match stored {
                    Ok(Ok(n)) => {
                        st.caches.env_seeding.remove(&key);
                        tracing::info!(project = %key, rules = n, "environments: hosts kept in production")
                    }
                    Ok(Err(err)) => {
                        tracing::warn!(project = %key, %err, "environments: seed not stored")
                    }
                    Err(err) => tracing::warn!(project = %key, %err, "environments: seed crashed"),
                }
            }
            Err(err) => {
                tracing::warn!(project = %key, %err, "environments: seed failed; retried later")
            }
        }
        // On failure the marker stays until it expires (10 minutes), so a
        // failing seed is retried then, not on every captured batch.
    });
}

fn bad(status: StatusCode, msg: &str) -> Response {
    crate::apierr::json(status, msg)
}

/// `GET /api/projects/{id}/environments`: hosts per environment over the
/// last 28 days, the rules, the hosts still unclassified, and the state of
/// each environment now.
pub(crate) async fn api_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return bad(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let (st, id) = (state.clone(), project.clone());
    let p = match tokio::task::spawn_blocking(move || {
        st.meta.project(&id)?.map(|_| read(&st, &id)).transpose()
    })
    .await
    {
        Ok(Ok(Some(p))) => p,
        Ok(Ok(None)) => return bad(StatusCode::NOT_FOUND, "unknown project"),
        _ => {
            return bad(
                StatusCode::INTERNAL_SERVER_ERROR,
                "metadata store unavailable",
            );
        }
    };
    if !p.seeded {
        spawn_seed(&state, &project);
    }
    let e = match env::environments(&state.query, &project, &p.rules).await {
        Ok(e) => e,
        Err(e) => return bad(StatusCode::BAD_REQUEST, &e.to_string()),
    };
    let seen: Vec<String> = e.hosts.iter().map(|h| h.environment.clone()).collect();
    let (st, id, rules) = (state.clone(), project.clone(), p.rules.clone());
    let states = tokio::task::spawn_blocking(move || {
        openlens_engine::commands::status_page::environment_states(
            &st.meta,
            &id,
            &rules,
            &seen,
            chrono::Utc::now(),
        )
    })
    .await;
    match states {
        Ok(Ok(states)) => Json(json!({
            "states": states,
            "days": e.days,
            "hosts": e.hosts,
            "rules": e.rules,
            "unclassified": e.unclassified,
            "aliases": e.aliases,
            "hidden": e.hidden,
            "monitors": e.monitors,
            "seeded": p.seeded,
            "allow": crate::allowlist::report(&state, &project, &p.rules.allow),
        }))
        .into_response(),
        _ => bad(
            StatusCode::INTERNAL_SERVER_ERROR,
            "metadata store unavailable",
        ),
    }
}

/// A monitor as sent: the level may be left out (`log`).
#[derive(Debug, Clone, serde::Deserialize)]
pub(crate) struct MonitorChange {
    pub(crate) env: String,
    pub(crate) url: String,
    #[serde(default)]
    pub(crate) level: String,
}

/// A change to the environment settings sent with `PATCH
/// /api/projects/{id}`.
#[derive(Debug, Default, serde::Deserialize)]
pub(crate) struct RuleChange {
    /// Replace every host rule (the other settings stay).
    pub(crate) environment_rules: Option<Vec<env::Rule>>,
    /// Add or change one rule: `{"host", "env"}`.
    pub(crate) environment_rule: Option<env::Rule>,
    /// Remove the rule for this host.
    pub(crate) remove_environment_rule: Option<String>,
    /// Add or change an alias: `{"from", "to"}`.
    pub(crate) environment_alias: Option<env::Alias>,
    /// Remove the alias of this name.
    pub(crate) remove_environment_alias: Option<String>,
    /// Hide this environment from the selector.
    pub(crate) hide_environment: Option<String>,
    /// Show this hidden environment again.
    pub(crate) show_environment: Option<String>,
    /// Add or change a monitor: `{"env", "url", "level"}`.
    pub(crate) environment_monitor: Option<MonitorChange>,
    /// Remove the monitor of this environment.
    pub(crate) remove_environment_monitor: Option<String>,
    /// With `environment_rule`: re-label the host's past events (last 30
    /// days) to the new rule. On when left out (#802, D-126); `false`
    /// only saves the rule.
    #[serde(default)]
    pub(crate) relabel: Option<bool>,
}

impl RuleChange {
    pub(crate) fn is_empty(&self) -> bool {
        self.environment_rules.is_none()
            && self.environment_rule.is_none()
            && self.remove_environment_rule.is_none()
            && self.environment_alias.is_none()
            && self.remove_environment_alias.is_none()
            && self.hide_environment.is_none()
            && self.show_environment.is_none()
            && self.environment_monitor.is_none()
            && self.remove_environment_monitor.is_none()
    }
}

/// Apply a [`RuleChange`] to `project` and store it (engine commands
/// `set_environment_rule`, `remove_environment_rule`,
/// `set_environment_alias`, `remove_environment_alias`,
/// `hide_environment`, `set_environment_monitor` and
/// `remove_environment_monitor`). Returns the settings now in force, or
/// what is wrong with the request; nothing is stored on an error.
pub(crate) fn change(
    state: &AppState,
    project: &str,
    c: &RuleChange,
) -> Result<Rules, (StatusCode, String)> {
    let bad_request = |e: &str| (StatusCode::BAD_REQUEST, e.to_owned());
    let _held = write_lock();
    let mut rules = load(state, project).map_err(|e| unread(&e))?.rules;
    if let Some(all) = &c.environment_rules {
        if all.len() > env::MAX_RULES {
            return Err((
                StatusCode::BAD_REQUEST,
                "a project holds at most 200 host rules".into(),
            ));
        }
        // Only the host rules: aliases, hidden environments, monitors and
        // the allow-list are other settings.
        rules.rules.clear();
        for r in all {
            env::set_environment_rule(&mut rules, &r.host, &r.env)
                .map_err(|e| (StatusCode::BAD_REQUEST, format!("{}: {e}", r.host)))?;
        }
    }
    if let Some(h) = &c.remove_environment_rule
        && !env::remove_environment_rule(&mut rules, h)
    {
        return Err((StatusCode::NOT_FOUND, format!("no rule for {h}")));
    }
    if let Some(r) = &c.environment_rule {
        env::set_environment_rule(&mut rules, &r.host, &r.env).map_err(bad_request)?;
    }
    if let Some(f) = &c.remove_environment_alias
        && !env::remove_environment_alias(&mut rules, f)
    {
        return Err((StatusCode::NOT_FOUND, format!("no alias for {f}")));
    }
    if let Some(a) = &c.environment_alias {
        env::set_environment_alias(&mut rules, &a.from, &a.to).map_err(bad_request)?;
    }
    if let Some(e) = &c.hide_environment {
        env::hide_environment(&mut rules, e, true).map_err(bad_request)?;
    }
    if let Some(e) = &c.show_environment {
        env::hide_environment(&mut rules, e, false).map_err(bad_request)?;
    }
    if let Some(e) = &c.remove_environment_monitor
        && !env::remove_environment_monitor(&mut rules, e)
    {
        return Err((StatusCode::NOT_FOUND, format!("no monitor for {e}")));
    }
    if let Some(m) = &c.environment_monitor {
        env::set_environment_monitor(&mut rules, &m.env, &m.url, &m.level).map_err(bad_request)?;
    }
    save(state, project, &rules).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(rules)
}

/// The rules after a change, and the re-labelling it ran, if any (its
/// error as text).
pub(crate) type Changed = (Rules, Option<Result<env::Relabelled, String>>);

/// [`change`], then the re-labelling of the new rule's host (#802,
/// D-126): a rule set with `environment_rule` moves that host's past
/// events (exact or `*.suffix`, the last [`env::RELABEL_DAYS`] days) to
/// the environment the rules now give, unless `relabel` is `false` or the
/// rule is `ignore` (re-labelling never deletes). The rule is stored even
/// when the re-labelling fails: its error comes back as the second value.
pub(crate) fn change_and_relabel(
    state: &AppState,
    project: &str,
    c: &RuleChange,
) -> Result<Changed, (StatusCode, String)> {
    let rules = change(state, project, c)?;
    let relabelled = c
        .environment_rule
        .as_ref()
        .filter(|r| c.relabel != Some(false) && !r.env.trim().eq_ignore_ascii_case(env::IGNORE))
        .map(|r| {
            let req = RelabelRequest {
                host: r.host.clone(),
                days: None,
                dry_run: false,
            };
            relabel(state, project, &req).map_err(|(_, msg)| msg)
        });
    Ok((rules, relabelled))
}

/// The app address's host gets a `production` rule, and its past events
/// are re-labelled (#799, point 7a; #802): run when the address is set or
/// changed. Nothing when a rule or a hostname pattern already classifies
/// the host. Blocking. Returns the re-labelling when a rule was added.
pub(crate) fn classify_app_host(
    state: &AppState,
    project: &str,
    app_url: &str,
) -> Option<Result<env::Relabelled, String>> {
    let now = match load(state, project) {
        Ok(p) => p.rules,
        Err(e) => return Some(Err(unread(&e).1)),
    };
    let host = env::app_host_rule(&now, app_url)?;
    let c = RuleChange {
        environment_rule: Some(env::Rule {
            host,
            env: env::APP_HOST_ENVIRONMENT.to_owned(),
        }),
        ..Default::default()
    };
    match change_and_relabel(state, project, &c) {
        Ok((_, relabelled)) => relabelled,
        Err((_, msg)) => Some(Err(msg)),
    }
}

/// The environment settings as the API answers a change.
pub(crate) fn as_json(r: &Rules) -> serde_json::Value {
    json!({
        "environment_rules": r.rules,
        "environment_aliases": r.aliases,
        "hidden_environments": r.hidden,
        "environment_monitors": r.monitors,
    })
}

/// A re-labelling as sent to `POST /api/projects/{id}/environments`
/// (#484): a host or `*.suffix`, the days (default 30, at most 90), and
/// whether to only count.
#[derive(Debug, Default, serde::Deserialize)]
pub(crate) struct RelabelRequest {
    pub(crate) host: String,
    #[serde(default)]
    pub(crate) days: Option<i64>,
    #[serde(default)]
    pub(crate) dry_run: bool,
}

/// Re-label the past events of a host (blocking; engine command
/// `relabel_environment` run on the files): each event of the host over
/// the last `days` UTC days, today included, gets the environment the
/// current rules give, through the same rewrite as erasure. A dry run
/// only counts. After a rewrite the project's board cache is dropped, and
/// the closed days rewritten are rolled up again by the next pass.
pub(crate) fn relabel(
    state: &AppState,
    project: &str,
    req: &RelabelRequest,
) -> Result<env::Relabelled, (StatusCode, String)> {
    let (pattern, days) =
        env::check_relabel(&req.host, req.days).map_err(|e| (StatusCode::BAD_REQUEST, e.into()))?;
    let failed = |e: String| (StatusCode::INTERNAL_SERVER_ERROR, e);
    // The rules as stored now, not as cached a minute ago.
    let p = load(state, project).map_err(|e| unread(&e))?;
    let to = chrono::Utc::now().date_naive();
    let from = to - chrono::Duration::days(days - 1);
    let target = |url: Option<&str>, stored: &str| {
        let host = openlens_event::host_of(url?)?;
        if !env::covers(&pattern, &host) {
            return None;
        }
        env::relabel_target(&p.rules, p.seeded, &host, stored)
    };
    let moves = {
        let _guard = crate::privacy::MAINTENANCE
            .lock()
            .map_err(|_| failed("maintenance lock poisoned".into()))?;
        crate::flush_for(state, project).map_err(failed)?;
        openlens_storage::relabel::relabel(&state.data_dir, project, from, to, &target, req.dry_run)
            .map_err(|e| failed(e.to_string()))?
    };
    let done = env::Relabelled::new(pattern, days, req.dry_run, moves);
    if !req.dry_run && done.events > 0 {
        state.caches.env_unknown.remove(&project.to_owned());
        crate::privacy::erased(state, project);
        state
            .boards
            .closed()
            .days_changed(project, crate::closed_days::span(from, to));
    }
    Ok(done)
}

/// `POST /api/projects/{id}/environments` with `{"host", "days",
/// "dry_run"}`: re-label the past events of a host (#484), audited as
/// `environments.relabel` unless it is a dry run.
pub(crate) async fn api_relabel(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
    Json(req): Json<RelabelRequest>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return bad(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let (st, id) = (state.clone(), project.clone());
    let done = tokio::task::spawn_blocking(move || match st.meta.project(&id) {
        Ok(Some(_)) => relabel(&st, &id, &req),
        Ok(None) => Err((StatusCode::NOT_FOUND, "unknown project".into())),
        Err(_) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            "metadata store unavailable".into(),
        )),
    })
    .await;
    match done {
        Ok(Ok(r)) => {
            audit_relabel(&state, &headers, &project, &r);
            Json(r).into_response()
        }
        Ok(Err((status, msg))) => bad(status, &msg),
        Err(_) => bad(StatusCode::INTERNAL_SERVER_ERROR, "re-labelling failed"),
    }
}

/// Record a re-labelling that wrote something (dry runs are not audited).
pub(crate) fn audit_relabel(
    state: &AppState,
    headers: &HeaderMap,
    project: &str,
    r: &env::Relabelled,
) {
    if r.dry_run {
        return;
    }
    let moves: Vec<String> = r
        .moves
        .iter()
        .map(|m| format!("{}→{} {}", m.from, m.to, m.events))
        .collect();
    let detail = format!(
        "{} last {} days: {} events ({})",
        r.host,
        r.days,
        r.events,
        moves.join(", ")
    );
    crate::privacy::audit(
        state,
        headers,
        Some(project),
        "environments.relabel",
        &detail.chars().take(500).collect::<String>(),
    );
}

/// The environments `b`'s selector offers for `project` (#802, engine
/// command `offered_environments`): hidden ones left out (except the one
/// opened), and `unknown` only while a host's events are still stored
/// under it, with the count of hosts left to classify.
pub(crate) async fn offer(
    state: &AppState,
    project: &str,
    b: &mut openlens_engine::Board,
    selected: &str,
) {
    let seen = std::mem::take(&mut b.environments);
    let unknown = if seen
        .iter()
        .any(|e| e == openlens_event::UNKNOWN_ENVIRONMENT)
    {
        unknown_hosts(state, project).await
    } else {
        None
    };
    let o = env::offered(
        &current(state, project).rules,
        seen,
        selected,
        unknown.as_ref().map(|h| h.as_slice()),
    );
    b.environments = o.environments;
    b.unclassified_hosts = o.unclassified;
}

/// The hosts stored as `unknown` in `project`, from the cache (a minute)
/// or the events. `None` when they cannot be read: `unknown` then stays
/// offered as seen.
async fn unknown_hosts(state: &AppState, project: &str) -> Option<Arc<Vec<String>>> {
    let key = project.to_owned();
    if let Some(h) = state.caches.env_unknown.get(&key) {
        return Some(h);
    }
    match env::unknown_hosts(&state.query, project).await {
        Ok(h) => {
            let h = Arc::new(h);
            state.caches.env_unknown.insert(key, h.clone());
            Some(h)
        }
        Err(err) => {
            tracing::warn!(project = %project, %err, "environments: unknown hosts not read");
            None
        }
    }
}

#[cfg(test)]
#[path = "environments_lock_tests.rs"]
mod lock_tests;
