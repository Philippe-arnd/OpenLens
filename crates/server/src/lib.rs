//! HTTP server: capture and flag endpoints, query API, health checks and the
//! dashboard.
//!
//! Layer: L5 (see `docs/architecture.md`).

mod access;
mod accounts;
mod agent_visitors;
mod alert_channels;
mod alert_routing;
mod alert_rules;
mod alert_rules_page;
mod alert_send;
mod alerts;
mod allowlist;
mod announcements;
mod api;
mod apierr;
mod approvals;
mod ask;
mod audience;
mod auth;
pub mod backup;
mod backups;
mod board_jobs;
mod board_query;
pub mod boards;
pub mod cache;
mod capacity;
mod capture;
mod check_ins;
pub mod closed_days;
mod cohorts;
mod cold;
mod commands;
mod comments;
mod connect_app;
mod cookieless;
mod csrf;
mod delivery;
mod digest;
mod environments;
mod errpages;
mod explore;
mod features;
mod feedback;
mod feedback_themes;
mod findings;
mod flags;
mod goals;
mod handbook;
mod hooks;
mod icon;
pub mod identity;
mod imports;
mod learnings;
mod llm;
mod llm_presets;
mod log_path;
mod maintainers;
mod maintenance;
mod manage;
pub mod mcp_http;
mod metrics;
mod network;
mod next_actions;
mod oidc;
mod openapi;
mod orders;
mod otlp;
mod password;
mod portfolio;
mod privacy;
mod probes;
mod proxies;
mod purge;
pub use purge::sweep_deleted_projects;
mod instance_status_page;
mod releases;
mod replay;
mod rollup_pass;
mod rollup_write;
mod rounds;
mod routes_api;
mod s3;
mod scopes;
mod sdk_bundles;
pub mod secrets;
mod self_usage;
mod serve;
mod settings;
mod setup;
mod share;
mod signed_agent;
mod slo;
mod status_page;
mod storage;
mod stored_urls;
mod streamed;
mod subscriptions;
mod surveys;
mod tickets;
mod timeline;
mod tls;
pub mod tokens;
mod totp;
mod update;
mod users;
mod web;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{get, post};
use openlens_meta::Meta;
use openlens_storage::Writer;
use tower_http::cors::CorsLayer;

/// Largest accepted request body (compressed), in bytes.
pub const MAX_BODY: usize = 1024 * 1024;
/// Largest accepted body after gzip decompression, in bytes.
pub const MAX_INFLATED: u64 = 8 * 1024 * 1024;

/// Shared server state.
#[derive(Clone)]
pub struct AppState {
    /// Metadata store.
    pub meta: Arc<Meta>,
    /// Event writer (WAL + Parquet).
    pub writer: Arc<Mutex<Writer>>,
    /// Data root.
    pub data_dir: PathBuf,
    /// Admin token for the dashboard and API.
    /// SHA-256 (hex) of the admin token: the token itself is never kept.
    pub admin_token_hash: Arc<str>,
    /// Signs session cookies and the OIDC flow ([`secrets::session_key`]).
    pub session_key: Arc<str>,
    /// Query engine over the data root.
    pub query: openlens_query::QueryEngine,
    /// Board results shared across requests (#291).
    pub boards: boards::BoardCache,
    /// Held while a flush writes Parquet, so flushes never overlap (#293).
    pub flushing: Arc<Mutex<()>>,
    /// Counters for `/metrics` (#296).
    pub metrics: Arc<metrics::Metrics>,
    /// Free and total bytes of the volume holding a directory: [`disk_space`]
    /// in production; tests put a fake here to fill the disk (#346).
    pub disk_space: DiskSpace,
    /// Session generation (#342): part of every cookie's signature, bumped
    /// by *Sign out everywhere*. Load it with [`tokens::session_generation`].
    pub session_gen: Arc<std::sync::atomic::AtomicU64>,
    /// In-memory caches and limiters, each with a size limit (#309).
    pub caches: Arc<cache::Caches>,
}

/// How the server reads the free space of its data volume.
pub type DiskSpace = fn(&std::path::Path) -> Option<(u64, u64)>;

pub use capture::disk_space;
pub use serve::{HEADER_READ_TIMEOUT, serve};

/// The OpenAPI document of the API (#312), for clients to check
/// themselves against.
pub fn openapi_document() -> serde_json::Value {
    openapi::document()
}

