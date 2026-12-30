//! The changes that Ask proposed: applied by an admin's click, once.

use std::time::Duration;

use axum::extract::{Form, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use openlens_engine::commands::flags as flags_cmd;
use openlens_engine::commands::{Caller, Command};

use super::{change_history, project, view};
use crate::AppState;
use crate::auth;
use crate::web::html_page;

#[derive(Deserialize)]
pub(crate) struct ConfirmForm {
    token: String,
}

/// Apply a proposed change (admins; single use, same project and person).
async fn apply(state: &AppState, project: &str, user: &str, token: &str) -> Result<String, String> {
    let pending = state
        .caches
        .ask_pending
        .remove(&token.to_owned())
        .ok_or("This change expired or was already applied.")?;
    if pending.project != project
        || pending.user != user
        || pending.at.elapsed() > Duration::from_secs(1800)
    {
        return Err("This change was proposed to someone else, or expired.".into());
    }
    let p = project_blocking(state, project).ok_or("No such project.")?;
    let a = &pending.action;
    match a["kind"].as_str() {
        Some("goal") => {
            let g = crate::goals::set_confirmed(
                state,
                &p,
                a["kpi"].as_str().unwrap_or(""),
                a["target"].as_f64().unwrap_or(-1.0),
                a["deadline"].as_str().unwrap_or(""),
            )
            .await?;
            Ok(format!("Goal set on {}.", g.kpi))
        }
        Some("flag") => {
            let key = a["key"].as_str().unwrap_or("");
            let input = flags_cmd::UpdateInput {
                project: project.to_owned(),
                key: key.to_owned(),
                enabled: a["enabled"].as_bool(),
                rollout: a["rollout"].as_u64().and_then(|r| u8::try_from(r).ok()),
                seen: a["seen"].as_str().map(str::to_owned),
                ..Default::default()
            };
            flags_cmd::Update::run(state, &Caller::default(), input)
                .await
                .map_err(|e| e.to_string())?;
            Ok(format!("Flag {key} updated."))
        }
        _ => Err("Unknown change.".into()),
    }
}

fn project_blocking(state: &AppState, id: &str) -> Option<openlens_meta::Project> {
    state.meta.project(id).ok().flatten()
}

/// `POST /p/{id}/ask/confirm` (admins).
pub(crate) async fn confirm(
    crate::access::Signed(v): crate::access::Signed,
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<ConfirmForm>,
) -> Response {
    if !v.admin {
        return html_page(
            StatusCode::FORBIDDEN,
            openlens_ui::message("Refused", "Only admins apply changes."),
        );
    }
    let Some(p) = project(&state, &id).await else {
        return html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let res = apply(&state, &p.id, &v.id, &f.token).await;
    let noted = change_history(&state, &p.id, &v.id, |turns| {
        let (t, done) = turns
            .iter_mut()
            .rev()
            .find_map(|t| t.take_proposal(&f.token).map(|done| (t, done)))?;
        match &res {
            Ok(m) => t.answer.push_str(&format!("\n\n✓ Applied: {done}. {m}")),
            Err(e) => t.answer.push_str(&format!("\n\n✗ Not applied: {e}")),
        }
        Some(done)
    })
    .unwrap_or_else(|err| {
        tracing::warn!(project = %p.id, %err, "a proposal's outcome is not in its conversation");
        None
    });
    if let Ok(m) = &res {
        // Applied, whether the conversation says it or not.
        let done = noted.as_deref().unwrap_or(m);
        crate::privacy::audit(&state, &headers, Some(&p.id), "ask.apply", done);
    }
    match res {
        Ok(_) => Redirect::to(&format!("/p/{}/ask#last", p.id)).into_response(),
        Err(e) => {
            let tz = auth::tz_for(&state, &headers);
            view(&state, &p, &v, &tz, None, Some(e))
        }
    }
}
