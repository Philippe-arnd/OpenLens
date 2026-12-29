//! Privacy (#230): forget a person (right to erasure), export a person's
//! data (right of access), and the audit log of admin actions.

use std::collections::HashSet;
use std::hash::Hash;
use std::sync::{Mutex, MutexGuard};

use axum::Json;
use axum::extract::{Form, Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;

use crate::AppState;
use crate::auth;
use crate::cache::Bounded;
use crate::web::html_page;

/// Held while files are rewritten (compaction, erasure), so two rewrites
/// never race on the same day.
pub(crate) static MAINTENANCE: Mutex<()> = Mutex::new(());

/// Who did it, for the audit log: `owner`, the user's email, the admin
/// token, or a scoped API token by label and id (#668).
pub(crate) fn actor(state: &AppState, headers: &HeaderMap) -> String {
    let admin = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .is_some_and(|t| crate::admin_token_matches(state, t.trim()));
    if admin {
        return "api (admin token)".into();
    }
    // Only an id the scopes layer set and signed for this request, never
    // one the client sent: the layer strips the header from every request.
    if let Some(id) = crate::scopes::token_id(state, headers) {
        let label = state
            .meta
            .api_tokens()
            .ok()
            .and_then(|all| all.into_iter().find(|t| t.id == id))
            .map(|t| t.label);
        // Its owner (#807), as the audit names people: their email.
        let owner = crate::scopes::token_owner(state, headers).map(|o| {
            if o == auth::OWNER {
                o
            } else {
                state.meta.user(&o).ok().flatten().map_or(o, |u| u.email)
            }
        });
        let of = owner.map(|o| format!(" of {o}")).unwrap_or_default();
        return match label {
            Some(label) => format!("api token \"{label}\" ({id}){of}"),
            None => format!("api token ({id}){of}"),
        };
    }
    if auth::has_bearer(state, headers) {
        return "api (scoped token)".into();
    }
    match auth::session_id(state, headers) {
        Some(id) if id == auth::OWNER => "owner".into(),
        Some(id) => state.meta.user(&id).ok().flatten().map_or(id, |u| u.email),
        None => "unknown".into(),
    }
}

/// Record an admin action (best effort: a failed write is logged).
pub(crate) fn audit(
    state: &AppState,
    headers: &HeaderMap,
    project: Option<&str>,
    action: &str,
    detail: &str,
) {
    if let Err(e) = state
        .meta
        .audit(&actor(state, headers), project, action, detail)
    {
        tracing::warn!(%e, action, "audit entry not written");
    }
}

/// Record an action done by a known user id (no request at hand).
pub(crate) fn audit_as(
    state: &AppState,
    user: &str,
    project: Option<&str>,
    action: &str,
    detail: &str,
) {
    let who = if user == auth::OWNER {
        "owner".to_owned()
    } else {
        state
            .meta
            .user(user)
            .ok()
            .flatten()
            .map_or_else(|| user.to_owned(), |u| u.email)
    };
    if let Err(e) = state.meta.audit(&who, project, action, detail) {
        tracing::warn!(%e, action, "audit entry not written");
    }
}

/// Forget a person and every anonymous id linked to them (blocking):
/// tombstones, person rows, events rewritten out of the files, replays
/// deleted. Returns (ids forgotten, events removed, recordings removed).
pub(crate) fn forget_blocking(
    state: &AppState,
    project: &str,
    who: &str,
    linked: Vec<String>,
) -> Result<(usize, usize, usize), String> {
    let mut ids: HashSet<String> = linked.into_iter().collect();
    ids.insert(who.to_owned());
    let list: Vec<String> = ids.iter().cloned().collect();
    state
        .meta
        .forget(project, &list)
        .map_err(|e| e.to_string())?;
    let _guard = MAINTENANCE
        .lock()
        .map_err(|_| "maintenance lock poisoned")?;
    crate::flush_for(state, project)?;
    let done = erase_files(state, project, &ids);
    // Also when it stopped half-way: a part of their events is gone, and
    // what was computed before still counts them.
    erased(state, project);
    crate::feedback_themes::forgotten(state, project);
    // Out of every follow-up question's cohort at once (#1131).
    crate::cohorts::forgotten(state, project, &ids);
    let (events, replays) = done?;
    Ok((ids.len(), events, replays))
}

/// The events and the recordings of `ids` removed from the files: how many
/// of each. The caller holds the maintenance lock.
fn erase_files(
    state: &AppState,
    project: &str,
    ids: &HashSet<String>,
) -> Result<(usize, usize), String> {
    // With everyone forgotten before: the links of their anonymous ids go
    // with the first try, so when it stops half-way the next one only finds
    // them here.
    let mut all = ids.clone();
    all.extend(
        state
            .meta
            .forgotten_since(project, 0)
            .map_err(|e| e.to_string())?,
    );
    let events =
        openlens_storage::erase(&state.data_dir, project, &all).map_err(|e| e.to_string())?;
    let replays =
        openlens_replay::erase(&state.data_dir, project, &all).map_err(|e| e.to_string())?;
    Ok((events, replays))
}

/// Events of `project` were erased, or moved to another environment, or its
/// people are counted another way from now on (D-322): nothing computed
/// before now is shown again (D-264, D-266).
pub(crate) fn erased(state: &AppState, project: &str) {
    // In this order: a board that starts once the project is marked finds no
    // number from before, and nor does what is made of that board ([`keep`]).
    state.boards.closed().project_changed(project);
    state.query.kept().forget(project);
    state.boards.forget(project);
    let c = &state.caches;
    c.board_jobs.forget(project);
    c.ask_briefs.remove(&project.to_owned());
    c.ask_last_sent.remove(&project.to_owned());
    // Kept per link and per map: every project's go.
    c.share_pages.clear();
    c.handbook.clear();
}

/// Keep `value` in `cache`, unless events of `project` were erased since its
/// data were at `generation`, before `value` was computed.
pub(crate) fn keep<K: Eq + Hash + Clone, V>(
    state: &AppState,
    project: &str,
    generation: u64,
    cache: &Bounded<K, V>,
    key: K,
    value: V,
) {
    cache.insert(key.clone(), value);
    // Looked at last: an erasure that comes later empties the cache itself.
    if state.boards.erased_since(project, generation) {
        cache.remove(&key);
    }
}

/// The anonymous ids that were linked to a person by `$identify`. An error
/// when they could not all be read: neither an erasure nor an export goes on
/// without some of them.
async fn linked_ids(state: &AppState, project: &str, who: &str) -> Result<Vec<String>, String> {
    // Those recorded at ingestion (#450), even if their `$identify` is no
    // longer in the files.
    let (meta, p, w) = (state.meta.clone(), project.to_owned(), who.to_owned());
    let mut ids = tokio::task::spawn_blocking(move || meta.aliases_of(&p, &w))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    // An id that no query can take was never read by one either: what
    // ingestion recorded is all there is.
    if openlens_sqlgen::checked(who).is_ok() {
        let stored = openlens_engine::reads::linked_anonymous_ids(&state.query, project, who)
            .await
            .map_err(|e| e.to_string())?;
        for a in stored {
            if !ids.contains(&a) {
                ids.push(a);
            }
        }
    }
    Ok(ids)
}

/// When [`linked_ids`] failed before an erasure: what `who` sends from now on
/// is dropped, and the text says what is left to do. Nothing is erased: the
/// events of `who` may be all that says which anonymous ids are theirs, and
/// the next try has to find them.
fn not_erased_yet(
    state: &AppState,
    headers: &HeaderMap,
    project: &str,
    who: &str,
    err: &str,
) -> String {
    tracing::warn!(%err, "erasure: the linked ids could not be read");
    if let Err(err) = state.meta.mark_forgotten(project, who) {
        tracing::warn!(%err, "erasure: the id could not be marked as forgotten");
        return "the anonymous ids linked to this person could not be read, so nothing was erased; try again"
            .to_owned();
    }
    audit(
        state,
        headers,
        Some(project),
        "person.forget",
        "nothing erased yet, new events are dropped",
    );
    "the anonymous ids linked to this person could not be read, so nothing is erased yet; what this id sends from now on is dropped; run the erasure again to finish it"
        .to_owned()
}

/// Forget `who`, for [`forget`] and [`api_forget`]: the ids forgotten, the
/// events and the recordings removed, or the status and the text that say
/// what was not done.
async fn forget_person(
    state: &AppState,
    headers: &HeaderMap,
    project: &str,
    who: &str,
) -> Result<(usize, usize, usize), (StatusCode, String)> {
    let linked = linked_ids(state, project, who).await.map_err(|err| {
        let text = not_erased_yet(state, headers, project, who, &err);
        (StatusCode::SERVICE_UNAVAILABLE, text)
    })?;
    let (st, p, w) = (state.clone(), project.to_owned(), who.to_owned());
    let (ids, events, replays) =
        tokio::task::spawn_blocking(move || forget_blocking(&st, &p, &w, linked))
            .await
            .map_err(|_| "the erasure stopped before its end; run it again".to_owned())
            .and_then(|done| done)
            .map_err(|why| (StatusCode::INTERNAL_SERVER_ERROR, why))?;
    audit(
        state,
        headers,
        Some(project),
        "person.forget",
        &format!("{ids} ids, {events} events, {replays} recordings"),
    );
    Ok((ids, events, replays))
}

#[derive(Deserialize, Default)]
pub(crate) struct ConfirmForm {
    #[serde(default)]
    confirm: String,
}

/// `POST /p/{id}/people/{who}/forget` (admins; the id typed again).
pub(crate) async fn forget(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project, who)): Path<(String, String)>,
    Form(f): Form<ConfirmForm>,
) -> Response {
    if f.confirm.trim() != who {
        return html_page(
            StatusCode::BAD_REQUEST,
            openlens_ui::message(
                "Not forgotten",
                "Type the person's id exactly to forget them.",
            ),
        );
    }
    match forget_person(&state, &headers, &project, &who).await {
        Ok((ids, events, replays)) => html_page(
            StatusCode::OK,
            openlens_ui::message(
                "Forgotten",
                &format!(
                    "Removed {events} events and {replays} recordings ({ids} ids, the person and the anonymous ids linked to them). New events from them are dropped."
                ),
            ),
        ),
        Err((status, why)) => html_page(status, openlens_ui::message("Not done", &why)),
    }
}