/// Build the application router.
pub fn router(state: AppState) -> Router {
    openlens_ui::set_prefs_source(web::current_prefs);
    openlens_ui::set_nav_project_source(web::current_nav_project);
    openlens_ui::set_admin_source(web::current_admin);
    openlens_ui::set_portfolio_source(web::current_portfolio);
    openlens_ui::set_signed_source(web::current_signed);
    openlens_ui::set_name_source(web::current_name);
    openlens_ui::set_icon_source(icon::current_has_icon);
    let capture = Router::new()
        .route("/capture", post(capture::capture))
        .route("/e", post(capture::capture))
        .route("/flags", get(flags::public))
        .route("/r", post(replay::ingest))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(CorsLayer::permissive())
        .layer(tower_http::timeout::TimeoutLayer::with_status_code(
            axum::http::StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(10),
        ));
    let app = Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(metrics::readyz))
        .route("/metrics", get(metrics::metrics))
        .route("/version", get(version))
        .route("/c.js", get(sdk_bundles::sdk))
        .route("/r.js", get(sdk_bundles::recorder))
        .route("/s.js", get(sdk_bundles::survey_widget))
        .route("/sdk/r/{file}", get(sdk_bundles::recorder_hashed))
        .route("/sdk/s/{file}", get(sdk_bundles::survey_hashed))
        .route("/m.js", get(sdk_bundles::mood_widget))
        .route("/sdk/m/{file}", get(sdk_bundles::mood_hashed))
        .route("/agents.md", get(agents_guide))
        .route("/api/projects/{project}/digest", get(digest::api))
        .route("/api/digest", get(digest::api_all))
        .route("/api/openapi.json", get(openapi::serve))
        .route("/oidc/start", get(oidc::start))
        .route("/oidc/callback", get(oidc::callback))
        .merge(api::routes())
        .merge(board_jobs::routes())
        .merge(flags::routes())
        .merge(surveys::routes())
        .merge(replay::routes())
        .merge(web::routes())
        .merge(releases::routes())
        .merge(delivery::routes())
        .merge(routes_api::routes())
        .merge(hooks::routes())
        .merge(maintenance::routes())
        .merge(announcements::routes())
        .merge(slo::routes())
        .merge(status_page::routes())
        .merge(instance_status_page::routes())
        .merge(check_ins::routes())
        .merge(alert_channels::routes())
        .merge(alert_rules::routes())
        .merge(orders::routes())
        .merge(alert_rules_page::routes())
        .merge(learnings::routes())
        .merge(capacity::routes())
        .merge(portfolio::routes())
        .merge(setup::routes())
        .merge(approvals::routes())
        .merge(mcp_http::routes())
        .merge(feedback::routes())
        .merge(findings::routes())
        .merge(accounts::routes())
        .merge(subscriptions::routes())
        // What the framework refuses under /api answers JSON too (#1188),
        // before it is compressed.
        .layer(axum::middleware::from_fn(errpages::refusals))
        // Pages, the API, the scripts and the assets go out gzip or Brotli
        // compressed when the client asks (#674). The ingestion routes are
        // merged after this layer, so their responses stay as they were.
        .layer(tower_http::compression::CompressionLayer::new())
        .merge(capture)
        .merge(otlp::routes())
        .layer(axum::middleware::from_fn(csrf::layer))
        // Unknown URLs get a page, or JSON under /api (#679).
        .fallback(errpages::not_found)
        // Pages, the API and Ask get two minutes, then an explained 504.
        .layer(axum::middleware::from_fn(errpages::deadline))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            scopes::layer,
        ))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            web::access_layer,
        ))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            web::nav_layer,
        ))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            web::display_layer,
        ))
        .layer(axum::middleware::from_fn(web::theme_layer))
        // One span per request, tagged with its id; the id is returned in
        // `x-request-id` (kept from the proxy when it sent one) (#296). No
        // secret carried in a path is logged ([`log_path`]).
        .layer(
            tower_http::trace::TraceLayer::new_for_http().make_span_with(
                |req: &axum::http::Request<axum::body::Body>| {
                    let id = req
                        .headers()
                        .get("x-request-id")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("");
                    tracing::info_span!("request", method = %req.method(), path = %log_path::redact(req.uri().path()), id)
                },
            ),
        )
        .layer(tower_http::request_id::PropagateRequestIdLayer::x_request_id())
        .layer(tower_http::request_id::SetRequestIdLayer::x_request_id(
            tower_http::request_id::MakeRequestUuid,
        ))
        // Added last, so it runs first: the other layers read only the
        // forwarded headers it kept, and every answer passes through it,
        // the fallback's and the other layers' refusals included.
        .layer(axum::middleware::from_fn(trusted_headers_layer))
        .with_state(state);
    // `/api/v1/...` is the versioned prefix of the same routes (#312): the
    // request goes through the whole app again as `/api/...`.
    let v1 = tower::ServiceExt::map_request(app.clone(), |mut req: axum::extract::Request| {
        let rest = req.uri().path_and_query().map_or("/", |p| p.as_str());
        if let Ok(uri) = format!("/api{rest}").parse() {
            *req.uri_mut() = uri;
        }
        req
    });
    app.nest_service("/api/v1", v1)
}

