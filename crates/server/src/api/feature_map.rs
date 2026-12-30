//! The feature map: read, save, check.

use super::*;

pub(super) async fn get_map(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    let p = match known_project(&state, &project).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let meta = state.meta.clone();
    match tokio::task::spawn_blocking(move || meta.feature_map(&p.id)).await {
        Ok(Ok(Some((version, yaml)))) => {
            Json(json!({ "version": version, "yaml": yaml })).into_response()
        }
        Ok(Ok(None)) => err(
            StatusCode::NOT_FOUND,
            "no feature map yet: PUT one (see /agents.md)",
        ),
        _ => err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "metadata store unavailable",
        ),
    }
}

#[derive(Deserialize, Default)]
pub(super) struct PutMapQuery {
    /// Why this version (`features push --message`), #240.
    message: Option<String>,
}

/// `PUT /api/projects/{id}/feature-map[?message=…]` with the YAML as the
/// raw body. 422 with the issues when the map has errors; otherwise stored
/// (with who pushed it and why), and the warnings are returned so the
/// agent can improve it.
pub(super) async fn put_map(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
    axum::extract::Query(q): axum::extract::Query<PutMapQuery>,
    body: String,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    let p = match known_project(&state, &project).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let parsed = openlens_featuremap::parse(&body);
    if parsed.map.is_none() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({ "stored": false, "issues": parsed.issues })),
        )
            .into_response();
    }
    let mut issues = parsed.issues;
    if let Some(next) = &parsed.map {
        let prev = crate::load_map(&state, &p.id).await;
        issues.extend(crate::features::rename_warnings(
            prev.as_ref().map(|(m, _)| m),
            next,
        ));
    }
    let meta = state.meta.clone();
    let project_id = p.id.clone();
    let author = crate::privacy::actor(&state, &headers);
    let message = q.message.filter(|m| !m.trim().is_empty());
    match tokio::task::spawn_blocking(move || {
        meta.save_feature_map_by(&p.id, &body, Some(&author), message.as_deref())
    })
    .await
    {
        Ok(Ok(version)) => {
            crate::privacy::audit(
                &state,
                &headers,
                Some(&project_id),
                "feature_map.save",
                &format!("version {version} (api)"),
            );
            Json(json!({ "stored": true, "version": version, "issues": issues })).into_response()
        }
        _ => err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "metadata store unavailable",
        ),
    }
}

/// Validate a map without storing it (lint).
pub(super) async fn validate_map(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    let parsed = openlens_featuremap::parse(&body);
    Json(json!({ "valid": parsed.map.is_some(), "issues": parsed.issues })).into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ChurnWindowBody {
    days: u32,
    #[serde(default)]
    seen: Option<i64>,
}

/// `PUT /api/projects/{id}/feature-map/churn-window`:
/// `features.set_churn_window` (D-420).
pub(super) async fn put_churn_window(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
    Json(b): Json<ChurnWindowBody>,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    crate::alert_rules::answer(save_churn_window(&state, &headers, &project, b.days, b.seen).await)
}

/// Save it and note it in the audit log, for the API and for *Project
/// settings*.
pub(crate) async fn save_churn_window(
    state: &AppState,
    headers: &HeaderMap,
    project: &str,
    days: u32,
    seen: Option<i64>,
) -> Result<openlens_engine::commands::features::ChurnWindow, openlens_engine::commands::Error> {
    use openlens_engine::commands::{Command, features};
    let input = features::ChurnWindowInput {
        project: project.to_owned(),
        days,
        seen,
        by: crate::privacy::actor(state, headers),
    };
    let caller = crate::commands::caller(state, headers);
    let done = features::SetChurnWindow::run(state, &caller, input).await;
    if let Ok(w) = &done
        && w.changed
    {
        crate::privacy::audit(
            state,
            headers,
            Some(project),
            "feature_map.save",
            &format!("version {}: {}", w.version, w.said()),
        );
    }
    done
}