/// `DELETE /api/projects/{id}/people/{who}` (bearer): the same.
pub(crate) async fn api_forget(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project, who)): Path<(String, String)>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    match forget_person(&state, &headers, &project, &who).await {
        Ok((ids, events, replays)) => Json(
            json!({ "forgotten": ids, "events_removed": events, "recordings_removed": replays }),
        )
        .into_response(),
        Err((status, why)) => crate::apierr::json(status, why),
    }
}

/// Bring the cold days of `project` back to the disk for an export, which
/// covers everything kept about the person (#326). They return to S3 at the
/// next pass, which waits for the guard returned. Blocking.
fn bring_back(
    state: &AppState,
    project: &str,
) -> Result<Option<MutexGuard<'static, ()>>, &'static str> {
    let root = &state.data_dir;
    let Some((cfg, _)) = crate::s3::configured(&state.meta, root) else {
        if crate::cold::cold_days(root)
            .iter()
            .any(|(p, _)| p == project)
        {
            return Err(
                "older days are on S3 and the S3 destination is not set any more: set it again in Settings, Storage, then export",
            );
        }
        return Ok(None);
    };
    let restore = || -> Result<MutexGuard<'static, ()>, String> {
        // Room for the cold days twice over, or nothing is fetched
        // (review of v0.3.0): an export must not fill the disk.
        let need = crate::cold::project_bytes(&cfg, root, project)?;
        if let Some((free, _)) = (state.disk_space)(root)
            && free < need.saturating_mul(2)
        {
            return Err(format!("{need} bytes on S3 do not fit on this disk"));
        }
        let guard = MAINTENANCE
            .lock()
            .map_err(|_| "maintenance lock poisoned".to_owned())?;
        crate::cold::restore_project(&cfg, root, &state.meta, project)?;
        Ok(guard)
    };
    let back = restore();
    // Cold days are back on the disk until the next pass (#516).
    state.boards.closed().project_changed(project);
    back.map(Some).map_err(|err| {
        tracing::warn!(project, %err, "export: older days not read back from S3");
        "older days are on S3 and could not be read back; try again"
    })
}

