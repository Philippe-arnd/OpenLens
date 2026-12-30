//! HTTP server: capture and flag endpoints, query API, health checks and the
//! dashboard.
//!
//! Layer: L5 (see `docs/architecture.md`).

mod access;
mod accounts;
mod agent_visitors;
mod alert_channels;
mod alert_routing;
mod alert_rule_form;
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
mod audit_log;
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
mod churn_daily;
pub mod closed_days;
mod cohorts;
mod cold;
mod commands;
mod comments;
mod compaction;
mod connect_app;
mod cookieless;
mod csrf;
mod delivery;
mod digest;
mod documents;
mod environments;
mod errpages;
mod explore;
mod feature_first;
mod features;
mod features_list;
mod feedback;
mod feedback_themes;
mod findings;
mod flags;
mod flush;
mod for_tests;
mod goals;
mod handbook;
mod hooks;
mod icon;
pub mod identity;
mod imports;
mod jobs;
mod learnings;
mod llm;
mod llm_presets;
mod log_path;
mod maintainers;
mod maintenance;
mod manage;
mod maps;
pub mod mcp_http;
mod metrics;
mod network;
mod next_action_page;
mod next_actions;
mod next_history;
mod oidc;
mod openapi;
mod orders;
mod otlp;
mod password;
mod people_api;
mod population;
mod portfolio;
mod privacy;
mod probes;
mod proxies;
mod public_url;
mod purge;
pub use purge::sweep_deleted_projects;
mod instance_status_page;
mod releases;
mod replay;
mod replay_reading;
mod rollup_pass;
mod rollup_write;
mod rounds;
mod routes_api;
mod rule_drafts;
mod s3;
mod s3_asked;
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

impl AppState {
    /// This state, for work that no page waits for: its queries always leave
    /// a slot to the pages (D-310).
    pub(crate) fn behind_pages(&self) -> Self {
        Self {
            query: self.query.behind_pages(),
            ..self.clone()
        }
    }
}

/// How the server reads the free space of its data volume.
pub type DiskSpace = fn(&std::path::Path) -> Option<(u64, u64)>;

pub use capture::disk_space;
pub use flush::flush_now;
pub(crate) use flush::{flush, flush_for};
pub use for_tests::{
    alert_email_for_tests, alert_tick, cohorts_now, digest_for_tests, feedback_themes_now,
    flags_for_tests, freeze_client_rate_limits, login_email_for_tests, network_for_tests,
    probe_for_tests, read_replays_now, stop_judged_alerts,
};
pub use jobs::background;
pub(crate) use maps::{load_map, map_history, map_release, read_map, record_release_maps};
pub use public_url::fixed_public_url;
pub(crate) use public_url::{public_url, trusted_headers_layer};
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
    openlens_ui::set_projects_source(web::current_projects);
    openlens_ui::set_waiting_source(web::current_waiting);
    openlens_ui::set_payment_source(web::current_payment);
    openlens_ui::set_latest_release_source(web::current_latest_release);
    openlens_ui::set_signed_source(web::current_signed);
    openlens_ui::set_name_source(web::current_name);
    openlens_ui::set_icon_source(icon::current_has_icon);
    openlens_ui::set_population_source(population::current_words);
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
        .merge(s3_asked::routes())
        .merge(portfolio::routes())
        .merge(setup::routes())
        .merge(approvals::routes())
        .merge(documents::routes())
        .merge(mcp_http::routes())
        .merge(feedback::routes())
        .merge(findings::routes())
        .merge(accounts::routes())
        .merge(people_api::routes())
        .merge(subscriptions::routes())
        // What the framework refuses under /api answers JSON too (#1188),
        // before it is compressed.
        .layer(axum::middleware::from_fn(errpages::refusals))
        // Whom the numbers of people stand for, inside the compression too
        // (D-322).
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            population::layer,
        ))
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

/// A short stable id for a text (alert rule keys).
pub(crate) fn short_hash(s: &str) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(s.as_bytes()))[..12].to_owned()
}

#[cfg(test)]
mod jobs_tests;
