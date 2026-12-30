//! What an admin asks of the S3 destination (#1227, D-307, D-308): see what
//! it holds that no project here reads and have it deleted, and bring back
//! the days that are there only. The server side of the engine's
//! `storage.*`, its API and its forms. The work runs in the background, one
//! thing at a time: a bucket can take longer than a request may.

use std::panic::AssertUnwindSafe;
use std::sync::{MutexGuard, PoisonError};

use axum::extract::{Form, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use openlens_engine::commands::storage::{
    BringBack, ColdDays, DeleteLeftovers, DeleteLeftoversInput, Get, Holdings, Leftover, NoInput,
};
use openlens_engine::commands::{Caller, Command, Error, NO_S3};

use crate::AppState;
use crate::cold::{self, leftovers};
use crate::s3::Config;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/storage", get(api_get))
        .route("/api/storage/leftovers/{project}", delete(api_delete))
        .route("/api/storage/bring-back", post(api_bring_back))
        .route("/settings/storage/leftovers/{project}", post(page_delete))
        .route("/settings/storage/bring-back", post(page_bring_back))
}

/// The action under way, or why the last one stopped before its end.
#[derive(Debug, Clone, Default)]
pub(crate) struct Asked {
    pub(crate) running: Option<String>,
    pub(crate) error: Option<String>,
}

fn lock(state: &AppState) -> MutexGuard<'_, Asked> {
    let asked = state.caches.s3_asked.lock();
    asked.unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn asked(state: &AppState) -> Asked {
    lock(state).clone()
}

/// Start `work` in the background, unless something is under way.
fn start(
    state: &AppState,
    what: String,
    work: impl FnOnce(&AppState) -> Result<(), String> + Send + 'static,
) -> Result<(), Error> {
    {
        let mut now = lock(state);
        if let Some(what) = &now.running {
            return Err(Error::Invalid(format!("wait until this is over: {what}")));
        }
        *now = Asked {
            running: Some(what),
            error: None,
        };
    }
    let st = state.clone();
    drop(tokio::task::spawn_blocking(move || {
        // It says that it is over on every path, a crash too.
        let done = std::panic::catch_unwind(AssertUnwindSafe(|| work(&st)))
            .unwrap_or_else(|_| Err("it crashed; the server's log says where".to_owned()));
        if let Err(err) = &done {
            tracing::warn!(%err, "S3: what an admin asked for stopped before its end");
        }
        *lock(&st) = Asked {
            running: None,
            error: done.err(),
        };
    }));
    Ok(())
}

/// Run `work`, which waits for S3, off the async workers.
async fn blocking<T: Send + 'static>(
    state: &AppState,
    work: impl FnOnce(&AppState) -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    let st = state.clone();
    let done = tokio::task::spawn_blocking(move || work(&st)).await;
    done.map_err(|e| Error::Unavailable(e.to_string()))?
}

fn destination(state: &AppState) -> Result<Config, Error> {
    let set = crate::s3::configured(&state.meta, &state.data_dir);
    set.map(|(cfg, _)| cfg)
        .ok_or_else(|| Error::Invalid(NO_S3.to_owned()))
}

/// Room on the disk for `need` bytes twice over: each day is there as it
/// came and as it was joined. Nothing is fetched otherwise (review of
/// v0.3.0).
pub(crate) fn room(state: &AppState, need: u64) -> Result<(), String> {
    match (state.disk_space)(&state.data_dir) {
        Some((free, _)) if free < need.saturating_mul(2) => Err(format!(
            "{} on S3 need twice that on this disk, which has {} free",
            openlens_engine::capacity::bytes_text(need),
            openlens_engine::capacity::bytes_text(free),
        )),
        _ => Ok(()),
    }
}

/// `storage.get`.
pub(crate) async fn holdings(state: &AppState) -> Result<Holdings, Error> {
    blocking(state, |st| {
        let cfg = destination(st)?;
        let leftovers =
            leftovers::list(&cfg, &st.data_dir, &st.meta).map_err(Error::Unavailable)?;
        let now = asked(st);
        Ok(Holdings {
            cold_tier: cold::enabled(&st.meta),
            cold_days: cold::cold_days(&st.data_dir).len(),
            leftovers,
            running: now.running,
            error: now.error,
        })
    })
    .await
}

/// `storage.delete_leftovers`.
pub(crate) async fn delete_leftovers(state: &AppState, project: &str) -> Result<Leftover, Error> {
    let project = project.to_owned();
    blocking(state, move |st| {
        let nothing = || {
            Error::Invalid("S3 holds nothing under this id that no project here reads".to_owned())
        };
        if !openlens_storage::valid_project(&project) {
            return Err(nothing());
        }
        let cfg = destination(st)?;
        let found = leftovers::of(&cfg, &st.data_dir, &st.meta, &project)
            .map_err(Error::Unavailable)?
            .ok_or_else(nothing)?;
        let what = format!("deleting what S3 holds under {project} and no project here reads");
        start(st, what, move |st| {
            let objects = leftovers::delete(&cfg, &st.data_dir, &st.meta, &project)?;
            tracing::info!(%project, objects, "deleted what no project here reads on S3");
            Ok(())
        })?;
        Ok(found)
    })
    .await
}

