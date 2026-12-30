//! Projects: list, create, change, delete.

use super::*;

pub(super) async fn list_projects(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    let meta = state.meta.clone();
    // A token limited to some projects lists only those (review of v0.3.0).
    let only = crate::scopes::limited_to(&state, &headers);
    match tokio::task::spawn_blocking(move || meta.projects()).await {
        Ok(Ok(ps)) => Json(json!({
            "projects": ps.iter().filter(|p| only.as_ref().is_none_or(|l| l.contains(&p.id))).map(|p| json!({"id": p.id, "name": p.name, "key": p.api_key})).collect::<Vec<_>>()
        }))
        .into_response(),
        _ => err(StatusCode::INTERNAL_SERVER_ERROR, "metadata store unavailable"),
    }
}

#[derive(Deserialize)]
pub(super) struct NewProject {
    name: String,
}

#[derive(Deserialize)]
pub(super) struct ProjectUpdate {
    /// Environment host rules (#410, D-034).
    #[serde(flatten)]
    rules: crate::environments::RuleChange,
}

/// `PATCH /api/projects/{id}` with the environment changes of
/// [`crate::environments::RuleChange`] (D-034). Projects have no time
/// zone (D-137): like any unknown field, `timezone` is ignored.
pub(super) async fn update_project(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
    Json(body): Json<ProjectUpdate>,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    if body.rules.is_empty() {
        return err(
            StatusCode::BAD_REQUEST,
            "nothing to change: send an environment change (environment_rule, environment_alias, hide_environment, environment_monitor, ...)",
        );
    }
    if let Err(r) = known_project(&state, &project).await {
        return *r;
    }
    let (st, id) = (state.clone(), project.clone());
    let changed = tokio::task::spawn_blocking(move || {
        crate::environments::change_and_relabel(&st, &id, &body.rules)
    })
    .await;
    let (rules, relabelled) = match changed {
        Ok(Ok(r)) => r,
        Ok(Err((status, msg))) => return err(status, &msg),
        Err(_) => return err(StatusCode::INTERNAL_SERVER_ERROR, "update failed"),
    };
    crate::privacy::audit(&state, &headers, Some(&project), "environments.set", "api");
    // A new rule re-labels its host's past events by default (#802).
    let relabel = match &relabelled {
        Some(Ok(r)) => {
            crate::environments::audit_relabel(&state, &headers, &project, r);
            json!(r)
        }
        Some(Err(msg)) => json!({ "error": msg }),
        None => Value::Null,
    };
    let mut v = crate::environments::as_json(&rules);
    v["id"] = json!(project);
    if !relabel.is_null() {
        v["relabel"] = relabel;
    }
    Json(v).into_response()
}

#[derive(Deserialize)]
pub(super) struct ConfirmQuery {
    confirm: Option<String>,
}

/// `DELETE /api/projects/{id}?confirm={id}`: delete a project and all its
/// data (events, replays, source maps, people, flags, surveys, feature
/// map). Irreversible, so the id must be repeated in `confirm`.
pub(super) async fn delete_project(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
    axum::extract::Query(q): axum::extract::Query<ConfirmQuery>,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    if q.confirm.as_deref() != Some(project.as_str()) {
        return err(
            StatusCode::BAD_REQUEST,
            "deleting a project removes all its data: repeat its id in ?confirm=<id>",
        );
    }
    let st = state.clone();
    let pid = project.clone();
    let res = tokio::task::spawn_blocking(move || crate::purge::purge_project(&st, &project)).await;
    match res {
        Ok(Ok(true)) => {
            crate::privacy::audit(&state, &headers, Some(&pid), "project.delete", "(api)");
            Json(json!({ "deleted": true })).into_response()
        }
        Ok(Ok(false)) => err(StatusCode::NOT_FOUND, "no such project"),
        Ok(Err(e)) => err(StatusCode::INTERNAL_SERVER_ERROR, &e),
        Err(_) => err(StatusCode::INTERNAL_SERVER_ERROR, "delete failed"),
    }
}

pub(super) async fn create_project(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<NewProject>,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    if body.name.trim().is_empty() || body.name.len() > 80 {
        return err(StatusCode::BAD_REQUEST, "name must be 1-80 characters");
    }
    let meta = state.meta.clone();
    let host = crate::public_url(&headers);
    // A project-limited token got here only as an App maintainer's (#844,
    // `scopes`): the new project joins its owner's and its own projects.
    let grant =
        crate::scopes::limited_to(&state, &headers).and(crate::scopes::token_id(&state, &headers));
    match tokio::task::spawn_blocking(move || {
        let p = meta.create_project(body.name.trim(), None)?;
        if let Some(t) = grant {
            meta.grant_new_project(&t, &p.id)?;
        }
        Ok::<_, openlens_meta::MetaError>(p)
    })
    .await
    {
        Ok(Ok(p)) => {
            // Credited to the token that created it (#668, #776).
            crate::privacy::audit(&state, &headers, Some(&p.id), "project.create", "(api)");
            let v = json!({
                "id": p.id, "name": p.name, "key": p.api_key,
                "snippet": format!(r#"<script src="{host}/c.js" data-key="{}" defer></script>"#, p.api_key),
                "guide": format!("{host}/agents.md"),
            });
            (StatusCode::CREATED, Json(v)).into_response()
        }
        Ok(Err(e)) => err(StatusCode::CONFLICT, &e.to_string()),
        Err(_) => err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "metadata store unavailable",
        ),
    }
}
