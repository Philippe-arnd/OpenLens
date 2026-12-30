//! JSON API for agents, the CLI and the MCP server. Every route needs the
//! admin bearer token.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use openlens_engine::Filters;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{AppState, auth};

mod actions;
mod board;
mod digest_email;
mod evidence;
mod feature_map;
mod feature_trend;
pub(crate) mod limits;
mod lists;
mod mood;
mod pages;
mod projects;
mod reads;
pub(crate) mod signals;
mod tokens;
mod transfer;
mod uptime;
mod users;
pub(crate) use feature_map::save_churn_window;
use feature_map::*;
pub(crate) use projects::erase_collected;
use projects::*;
use reads::*;
use tokens::*;
pub(crate) use transfer::*;
use users::*;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/projects", get(list_projects).post(create_project))
        .route(
            "/api/projects/{project}",
            axum::routing::delete(delete_project).patch(update_project),
        )
        .route(
            "/api/projects/{project}/data",
            axum::routing::delete(erase_data),
        )
        .route("/api/projects/{project}/sql", post(sql))
        .route(
            "/api/projects/{project}/environments",
            get(crate::environments::api_list).post(crate::environments::api_relabel),
        )
        .route(
            "/api/projects/{project}/environments/allow",
            post(crate::allowlist::api_allow),
        )
        .route(
            "/api/projects/{project}/board/estimate",
            get(crate::board_query::api_estimate),
        )
        .route("/api/projects/{project}/errors", get(errors))
        .route("/api/projects/{project}/breakdown", get(breakdown))
        .route("/api/projects/{project}/people/{distinct_id}", get(person))
        .route(
            "/api/projects/{project}/sourcemaps/{release}/{bundle}",
            axum::routing::put(put_sourcemap).layer(axum::extract::DefaultBodyLimit::max(
                openlens_errors::MAX_MAP_BYTES,
            )),
        )
        .route(
            "/api/projects/{project}/feature-map",
            get(get_map).put(put_map),
        )
        .route(
            "/api/projects/{project}/feature-map/churn-window",
            axum::routing::put(put_churn_window),
        )
        .route(
            "/api/projects/{project}/feature-map/health",
            get(crate::features::api_health),
        )
        .route(
            "/api/projects/{project}/feature-map/relations",
            get(crate::features::api_relations),
        )
        .route(
            "/api/projects/{project}/feature-map/overview",
            get(crate::features::api_overview),
        )
        .route(
            "/api/projects/{project}/feature-map/suggestions",
            get(crate::features::api_suggestions),
        )
        .route(
            "/api/projects/{project}/feature-map/versions",
            get(crate::features::api_versions),
        )
        .route(
            "/api/projects/{project}/feature-map/features/{key}",
            get(crate::features::api_feature),
        )
        .route(
            "/api/projects/{project}/tickets",
            get(crate::tickets::api_list).post(crate::tickets::api_record),
        )
        .route(
            "/api/projects/{project}/tickets/draft",
            get(crate::tickets::api_draft),
        )
        .route(
            "/api/projects/{project}/tickets/{ticket}/measure",
            get(crate::tickets::api_measure),
        )
        // Next actions (#715, D-114).
        .route(
            "/api/projects/{project}/next-actions",
            get(crate::next_actions::api_list),
        )
        .route(
            "/api/projects/{project}/next-actions/history",
            get(crate::next_actions::api_history),
        )
        .route(
            "/api/projects/{project}/next-actions/{action}/curve",
            get(crate::next_actions::api_curve),
        )
        .route(
            "/api/projects/{project}/next-actions/{action}/propose",
            post(crate::next_actions::api_propose),
        )
        .route("/api/feature-map/validate", post(validate_map))
        .route(
            "/api/projects/{project}/import",
            post(import).layer(axum::extract::DefaultBodyLimit::max(IMPORT_MAX)),
        )
        .route("/api/projects/{project}/export", get(export))
        .route(
            "/api/projects/{project}/replays/{session}/comments",
            get(crate::comments::api_list).post(crate::comments::api_add),
        )
        .route(
            "/api/projects/{project}/flows",
            get(crate::explore::api_flows),
        )
        .route(
            "/api/projects/{project}/status",
            get(crate::slo::api_status),
        )
        .route(
            "/api/projects/{project}/vitals",
            get(crate::explore::api_vitals),
        )
        .route(
            "/api/projects/{project}/churn",
            get(crate::explore::api_churn),
        )
        .route(
            "/api/projects/{project}/goals",
            get(crate::goals::api).post(crate::goals::api_set),
        )
        .route(
            "/api/projects/{project}/people/{who}/forget",
            axum::routing::delete(crate::privacy::api_forget),
        )
        .route("/api/audit", get(crate::audit_log::api))
        .route("/api/tokens", get(list_tokens).post(create_token))
        .route("/api/tokens/{id}", axum::routing::delete(revoke_token))
        .route("/api/tokens/{id}/owner", axum::routing::put(assign_token))
        .route(
            "/api/projects/{project}/timeline",
            get(crate::timeline::api_list).post(crate::timeline::api_add),
        )
        .route("/api/login-links", post(login_link))
        .route("/api/users", get(list_users))
        .route(
            "/api/users/{id}",
            axum::routing::delete(delete_user).patch(update_user),
        )
        .merge(actions::routes())
        .merge(lists::routes())
        .merge(board::routes())
        .merge(signals::routes())
        .merge(uptime::routes())
        .merge(evidence::routes())
        .merge(feature_trend::routes())
        .merge(pages::routes())
        .merge(mood::routes())
        .merge(digest_email::routes())
}