/// `storage.bring_back`.
pub(crate) async fn bring_back(state: &AppState) -> Result<ColdDays, Error> {
    blocking(state, |st| {
        if cold::enabled(&st.meta) {
            return Err(Error::Invalid(
                "turn the cold tier off first: it would send these days to S3 again".to_owned(),
            ));
        }
        let cfg = destination(st)?;
        let (days, bytes) =
            cold::cold_size(&cfg, &st.data_dir, &st.meta, None).map_err(Error::Unavailable)?;
        if days == 0 {
            return Err(Error::Invalid("no day of events is on S3 only".to_owned()));
        }
        room(st, bytes).map_err(Error::Invalid)?;
        let what = format!("bringing {days} days of events back from S3");
        start(st, what, move |st| {
            let stop = || {
                if cold::enabled(&st.meta) {
                    return Some("the cold tier was turned on again".to_owned());
                }
                crate::capture::disk_full(st).map(|_| "the disk is almost full".to_owned())
            };
            let back = cold::restore_all(&cfg, &st.data_dir, &st.meta, stop);
            // Days that a page could not read are on the disk (#516).
            st.boards.closed().all_changed();
            let days = back?;
            tracing::info!(days, "brought back from S3");
            Ok(())
        })?;
        Ok(ColdDays { days, bytes })
    })
    .await
}

fn answer<T: serde::Serialize>(ok: StatusCode, r: Result<T, Error>) -> Response {
    let (status, why) = match r {
        Ok(v) => return (ok, Json(v)).into_response(),
        Err(Error::NotFound) => (StatusCode::NOT_FOUND, Error::NotFound.to_string()),
        Err(Error::Invalid(m)) => (StatusCode::UNPROCESSABLE_ENTITY, m),
        Err(Error::Unavailable(m)) => (StatusCode::SERVICE_UNAVAILABLE, m),
        Err(Error::Storage(m)) => (StatusCode::INTERNAL_SERVER_ERROR, m),
    };
    crate::apierr::json(status, why)
}

/// `GET /api/storage` (admin): `storage.get`.
async fn api_get(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = crate::api::guard(&state, &headers) {
        return r;
    }
    let r = Get::run(&state, &Caller::default(), NoInput {}).await;
    answer(StatusCode::OK, r)
}

/// `storage.delete_leftovers` for a request, with its line in the audit log.
async fn delete_for(
    state: &AppState,
    headers: &HeaderMap,
    project: String,
) -> Result<Leftover, Error> {
    let input = DeleteLeftoversInput { project };
    let found = DeleteLeftovers::run(state, &Caller::default(), input).await?;
    let detail = format!("{}: {} files", found.project, found.objects);
    crate::privacy::audit(state, headers, None, "storage.delete_leftovers", &detail);
    Ok(found)
}

/// `storage.bring_back` for a request, with its line in the audit log.
async fn bring_back_for(state: &AppState, headers: &HeaderMap) -> Result<ColdDays, Error> {
    let back = BringBack::run(state, &Caller::default(), NoInput {}).await?;
    let detail = format!("{} days", back.days);
    crate::privacy::audit(state, headers, None, "storage.bring_back", &detail);
    Ok(back)
}

/// `DELETE /api/storage/leftovers/{project}` (admin):
/// `storage.delete_leftovers`.
async fn api_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
) -> Response {
    if let Some(r) = crate::api::guard(&state, &headers) {
        return r;
    }
    let r = delete_for(&state, &headers, project).await;
    answer(StatusCode::ACCEPTED, r)
}

/// `POST /api/storage/bring-back` (admin): `storage.bring_back`.
async fn api_bring_back(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = crate::api::guard(&state, &headers) {
        return r;
    }
    let r = bring_back_for(&state, &headers).await;
    answer(StatusCode::ACCEPTED, r)
}

/// `POST /settings/storage/leftovers/{project}`, once `delete` is typed in
/// its dialog.
async fn page_delete(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
    Form(f): Form<crate::explore::TypedConfirm>,
) -> Response {
    if let Some(no) = f.refused(openlens_ui::Confirm::Delete, "delete these files") {
        return no;
    }
    let done = delete_for(&state, &headers, project).await;
    let done = done.map(|l| format!("Deleting {} files on S3, in the background.", l.objects));
    crate::storage::after(&state, &headers, done.map_err(|e| e.to_string())).await
}

/// `POST /settings/storage/bring-back`.
async fn page_bring_back(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let done = bring_back_for(&state, &headers).await;
    let done = done.map(|c| format!("Bringing {} days back from S3, in the background.", c.days));
    crate::storage::after(&state, &headers, done.map_err(|e| e.to_string())).await
}

#[cfg(test)]
mod tests;