/// The agent wiring guide, served so an agent can fetch it from the server
/// it is wiring an app to.
const AGENTS_MD: &str = include_str!("../../../docs/agents/wire.md");

async fn agents_guide() -> impl axum::response::IntoResponse {
    (
        [
            ("content-type", "text/markdown; charset=utf-8"),
            ("x-content-type-options", "nosniff"),
        ],
        AGENTS_MD,
    )
}

/// Liveness probe used by the container healthcheck.
async fn healthz() -> &'static str {
    "ok"
}

/// `GET /version` (#258): the running version, public, so a release can
/// check that an instance was redeployed (`/healthz` stays a bare `ok`).
async fn version() -> impl axum::response::IntoResponse {
    (
        [
            ("cache-control", "no-store"),
            ("access-control-allow-origin", "*"),
        ],
        axum::Json(serde_json::json!({ "version": env!("CARGO_PKG_VERSION") })),
    )
}

/// Run the periodic jobs: flush buffered events per the flush policy,
/// compact closed days and apply retention (D-015), and check for a newer release
/// once a day. Runs until the process exits.
pub async fn background(state: AppState) {
    run_jobs(
        state,
        |st| Box::pin(async move { digest::maybe_send(&st).await }),
        Duration::from_secs(600),
    )
    .await;
}

/// A periodic job, as a future factory (tests swap the digest for one
/// that never finishes, #311).
type Job = fn(AppState) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>;

