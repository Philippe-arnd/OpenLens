//! What users say (#718, D-116): `GET /api/projects/{id}/feedback`, the
//! engine's `feedback.list` as JSON with the texts (the bearer token is an
//! automation token); the Feedback page (#1126, D-182), the feature page
//! and the board's findings read the same command, the texts for
//! admins only; and the hourly pass that removes the texts older than 90
//! days from the files. `POST` on the same address records what someone
//! heard (`feedback.record`, #1130, D-183). The themes the model makes
//! are in [`crate::feedback_themes`] (#1127, D-184).

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use openlens_engine::commands::feedback::{List, ListInput, Record, RecordInput};
use openlens_engine::commands::{Caller, Command, Error};
use openlens_engine::feedback::FeedbackReport;
use serde::Deserialize;

use crate::web::html_page;
use crate::{AppState, auth};

pub(crate) fn routes() -> Router<AppState> {
    Router::new().route("/api/projects/{project}/feedback", get(api).post(record))
}

#[derive(Deserialize, Default)]
pub(crate) struct FeedbackQuery {
    /// One feature key.
    #[serde(default)]
    feature: Option<String>,
    /// Days of the period (1 to 90, default 30).
    #[serde(default)]
    days: Option<i64>,
    /// Environment (production when absent).
    #[serde(default)]
    env: Option<String>,
    /// Texts listed (1 to 200, default 20).
    #[serde(default)]
    limit: Option<usize>,
    /// One theme of the feature, by its id.
    #[serde(default)]
    theme: Option<String>,
    /// `next` of the answer before.
    #[serde(default)]
    cursor: Option<String>,
}

/// `GET /api/projects/{id}/feedback[?feature=][&days=][&env=][&limit=][&theme=][&cursor=]`
/// (bearer): `feedback.list`, texts included.
pub(crate) async fn api(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<FeedbackQuery>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let input = ListInput {
        project: id,
        feature: q.feature,
        days: q.days,
        environment: q.env,
        limit: q.limit,
        theme: q.theme,
        cursor: q.cursor,
    };
    let caller = Caller {
        detail: true,
        ..Caller::default()
    };
    match List::run(&state, &caller, input).await {
        Ok(d) => Json(d).into_response(),
        Err(Error::NotFound) => crate::apierr::json(StatusCode::NOT_FOUND, "unknown project"),
        Err(Error::Invalid(m)) => crate::apierr::json(StatusCode::BAD_REQUEST, m),
        Err(e) => crate::apierr::json(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

/// `POST /api/projects/{id}/feedback` (bearer, write): `feedback.record`,
/// what someone heard, recorded by the agent. The audit log names the
/// source and the feature, never the text.
pub(crate) async fn record(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(mut input): Json<RecordInput>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    input.project = id.clone();
    match Record::run(&state, &Caller::default(), input).await {
        Ok(r) => {
            let what = format!("{} {}", r.source, r.feature.as_deref().unwrap_or("-"));
            crate::privacy::audit(&state, &headers, Some(&id), "feedback.record", &what);
            Json(r).into_response()
        }
        Err(Error::NotFound) => crate::apierr::json(StatusCode::NOT_FOUND, "unknown project"),
        Err(Error::Invalid(m)) => crate::apierr::json(StatusCode::UNPROCESSABLE_ENTITY, m),
        Err(e) => crate::apierr::json(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

/// `GET /p/{id}/feedback[?env=][&days=][&feature=][&theme=][&cursor=]`: what
/// was written, by theme or by feature, then the latest texts (#1401); the
/// texts, the themes and their switch (#1127) when the request is an admin's.
/// With a `feature`, or one of its themes, only its texts.
pub(crate) async fn page(
    _: crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<FeedbackQuery>,
) -> Response {
    let Some(p) = openlens_engine::commands::Host::project(&state, &id).await else {
        return html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let older = q.cursor.is_some();
    let input = ListInput {
        project: p.id.clone(),
        feature: q.feature,
        days: q.days,
        environment: q.env,
        limit: q.limit,
        theme: q.theme,
        cursor: q.cursor,
    };
    let caller = crate::commands::caller(&state, &headers);
    // How people feel is a number of Home (#1317), over its period.
    let mut f = openlens_engine::Filters {
        tz: auth::tz_for(&state, &headers),
        ..openlens_engine::Filters::default()
    };
    if let Some(env) = &input.environment {
        f.environment.clone_from(env);
    }
    let map = crate::load_map(&state, &p.id).await;
    let (read, home, bar) = futures::join!(
        List::run(&state, &caller, input),
        crate::boards::aside_from_home(&state, &p.id, &f, map.as_ref().map(|(m, v)| (m, *v))),
        openlens_engine::filter_options(&state.query, &p.id, &f, map.as_ref().map(|(m, _)| m))
    );
    // Without the lists of the bar, what people wrote still shows.
    let mut bar = bar
        .inspect_err(|err| tracing::warn!(project = %p.id, %err, "filter lists not read"))
        .unwrap_or_default();
    crate::environments::offer(&state, &p.id, &mut bar, &f.environment).await;
    let names: Vec<(String, String)> = map
        .map(|(m, _)| m.features.into_iter().map(|f| (f.key, f.name)).collect())
        .unwrap_or_default();
    let read = read.map_err(|e| e.to_string());
    // The themes' switch, for admins (#1127).
    let themes = caller
        .detail
        .then(|| crate::feedback_themes::status(&state, &p.id));
    let view = openlens_ui::FeedbackView {
        report: read.as_ref().map_err(String::as_str),
        names: &names,
        themes: themes.as_ref(),
        home: &home,
        older,
    };
    html_page(
        StatusCode::OK,
        openlens_ui::feedback_page(&info, &bar, &f, &view),
    )
}

/// One feature's feedback of the last 30 days in `env`, for its page: the
/// texts when the request is an admin's. None when it cannot be read.
pub(crate) async fn of_feature(
    state: &AppState,
    headers: &HeaderMap,
    project: &str,
    feature: &str,
    env: &str,
) -> Option<FeedbackReport> {
    let input = ListInput {
        project: project.to_owned(),
        feature: Some(feature.to_owned()),
        environment: Some(env.to_owned()),
        ..ListInput::default()
    };
    List::run(state, &crate::commands::caller(state, headers), input)
        .await
        .ok()
}

/// Feedbacks of the last 7 days per feature key in `f`'s environment, for
/// the board's findings; empty when there is none or it cannot be
/// read (counts only, never a text).
pub(crate) async fn week(
    state: &AppState,
    project: &str,
    f: &openlens_engine::Filters,
) -> Vec<(String, i64)> {
    let f = openlens_engine::Filters {
        role: None,
        release: None,
        window: openlens_engine::Window::Fixed,
        ..f.clone()
    };
    openlens_engine::feedback::feedback_week(&state.query, project, &f)
        .await
        .unwrap_or_default()
}

/// Remove the texts of feedbacks older than 90 days (the caller holds the
/// maintenance lock).
pub(crate) fn trim(state: &AppState, project: &str, now: chrono::DateTime<chrono::Utc>) {
    match openlens_storage::trim_feedback(&state.data_dir, project, now) {
        Ok(0) => {}
        Ok(n) => {
            state.boards.closed().project_changed(project);
            tracing::info!(project, feedback = n, "removed old feedback texts");
        }
        Err(err) => tracing::warn!(project, %err, "feedback trimming failed"),
    }
}