/// Largest import chunk, in bytes (the CLI sends ~5,000 lines per chunk).
const IMPORT_MAX: usize = 16 * 1024 * 1024;
/// Largest number of lines in one import chunk.
const IMPORT_MAX_LINES: usize = 20_000;

fn err(status: StatusCode, msg: &str) -> Response {
    crate::apierr::json(status, msg)
}

pub(crate) fn guard(state: &AppState, headers: &HeaderMap) -> Option<Response> {
    if auth::has_bearer(state, headers) {
        None
    } else {
        Some(err(StatusCode::UNAUTHORIZED, "admin bearer token required"))
    }
}

pub(crate) async fn known_project(
    state: &AppState,
    id: &str,
) -> Result<openlens_meta::Project, Box<Response>> {
    let meta = state.meta.clone();
    let id = id.to_owned();
    match tokio::task::spawn_blocking(move || meta.project(&id)).await {
        Ok(Ok(Some(p))) => Ok(p),
        Ok(Ok(None)) => Err(Box::new(err(StatusCode::NOT_FOUND, "unknown project"))),
        _ => Err(Box::new(err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "metadata store unavailable",
        ))),
    }
}

/// A valid IANA time zone name (`Europe/Paris`, `UTC`), or an error message.
pub(crate) fn check_timezone(tz: &str) -> Result<String, &'static str> {
    let tz = tz.trim();
    tz.parse::<chrono_tz::Tz>()
        .map(|_| tz.to_owned())
        .map_err(|_| "timezone must be an IANA name like Europe/Paris or America/New_York")
}

#[derive(Deserialize, Default)]
pub(crate) struct FilterQuery {
    pub(crate) env: Option<String>,
    pub(crate) role: Option<String>,
    pub(crate) release: Option<String>,
    pub(crate) event: Option<String>,
    /// `1` or `true`: include the team's own users.
    pub(crate) internal: Option<String>,
    /// Read times and days in this IANA zone instead (#215; the CLI's
    /// `--tz` / `OPENLENS_TZ`).
    pub(crate) tz: Option<String>,
}

impl FilterQuery {
    pub(crate) fn filters(&self, tz: &str) -> Filters {
        let some = |v: &Option<String>| {
            v.as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        Filters {
            environment: some(&self.env).unwrap_or_else(|| "production".into()),
            role: some(&self.role),
            release: some(&self.release),
            internal: matches!(self.internal.as_deref(), Some("1" | "true" | "on")),
            tz: some(&self.tz)
                .filter(|t| t.parse::<chrono_tz::Tz>().is_ok())
                .unwrap_or_else(|| tz.to_owned()),
            window: openlens_engine::Window::Fixed,
        }
    }
}

/// The filters and the period of the error groups, as the board's (D-373),
/// their origin (#624): `browser`, `server`, or every group, and their order,
/// which the API alone reads.
#[derive(Deserialize, Default)]
pub(crate) struct ErrorsQuery {
    #[serde(flatten)]
    pub(crate) board: crate::board_query::BoardQuery,
    pub(crate) origin: Option<String>,
    pub(crate) sort: Option<String>,
}

impl ErrorsQuery {
    pub(crate) fn origin(&self) -> openlens_engine::Origin {
        openlens_engine::Origin::parse(self.origin.as_deref())
    }
}