/// One task per periodic job (#311), each on its own interval, so a slow
/// one (an SMTP server that hangs, a long backup) never holds up the
/// flush: events still reach Parquet every few seconds. Backups, the S3
/// copy and compaction take turns on one lock, as they did in one loop.
async fn run_jobs(state: AppState, digest: Job, digest_first: Duration) {
    use rounds::caught;
    use tokio::time::{MissedTickBehavior, interval_at};
    // A board that a job asks for is nobody looking at it (D-264).
    let state = AppState {
        boards: state.boards.for_jobs(),
        ..state
    };
    tokio::spawn(update::update_check());
    let heavy = Arc::new(tokio::sync::Mutex::new(()));
    // Identity tables filled from the files once, after an upgrade (#450).
    let backfill = tokio::spawn(identity::backfill_all(state.clone()));
    // Set once the first compaction and rollup pass are done: the default
    // boards are computed ahead only after the start-up work, so the two
    // do not add up in memory (D-074).
    let (started, mut started_rx) = tokio::sync::watch::channel(false);
    let every = |first: Duration, period: Duration| {
        let mut t = interval_at(tokio::time::Instant::now() + first, period);
        t.set_missed_tick_behavior(MissedTickBehavior::Delay);
        t
    };
    // Flush: every 2 s, when the buffer is due.
    let st = state.clone();
    let mut t = every(Duration::ZERO, Duration::from_secs(2));
    let flusher = tokio::spawn(async move {
        loop {
            t.tick().await;
            // It holds no data: a flush that crashed must not stop the next.
            st.flushing.clear_poison();
            let s = st.clone();
            match tokio::task::spawn_blocking(move || flush(&s)).await {
                Ok(Ok(())) => {}
                Ok(Err(err)) => tracing::error!(%err, "background flush failed"),
                Err(err) => tracing::error!(%err, "background flush crashed"),
            }
        }
    });
    // Compaction and retention: at start, then every 10 minutes.
    let (st, lock) = (state.clone(), heavy.clone());
    let mut t = every(Duration::ZERO, Duration::from_secs(600));
    tokio::spawn(async move {
        let mut retries = rollup_pass::Retries::default();
        loop {
            t.tick().await;
            let _turn = lock.lock().await;
            // It holds no data: a pass that crashed must not stop the next.
            privacy::MAINTENANCE.clear_poison();
            let s = st.clone();
            match tokio::task::spawn_blocking(move || compact(&s)).await {
                Ok(Ok(())) => {}
                Ok(Err(err)) => tracing::error!(%err, "compaction failed"),
                Err(err) => tracing::error!(%err, "compaction crashed"),
            }
            // The route-stats window, after a disk measurement (#628).
            caught("route-stats window", capacity::refresh_window(&st)).await;
            caught("rollups", roll_up(&st, chrono::Utc::now(), &mut retries)).await;
            started.send_replace(true);
        }
    });
    // Default boards computed ahead (D-072): once the start-up work is
    // done, then every 10 s, after new data while someone looks at them.
    let st = state.clone();
    tokio::spawn(async move {
        let _ = backfill.await;
        let _ = started_rx.wait_for(|done| *done).await;
        let mut t = every(Duration::ZERO, Duration::from_secs(10));
        loop {
            t.tick().await;
            caught("boards ahead", boards::prewarm(&st)).await;
        }
    });
    // S3 copy: 5 minutes after start, then hourly.
    let (st, lock) = (state.clone(), heavy.clone());
    let mut t = every(Duration::from_secs(300), Duration::from_secs(3600));
    tokio::spawn(async move {
        loop {
            t.tick().await;
            let Some((cfg, _)) = s3::configured(&st.meta, &st.data_dir) else {
                continue;
            };
            let _turn = lock.lock().await;
            let (root, meta) = (st.data_dir.clone(), st.meta.clone());
            let boards = st.boards.clone();
            let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
            match tokio::task::spawn_blocking(move || {
                let r = s3::sync(&cfg, &root, &meta, &today);
                s3::record(&meta, &r);
                // A day that fails to upload does not stop erasure and expiry.
                if (r.is_ok() || s3::reachable(&cfg)) && cold::run(&cfg, &root, &meta) {
                    // Days moved, expired or erased (#516).
                    boards.closed().all_changed();
                }
                r
            })
            .await
            {
                Ok(Ok(0)) => {}
                Ok(Ok(n)) => tracing::info!(objects = n, "copied to S3"),
                Ok(Err(err)) => tracing::warn!(%err, "S3 copy failed; will retry next hour"),
                Err(err) => tracing::warn!(%err, "S3 copy task crashed"),
            }
        }
    });
    // Backups: checked every minute against the plan.
    let (st, lock) = (state.clone(), heavy);
    let mut t = every(Duration::from_secs(60), Duration::from_secs(60));
    tokio::spawn(async move {
        loop {
            t.tick().await;
            let _turn = lock.lock().await;
            caught("backup", backups::tick(&st)).await;
        }
    });
    // OpenLens's own footprint (#990): a start counted now, then the
    // resident memory sampled every minute into today's row.
    let st = state.clone();
    let mut t = every(Duration::ZERO, Duration::from_secs(60));
    tokio::spawn(async move {
        let s = st.clone();
        let _ = tokio::task::spawn_blocking(move || self_usage::boot(&s)).await;
        loop {
            t.tick().await;
            let s = st.clone();
            if let Err(err) = tokio::task::spawn_blocking(move || self_usage::sample(&s)).await {
                tracing::warn!(%err, "footprint sample crashed");
            }
        }
    });
    // Alerts: every minute; a round can be slow, so each is its own task.
    let st = state.clone();
    let mut t = every(Duration::from_secs(60), Duration::from_secs(60));
    tokio::spawn(async move {
        let mut minute: u64 = 0;
        // Once (#1143): the alerts that judged become drafts.
        let mut stopped = alerts::stop_judged(&st).await;
        loop {
            t.tick().await;
            minute += 1;
            if !stopped {
                stopped = alerts::stop_judged(&st).await;
            }
            let s = st.clone();
            tokio::spawn(async move { alerts::tick(&s, minute).await });
        }
    });
    // Feedback themes (#1127): checked every 10 minutes.
    feedback_themes::spawn(state.clone());
    // Follow-up questions' cohorts (#1131): read every 10 minutes.
    cohorts::spawn(state.clone());
    // Weekly digest: checked every 10 minutes.
    let st = state;
    let mut t = every(digest_first, Duration::from_secs(600));
    tokio::spawn(async move {
        loop {
            t.tick().await;
            caught("digest", digest(st.clone())).await;
        }
    });
    // The flush task runs for the life of the process.
    let _ = flusher.await;
}