/// The ids of a person and their events, or why they cannot all be given.
async fn events_of(
    state: &AppState,
    project: &str,
    who: &str,
) -> Result<(Vec<String>, openlens_query::QueryResult), (StatusCode, String)> {
    let mut ids = linked_ids(state, project, who).await.map_err(|err| {
        tracing::warn!(project, %err, "export: the linked ids could not be read");
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "the anonymous ids linked to this person could not be read; try again".to_owned(),
        )
    })?;
    ids.push(who.to_owned());
    let engine = openlens_query::QueryEngine::new(
        &state.data_dir,
        openlens_query::Limits {
            max_rows: 200_000,
            timeout: std::time::Duration::from_secs(120),
            ..openlens_query::Limits::default()
        },
    );
    match openlens_engine::reads::person_events(&engine, project, &ids).await {
        // A right-of-access export is all or nothing (review of v0.3.0).
        Ok(r) if r.truncated => Err((
            StatusCode::PAYLOAD_TOO_LARGE,
            "more than 200,000 events for this person: export them day by day with `openlens-cli export`".to_owned(),
        )),
        Ok(r) => Ok((ids, r)),
        Err(e) => Err((StatusCode::BAD_REQUEST, e.to_string())),
    }
}

/// What the metadata and the recordings folder hold about a person.
struct Kept {
    person: Option<openlens_meta::Person>,
    roles: Vec<(String, String)>,
    plans: Vec<(String, String)>,
    /// An app whose account is one person (#1102).
    subscriptions: Vec<openlens_meta::subscriptions::SubscriptionChange>,
    recordings: Vec<openlens_replay::Summary>,
}