fn flush(state: &AppState) -> Result<(), String> {
    {
        // Only the hand-over runs under the writer lock: captures keep
        // appending while the segments are written (#293).
        let _flushing = state.flushing.lock().map_err(|_| "flush lock poisoned")?;
        let pending = {
            let mut w = state.writer.lock().map_err(|_| "writer lock poisoned")?;
            if w.should_flush() {
                w.take().map_err(|e| e.to_string())?
            } else {
                None
            }
        };
        if let Some(pending) = pending {
            let started = std::time::Instant::now();
            match pending.write() {
                Ok(n) => {
                    state.metrics.flushed(n, started.elapsed().as_millis());
                    tracing::debug!(n, "flushed events to parquet");
                    capture::releases::note_landed(state, pending.releases());
                    for project in pending.projects() {
                        state.boards.bump(&project);
                    }
                    // Late events mark their closed days (#516).
                    for (project, days) in pending.days() {
                        state.boards.closed().days_changed(&project, days);
                    }
                }
                Err(e) => {
                    if let Ok(mut w) = state.writer.lock() {
                        w.restore(pending);
                    }
                    return Err(e.to_string());
                }
            }
        }
    }
    Ok(())
}

/// Compaction, erasure re-apply and retention for every project.
fn compact(state: &AppState) -> Result<(), String> {
    let _guard = privacy::MAINTENANCE
        .lock()
        .map_err(|_| "maintenance lock poisoned")?;
    // What the disk holds, for the recordings a day it allows (#606,
    // D-088): measured at most hourly.
    capacity::refresh(state);
    for p in state.meta.projects().map_err(|e| e.to_string())? {
        let now = chrono::Utc::now();
        stored_urls::clean(state, &p.id);
        // Compaction, erasure and retention below rewrite files.
        state.boards.bump(&p.id);
        match openlens_storage::compact_days(&state.data_dir, &p.id, now) {
            Ok(days) => state.boards.closed().days_changed(&p.id, days),
            Err(err) => tracing::warn!(project = %p.id, %err, "compaction failed"),
        }
        // People forgotten lately: rewritten out again, in case a
        // restore or a late flush brought rows back (#230).
        let recent = state
            .meta
            .forgotten_since(&p.id, now.timestamp() - 2 * 86400)
            .unwrap_or_default();
        if !recent.is_empty() {
            let ids: std::collections::HashSet<String> = recent.into_iter().collect();
            match openlens_storage::erase(&state.data_dir, &p.id, &ids) {
                Ok(0) => {}
                Ok(_) => {
                    privacy::erased(state, &p.id);
                    state.boards.closed().project_changed(&p.id);
                }
                Err(err) => tracing::warn!(project = %p.id, %err, "erasure re-apply failed"),
            }
        }
        match openlens_storage::prune(&state.data_dir, &p.id, now) {
            Ok(0) => {}
            Ok(n) => {
                state.boards.closed().project_changed(&p.id);
                tracing::info!(project = %p.id, days = n, "expired old event days");
            }
            Err(err) => tracing::warn!(project = %p.id, %err, "event retention failed"),
        }
        // Click labels and positions go after 30 days, once rolled up (#324).
        match openlens_storage::trim_clicks(&state.data_dir, &p.id, now) {
            Ok(0) => {}
            Ok(n) => {
                state.boards.closed().project_changed(&p.id);
                tracing::info!(project = %p.id, clicks = n, "trimmed old click detail");
            }
            Err(err) => tracing::warn!(project = %p.id, %err, "click trimming failed"),
        }
        feedback::trim(state, &p.id, now); // Texts go after 90 days (#718).
        match openlens_replay::prune(&state.data_dir, &p.id, now) {
            Ok(0) => {}
            Ok(n) => tracing::info!(project = %p.id, recordings = n, "expired old recordings"),
            Err(err) => tracing::warn!(project = %p.id, %err, "replay retention failed"),
        }
    }
    // Files a late flush wrote for a project deleted meanwhile.
    purge::sweep_deleted_projects(state);
    Ok(())
}

/// Closed days rolled up per project and pass, so a first pass over a
/// long history does not hold the heavy lock for long (#322). Counted in
/// tables, whatever the days they belong to.
const ROLLUPS_PER_PASS: usize = 7;

/// How long a pass goes on starting tables of one project (#1196, D-261).
/// A protection, not a setting (rule 17): a table may take two minutes and
/// waits for the boards under way, so their number alone does not bound how
/// long a pass holds the heavy lock. One table that never ends leaves time
/// for others, and a project's pass is over before the next one is due.
const PASS_LIMIT: Duration = Duration::from_secs(300);

/// Roll up closed days, a few tables per pass, one by one (#1196, D-261):
/// the tables a day lacks (#322, #451), then those made with another feature
/// map than the one in force (#1212, D-271) or before some of their events
/// came (#1215, D-272). A table that fails is left to a later pass (`retries`)
/// and stops nothing else; one whose events were erased or imported meanwhile
/// is done on the next pass. Returns the days that got their last table.
async fn roll_up(
    state: &AppState,
    now: chrono::DateTime<chrono::Utc>,
    retries: &mut rollup_pass::Retries,
) -> usize {
    use openlens_storage::rollup;
    use rollup_write::Outcome;
    let projects = match state.meta.projects() {
        Ok(p) => p,
        Err(err) => {
            tracing::warn!(%err, "rollups: cannot list projects");
            return 0;
        }
    };
    retries.start_pass(&projects);
    let most = ROLLUPS_PER_PASS * rollup::tables().len();
    let mut complete = 0;
    for p in projects {
        let Some(tables) = rollup_pass::to_do(state, &p.id, now).await else {
            continue;
        };
        let whole = |day| rollup::lacking(&state.data_dir, &p.id, day).is_empty();
        let started = std::time::Instant::now();
        for (day, table) in retries.due(&p.id, tables).into_iter().take(most) {
            if started.elapsed() >= PASS_LIMIT {
                break;
            }
            let was_whole = whole(day);
            match rollup_pass::table(state, &p.id, day, table).await {
                Outcome::Written => complete += usize::from(!was_whole && whole(day)),
                Outcome::Refused => {}
                Outcome::Failed => retries.failed(&p.id, (day, table)),
                Outcome::Stop => return complete,
            }
        }
    }
    complete
}

/// Flush everything still buffered (used on shutdown).
pub fn flush_now(state: &AppState) -> Result<usize, String> {
    let _flushing = state.flushing.lock().map_err(|_| "flush lock poisoned")?;
    let mut w = state.writer.lock().map_err(|_| "writer lock poisoned")?;
    let projects = w.buffered_projects();
    let days = w.buffered_days();
    let releases = w.buffered_releases();
    let n = w.flush().map_err(|e| e.to_string())?;
    capture::releases::note_landed(state, releases);
    for project in projects {
        state.boards.bump(&project);
    }
    for (project, days) in days {
        state.boards.closed().days_changed(&project, days);
    }
    Ok(n)
}

/// Whether `given` is the admin token (hashes compared in constant time).
pub(crate) fn admin_token_matches(state: &AppState, given: &str) -> bool {
    token_matches(&openlens_meta::sha256_hex(given), &state.admin_token_hash)
}

/// Constant-time string comparison.
pub(crate) fn token_matches(given: &str, expected: &str) -> bool {
    use subtle::ConstantTimeEq;
    given.len() == expected.len() && bool::from(given.as_bytes().ct_eq(expected.as_bytes()))
}

/// The environment variable `name`. An empty one counts as not set: a
/// Compose file passes `X=${X}` empty when nobody set it.
pub(crate) fn env_var(name: &str) -> Option<String> {
    given(std::env::var(name).ok())
}