/// All of [`Kept`], or what could not be read (blocking).
fn kept(state: &AppState, project: &str, who: &str, ids: &[String]) -> Result<Kept, &'static str> {
    let m = &state.meta;
    Ok(Kept {
        person: m.person(project, who).map_err(|_| "profile")?,
        roles: m.role_history(project, who).map_err(|_| "role history")?,
        plans: m.plan_history(project, who).map_err(|_| "plan history")?,
        subscriptions: m
            .account_subscriptions(project, who)
            .map_err(|_| "subscriptions")?,
        // Every one of them, not the 200 of a page.
        recordings: openlens_replay::list_all(&state.data_dir, project)
            .map_err(|_| "recordings")?
            .into_iter()
            .filter(|r| ids.contains(&r.distinct_id))
            .collect(),
    })
}

/// `GET /p/{id}/people/{who}/export.json` (admins; also with the bearer):
/// everything stored about a person (right of access), or an error: what
/// cannot be read is never left out in silence.
pub(crate) async fn export(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project, who)): Path<(String, String)>,
) -> Response {
    if openlens_sqlgen::checked(&who).is_err() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let busy = |msg: &str| crate::apierr::json(StatusCode::SERVICE_UNAVAILABLE, msg);
    let Some(_turn) = crate::api::export_turn(&state).await else {
        return busy(crate::api::EXPORT_BUSY);
    };
    let (st, p, w) = (state.clone(), project.clone(), who.clone());
    let runtime = tokio::runtime::Handle::current();
    let read = tokio::task::spawn_blocking(move || {
        // Held until the events are read: the hourly pass would move the
        // days away again.
        let _guard =
            bring_back(&st, &p).map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e.to_owned()))?;
        let (ids, events) = runtime.block_on(events_of(&st, &p, &w))?;
        let rest = kept(&st, &p, &w, &ids).map_err(|what| {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                format!("the {what} could not be read; try again"),
            )
        })?;
        Ok::<_, (StatusCode, String)>((ids, events.rows, rest))
    });
    let (ids, events, rest) = match read.await {
        Ok(Ok(read)) => read,
        Ok(Err((status, why))) => return crate::apierr::json(status, why),
        Err(_) => return busy("the export stopped; try again"),
    };
    let Kept {
        person,
        roles,
        plans,
        subscriptions,
        recordings,
    } = rest;
    let recordings: Vec<_> = recordings
        .iter()
        .map(|r| json!({ "session_id": r.session_id, "started": r.started, "chunks": r.chunks }))
        .collect();
    audit(
        &state,
        &headers,
        Some(&project),
        "person.export",
        &format!("{} events", events.len()),
    );
    let body = json!({
        "project": project,
        "distinct_id": who,
        "linked_anonymous_ids": ids.iter().filter(|i| **i != who).collect::<Vec<_>>(),
        "person": person.map(|p| json!({
            "role": p.role, "account": p.account, "plan": p.plan,
            "first_seen": p.first_seen, "last_seen": p.last_seen, "signed_up": p.signed_up,
        })),
        "role_history": roles.iter().map(|(r, s)| json!({ "role": r, "since": s })).collect::<Vec<_>>(),
        "plan_history": plans.iter().map(|(pl, s)| json!({ "plan": pl, "since": s })).collect::<Vec<_>>(),
        "subscriptions": subscriptions.iter().map(|x| json!({
            "subscription": x.subscription, "at": x.at, "plan": x.plan, "amount": x.amount,
            "currency": x.currency, "months": x.months, "status": x.status, "seats": x.seats,
        })).collect::<Vec<_>>(),
        "recordings": recordings,
        "events": events,
        "note": "OpenLens never stores IP addresses; page views carry a country, device, browser and OS derived at capture.",
    });
    let mut r = Json(body).into_response();
    if let Ok(v) = HeaderValue::from_str(&format!(
        "attachment; filename=\"openlens-person-{}.json\"",
        crate::short_hash(&who)
    )) {
        r.headers_mut().insert(header::CONTENT_DISPOSITION, v);
    }
    r
}

/// `GET /audit` (admins).
pub(crate) async fn audit_page(_: crate::access::Admin, State(state): State<AppState>) -> Response {
    let rows: Vec<(String, String, Option<String>, String, String)> = state
        .meta
        .audit_log(500)
        .unwrap_or_default()
        .into_iter()
        .map(|(at, a, p, act, d)| {
            let when = chrono::DateTime::from_timestamp(at, 0).map_or_else(String::new, |t| {
                t.format("%Y-%m-%d %H:%M:%S UTC").to_string()
            });
            (when, a, p, act, d)
        })
        .collect();
    html_page(StatusCode::OK, openlens_ui::audit(&rows))
}

/// `GET /api/audit` (bearer).
pub(crate) async fn api_audit(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let rows: Vec<_> = state
        .meta
        .audit_log(1000)
        .unwrap_or_default()
        .into_iter()
        .map(|(at, actor, project, action, detail)| json!({ "at": at, "actor": actor, "project": project, "action": action, "detail": detail }))
        .collect();
    Json(json!({ "audit": rows })).into_response()
}