fn given(v: Option<String>) -> Option<String> {
    v.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

/// The fixed public base URL of this server (`OPENLENS_PUBLIC_URL`, or
/// `SERVICE_URL_OPENLENS`), without a trailing slash, when one is set:
/// what background passes put in the links they write (#575).
#[must_use]
pub fn fixed_public_url() -> Option<String> {
    first_url([
        std::env::var("OPENLENS_PUBLIC_URL").ok(),
        std::env::var("SERVICE_URL_OPENLENS").ok(),
    ])
}

/// The first address given, without a trailing slash.
fn first_url(from: [Option<String>; 2]) -> Option<String> {
    let url = from.into_iter().find_map(given)?;
    given(Some(url.trim_end_matches('/').to_owned()))
}

/// Public base URL of this server as the client sees it: the fixed
/// `OPENLENS_PUBLIC_URL` (or `SERVICE_URL_OPENLENS`) when one is set,
/// otherwise the request's `Host`, with `X-Forwarded-Host` and
/// `X-Forwarded-Proto` honoured only because [`trusted_headers_layer`] has
/// already stripped both from any connection that is not a trusted proxy
/// (SEC-06).
pub(crate) fn public_url(headers: &axum::http::HeaderMap) -> String {
    if let Some(fixed) = fixed_public_url() {
        return fixed;
    }
    let host = headers
        .get("x-forwarded-host")
        .or_else(|| headers.get("host"))
        .and_then(|v| v.to_str().ok())
        .filter(|h| {
            h.len() < 256
                && h.chars()
                    .all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c))
        })
        .unwrap_or("localhost:8686");
    let proto = match headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
    {
        Some("https") => "https",
        _ => "http",
    };
    format!("{proto}://{host}")
}

/// SEC-06: strip `X-Forwarded-Host` and `X-Forwarded-Proto` from any
/// connection that is not [`capture::trusted_proxy`], before anything else
/// in the app (the CSRF same-origin check, [`public_url`], the session
/// cookie, the OIDC redirect) can read them. A request with no
/// `ConnectInfo` (a direct local call, as in most tests) is treated as
/// trusted, the same as everywhere else this server decides who to trust.
///
/// Also sets the response headers that follow from the same public URL:
/// HSTS when it is HTTPS, `nosniff` on every response (D-136), and, on
/// `/api`, `no-store` since those responses carry session-authenticated
/// JSON.
pub(crate) async fn trusted_headers_layer(
    mut req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::http::{HeaderValue, header};

    let trusted = req
        .extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .is_none_or(|c| capture::trusted_proxy(c.0.ip()));
    if !trusted {
        req.headers_mut().remove("x-forwarded-host");
        req.headers_mut().remove("x-forwarded-proto");
    }
    let https = public_url(req.headers()).starts_with("https://");
    let api = req.uri().path().starts_with("/api");
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    if https {
        h.insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000"),
        );
    }
    // Every response (D-136): under `script-src 'self'`, a same-origin
    // response that is not JavaScript (JSON, CSV, text) must never run as a
    // script.
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if api {
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    res
}

/// The original source position of each error group's latest stack, using
/// the source maps uploaded for that occurrence's release.
pub(crate) async fn resolve_frames(
    state: &AppState,
    project: &str,
    groups: &[openlens_engine::ErrorGroup],
) -> Vec<Option<openlens_errors::Original>> {
    let root = state.data_dir.clone();
    let project = project.to_owned();
    let work: Vec<(Option<String>, Option<String>)> = groups
        .iter()
        .map(|g| (g.stack.clone(), g.last_release.clone()))
        .collect();
    tokio::task::spawn_blocking(move || {
        work.into_iter()
            .map(|(stack, release)| {
                openlens_errors::resolve(&root, &project, release.as_deref()?, stack.as_deref()?)
            })
            .collect()
    })
    .await
    .unwrap_or_else(|_| vec![None; groups.len()])
}

/// The project's latest valid feature map, if it has one; or why it cannot
/// be read.
pub(crate) async fn read_map(
    state: &AppState,
    project: &str,
) -> Result<Option<(openlens_featuremap::FeatureMap, i64)>, String> {
    let meta = state.meta.clone();
    let p = project.to_owned();
    let stored = tokio::task::spawn_blocking(move || meta.feature_map(&p))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    Ok(stored
        .and_then(|(version, yaml)| openlens_featuremap::parse(&yaml).map.map(|m| (m, version))))
}

/// [`read_map`], for what has no way to say that it could not be read: no
/// map then.
pub(crate) async fn load_map(
    state: &AppState,
    project: &str,
) -> Option<(openlens_featuremap::FeatureMap, i64)> {
    read_map(state, project).await.ok().flatten()
}

/// The stored versions of a project's map (the newest 50) with when each
/// was saved, and the releases of `environment` recorded with one, for the
/// numbers counted with the version in force (#283, D-070).
pub(crate) async fn map_history(
    state: &AppState,
    project: &str,
    environment: &str,
) -> openlens_engine::History {
    let meta = state.meta.clone();
    let (p, e) = (project.to_owned(), environment.to_owned());
    tokio::task::spawn_blocking(move || openlens_engine::History::load(&meta, &p, &e))
        .await
        .unwrap_or_default()
}

/// Keep the map versions a feature's releases were counted with for the
/// first time (D-070); a failure is logged, the page is already computed.
pub(crate) async fn record_release_maps(
    state: &AppState,
    project: &str,
    f: &openlens_engine::Filters,
    counted: &[openlens_engine::maphealth::FeatureRelease],
) {
    let rows = openlens_engine::inforce::to_record(f, counted);
    if rows.is_empty() {
        return;
    }
    let meta = state.meta.clone();
    let p = project.to_owned();
    let done = tokio::task::spawn_blocking(move || meta.record_release_maps(&p, &rows)).await;
    if let Ok(Err(err)) = done {
        tracing::warn!(project, %err, "release map versions not recorded");
    }
}

/// Run one alert pass now (tests and tools; the server runs it every
/// minute by itself).
#[doc(hidden)]
pub async fn alert_tick(state: &AppState, minute: u64) {
    alerts::tick(state, minute).await;
}

/// Send the weekly digest to `to` through the mail server at `url`, as the
/// background job does at `now` (tests).
#[doc(hidden)]
pub async fn digest_for_tests(
    state: &AppState,
    url: &str,
    to: &[String],
    now: chrono::DateTime<chrono::Utc>,
) {
    let mail = digest::Mail {
        url: url.to_owned(),
        to: to.to_vec(),
        from: to.first().cloned().unwrap_or_default(),
    };
    Box::pin(digest::send_week(state, &mail, now)).await;
}

/// Run the start-up step of #1143 now (tests): whether it is done.
#[doc(hidden)]
pub async fn stop_judged_alerts(state: &AppState) -> bool {
    alerts::stop_judged(state).await
}

/// Make `reach` say whether the server has a network (tests).
#[doc(hidden)]
pub fn network_for_tests(state: &mut AppState, reach: fn() -> bool) {
    state.caches = Arc::new(cache::Caches {
        network: network::Network::asking(reach),
        ..cache::Caches::default()
    });
}

/// Make `ask` answer the uptime checks (`(ok, status, ms, error)` for an
/// address), on a server that always has a network (tests).
#[doc(hidden)]
pub fn probe_for_tests(state: &mut AppState, ask: fn(&str) -> probes::Found) {
    state.caches = Arc::new(cache::Caches {
        probes: probes::Probes::asking(ask),
        network: network::Network::asking(|| true),
        ..cache::Caches::default()
    });
}

/// Run one feedback themes pass now (tests; the server runs it every 10
/// minutes by itself).
#[doc(hidden)]
pub async fn feedback_themes_now(state: &AppState) {
    feedback_themes::pass(state).await;
}

/// Read the follow-up questions' cohorts now (tests; the server does it
/// every 10 minutes by itself).
#[doc(hidden)]
pub async fn cohorts_now(state: &AppState) {
    cohorts::pass(state).await;
}

/// Stop the per-client rate-limit buckets from refilling, so a test sees
/// the burst run out whatever the machine's speed (#595).
#[doc(hidden)]
pub fn freeze_client_rate_limits(state: &AppState) {
    if let Ok(mut b) = state.caches.ip_buckets.lock() {
        b.freeze();
    }
}

/// A project's flags (tests and tools).
#[doc(hidden)]
pub async fn flags_for_tests(state: &AppState, project: &str) -> Vec<openlens_flags::Flag> {
    flags::read(state, project).await.unwrap_or_default()
}

/// A short stable id for a text (alert rule keys).
pub(crate) fn short_hash(s: &str) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(s.as_bytes()))[..12].to_owned()
}

#[cfg(test)]
mod jobs_tests;
