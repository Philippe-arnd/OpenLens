//! Feature flags over HTTP.
//!
//! - `GET /flags?key=pk_…&distinct_id=…&role=…&account=…` (public, capture
//!   key): the keys of the flags that are on for that user. The raw role is
//!   resolved to its canonical role with the feature map before targeting.
//!   It also carries `replay_rate`, the share of sessions the SDK records
//!   from their start (#327), `sample_rate`, the share of sessions
//!   that send the distribution-only events (`$vital`, `$scroll`,
//!   `$field`; #702, D-107), and `sister_hosts`, the project's other
//!   hosts in the asking page's environment (#710, D-112). A survey with a
//!   target goes only to its cohort's members (#1131, D-186). A browser that
//!   keeps no id (`cookieless`, or the anonymous mode) is decided by its
//!   daily visitor id, so its flags stay the same for a UTC day (D-296).
//!   When a part cannot be read the answer is a 503 without `flags`: an
//!   empty list would switch every flag off, an error lets the SDK keep the
//!   last ones.
//! - Admin (bearer): `GET /api/projects/{id}/flags`,
//!   `PUT|DELETE /api/projects/{id}/flags/{key}`, and `PATCH` to switch a
//!   flag on or off or change its rollout (`flags.update`).
//! - Dashboard: `POST /p/{id}/flags/{key}` (session, same-origin) to switch
//!   a flag or change its rollout.

use std::collections::HashMap;

use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use openlens_engine::commands::flags::{self as cmd, Saved, UpdateInput};
use openlens_engine::commands::{Caller, Command, Error};
use openlens_flags::{Flag, Subject};
use openlens_ui::FlagEffects;
use serde::Deserialize;
use serde_json::json;

use crate::{AppState, auth};

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{project}/flags", get(admin_list))
        .route(
            "/api/projects/{project}/flags/{key}",
            put(admin_put).delete(admin_delete).patch(admin_switch),
        )
        .route("/p/{project}/flags", get(page))
        .route("/p/{project}/flags/{key}", post(page_update))
}

fn err(status: StatusCode, msg: &str) -> Response {
    crate::apierr::json(status, msg)
}

/// All flags of a project (invalid stored rows are skipped), or why they
/// cannot be read.
pub(crate) async fn read(state: &AppState, project: &str) -> Result<Vec<Flag>, String> {
    let meta = state.meta.clone();
    let p = project.to_owned();
    tokio::task::spawn_blocking(move || cmd::read(&meta, &p))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// The page shown when the flags cannot be read.
pub(crate) fn unread(err: &str) -> Response {
    crate::web::html_page(
        StatusCode::SERVICE_UNAVAILABLE,
        openlens_ui::message("The flags could not be read now", err),
    )
}

/// Store `f`; `seen`: the mark of the flag it was made from (D-351).
pub(crate) async fn save(
    state: &AppState,
    project: &str,
    f: &Flag,
    seen: Option<&str>,
) -> Result<Saved, String> {
    let meta = state.meta.clone();
    let (p, f, seen) = (project.to_owned(), f.clone(), seen.map(str::to_owned));
    tokio::task::spawn_blocking(move || cmd::save(&meta, &p, &f, seen.as_deref()))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// Properties for flag rules (#279), from `p.<key>=<value>` in the query
/// (and `plan`), capped in number and length; `country` comes from the
/// caller's address when the app does not send one. Values are used to
/// evaluate and never stored.
pub(crate) fn properties(
    q: &HashMap<String, String>,
    peer: &crate::capture::Peer,
    headers: &HeaderMap,
) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = q
        .iter()
        .filter_map(|(k, v)| {
            let key = if k == "plan" {
                k.as_str()
            } else {
                k.strip_prefix("p.")?
            };
            let key = key.to_lowercase();
            let v = v.trim();
            (openlens_flags::valid_property(&key)
                && !v.is_empty()
                && v.len() <= openlens_flags::MAX_VALUE_LEN)
                .then(|| (key, v.to_owned()))
        })
        .collect();
    out.sort();
    out.dedup_by(|a, b| a.0 == b.0);
    out.truncate(openlens_flags::MAX_PROPERTIES);
    if !out.iter().any(|(k, _)| k == "country")
        && let Some(c) =
            crate::audience::client_ip(peer, headers).and_then(crate::audience::country)
    {
        out.push(("country".into(), c));
    }
    out
}

pub(crate) async fn public(
    State(state): State<AppState>,
    peer: crate::capture::Peer,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if crate::capture::ip_limited(&state, &peer, &headers) {
        return crate::capture::too_many();
    }
    let cors = [
        ("access-control-allow-origin", "*"),
        ("cache-control", "no-store"),
    ];
    let (Some(key), Some(id)) = (q.get("key"), q.get("distinct_id")) else {
        return (
            StatusCode::BAD_REQUEST,
            cors,
            Json(json!({ "error": "key and distinct_id are required" })),
        )
            .into_response();
    };
    if id.is_empty() || id.len() > 200 {
        return (
            StatusCode::BAD_REQUEST,
            cors,
            Json(json!({ "error": "invalid distinct_id" })),
        )
            .into_response();
    }
    let unread = || {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            cors,
            Json(json!({ "error": "the flags could not be read now, try again" })),
        )
            .into_response()
    };
    let meta = state.meta.clone();
    let client = crate::cookieless::Client::of(&peer, &headers);
    let (k, sent) = (key.clone(), id.clone());
    let read_project = tokio::task::spawn_blocking(move || {
        let Some(p) = meta.project_by_key(&k)? else {
            return Ok(None);
        };
        let id = client.flags_id(&meta, &p.id, &sent).unwrap_or(sent);
        Ok::<_, openlens_meta::MetaError>(Some((p, id)))
    });
    let (project, id) = match read_project.await {
        Ok(Ok(Some(found))) => found,
        Ok(Err(_)) | Err(_) => return unread(),
        Ok(Ok(None)) => {
            return (
                StatusCode::UNAUTHORIZED,
                cors,
                Json(json!({ "error": "unknown project key" })),
            )
                .into_response();
        }
    };
    // Without the map, a flag for a role would be off.
    let (Ok(map), Ok(flags), Ok(all)) = (
        crate::read_map(&state, &project.id).await,
        read(&state, &project.id).await,
        crate::surveys::read(&state, &project.id).await,
    ) else {
        return unread();
    };
    let raw_role = q.get("role").map(String::as_str).filter(|r| !r.is_empty());
    let role = match (&map, raw_role) {
        (Some((m, _)), Some(r)) => m.resolve_role(r).or(Some(r)),
        (None, r) => r,
        (_, None) => None,
    };
    let props = properties(&q, &peer, &headers);
    let subject = Subject {
        distinct_id: &id,
        role,
        account: q.get("account").map(String::as_str),
        properties: &props,
    };
    let on = openlens_flags::evaluate(&flags, &subject);
    let variants = openlens_flags::variants(&flags, &subject);
    // A follow-up question (#1131, D-186) asks its cohort's members only.
    let surveys: Vec<_> = all
        .iter()
        .filter(|s| s.eligible(&subject))
        .filter(|s| s.target.is_none() || crate::cohorts::asks(&state, &project.id, &s.key, &id))
        .map(|s| s.public())
        .collect();
    // The share of sessions to record from their start (#327, D-035), and
    // of those that send the distribution-only events (#702, D-107): one
    // daily count for both.
    let replay = crate::replay::rate(&state, &project.id, "UTC").await;
    // The project's other hosts in this page's environment (#710, D-112).
    let sisters = crate::environments::sister_hosts(&state, &project.id, &headers);
    let mut body = json!({
        "flags": on,
        "variants": variants,
        "surveys": surveys,
        "replay_rate": replay.rate,
        "sample_rate": replay.sample_rate,
        "sister_hosts": sisters,
    });
    // The mood check (#1083, D-177), only while it is on: the map's
    // success events, which the prompt may follow.
    if openlens_engine::commands::mood::is_on(&state.meta, &project.id) {
        let after = map
            .as_ref()
            .map(|(m, _)| openlens_engine::commands::mood::success_events(m))
            .unwrap_or_default();
        body["mood"] = json!(after);
    }
    (StatusCode::OK, cors, Json(body)).into_response()
}

fn guard(state: &AppState, headers: &HeaderMap) -> Option<Response> {
    (!auth::has_bearer(state, headers))
        .then(|| err(StatusCode::UNAUTHORIZED, "admin bearer token required"))
}

async fn admin_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    // `flags.list` (#525): the same rows as `read`.
    let input = cmd::ListInput { project };
    match cmd::List::run(&state, &Caller::default(), input).await {
        Ok(flags) => Json(json!({ "flags": flags })).into_response(),
        Err(e) => err(StatusCode::BAD_REQUEST, &e.to_string()),
    }
}

#[derive(Deserialize)]
struct FlagSwitch {
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    rollout: Option<u8>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    roles: Option<Vec<String>>,
    #[serde(default)]
    accounts: Option<Vec<String>>,
    #[serde(default)]
    rules: Option<Vec<openlens_flags::Rule>>,
    #[serde(default)]
    seen: Option<String>,
}

/// `PATCH /api/projects/{id}/flags/{key}` (#525): `flags.update`, change
/// the given fields of an existing flag, the rest unchanged (#665). With
/// `seen`, refused when the flag changed since (D-351).
async fn admin_switch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project, key)): Path<(String, String)>,
    Json(b): Json<FlagSwitch>,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    if project_exists(&state, &project).await.is_none() {
        return err(StatusCode::NOT_FOUND, "unknown project");
    }
    match read(&state, &project).await {
        Ok(all) if all.iter().any(|f| f.key == key) => {}
        Ok(_) => return err(StatusCode::NOT_FOUND, "no such flag"),
        Err(e) => return err(StatusCode::SERVICE_UNAVAILABLE, &e),
    }
    let id = project.clone();
    let input = UpdateInput {
        project,
        key,
        enabled: b.enabled,
        rollout: b.rollout,
        description: b.description,
        roles: b.roles,
        accounts: b.accounts,
        rules: b.rules,
        seen: b.seen,
    };
    match cmd::Update::run(&state, &Caller::default(), input).await {
        Ok(s) => {
            crate::privacy::audit(&state, &headers, Some(&id), "flag.save", &s.said);
            Json(json!({ "flag": s.flag })).into_response()
        }
        Err(e) => err(StatusCode::BAD_REQUEST, &e.to_string()),
    }
}

/// The body of a `PUT`: the whole flag, and the mark of the one it was made
/// from (`none` for a new one).
#[derive(Deserialize)]
struct FlagPut {
    #[serde(flatten)]
    flag: Flag,
    #[serde(default)]
    seen: Option<String>,
}

async fn admin_put(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project, key)): Path<(String, String)>,
    Json(FlagPut { flag: mut f, seen }): Json<FlagPut>,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    if project_exists(&state, &project).await.is_none() {
        return err(StatusCode::NOT_FOUND, "unknown project");
    }
    f.key = key;
    match save(&state, &project, &f, seen.as_deref()).await {
        Ok(s) => {
            crate::privacy::audit(&state, &headers, Some(&project), "flag.save", &s.said);
            Json(json!({ "flag": s.flag })).into_response()
        }
        Err(e) => err(StatusCode::BAD_REQUEST, &e),
    }
}

async fn admin_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project, key)): Path<(String, String)>,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    let meta = state.meta.clone();
    let (p, k) = (project.clone(), key.clone());
    match tokio::task::spawn_blocking(move || meta.delete_flag(&p, &k)).await {
        Ok(Ok(true)) => {
            crate::privacy::audit(&state, &headers, Some(&project), "flag.delete", &key);
            Json(json!({ "deleted": true })).into_response()
        }
        Ok(Ok(false)) => err(StatusCode::NOT_FOUND, "no such flag"),
        _ => err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "metadata store unavailable",
        ),
    }
}

async fn project_exists(state: &AppState, id: &str) -> Option<openlens_meta::Project> {
    let meta = state.meta.clone();
    let id = id.to_owned();
    tokio::task::spawn_blocking(move || meta.project(&id))
        .await
        .ok()?
        .ok()?
}

/// Same-origin check for dashboard form posts (on top of SameSite=Lax).
pub(crate) fn same_origin(headers: &HeaderMap) -> bool {
    let base = crate::public_url(headers);
    let same = |o: &str| {
        o == base || o.replace("http://", "https://") == base.replace("http://", "https://")
    };
    match headers.get("origin") {
        Some(o) => o.to_str().is_ok_and(same),
        None => headers
            .get("referer")
            .and_then(|v| v.to_str().ok())
            .and_then(origin_of)
            .is_some_and(same),
    }
}

/// The scheme and host (with its port) a full address starts with.
fn origin_of(url: &str) -> Option<&str> {
    let start = url.find("://")? + 3;
    let host = url.get(start..)?;
    let end = host.find(['/', '?', '#']).unwrap_or(host.len());
    url.get(..start + end)
}

async fn page(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let Some(p) = project_exists(&state, &id).await else {
        return crate::web::html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let input = cmd::ListInput {
        project: p.id.clone(),
    };
    let flags = match cmd::List::run(&state, &Caller::default(), input).await {
        Ok(f) => f,
        Err(e) => return unread(&e.to_string()),
    };
    let may_change = auth::viewer(&state, &headers).is_some_and(|v| v.can_wire());
    let tz = auth::tz_for(&state, &headers);
    let shown = move |p: &openlens_meta::Project, effects: FlagEffects<'_>| {
        let info = openlens_ui::ProjectInfo {
            id: &p.id,
            name: &p.name,
            key: &p.api_key,
        };
        let view = openlens_ui::FlagsView {
            flags: &flags,
            effects,
            may_change,
            tz: &tz,
        };
        (openlens_ui::flags(&info, &view), flags.is_empty())
    };
    let (list, none) = shown(&p, FlagEffects::Comparing);
    if none {
        let page = shown(&p, FlagEffects::Unread).0;
        return crate::web::html_page(StatusCode::OK, page);
    }
    // The list and its switches do not wait for the effects.
    crate::streamed::page(list, async move {
        let input = cmd::EffectsInput {
            project: p.id.clone(),
            ..cmd::EffectsInput::default()
        };
        let read = cmd::GetEffects::run(&state, &Caller::default(), input).await;
        let effects = match &read {
            Ok(e) => FlagEffects::Read(e),
            Err(err) => {
                tracing::warn!(project = %p.id, %err, "the effects of the flags could not be read");
                FlagEffects::Unread
            }
        };
        crate::web::html_page(StatusCode::OK, shown(&p, effects).0)
    })
    .await
}

#[derive(Deserialize)]
struct FlagForm {
    enabled: Option<String>,
    rollout: Option<u8>,
    /// The mark of the flag the page showed (D-351).
    #[serde(default)]
    seen: String,
}

/// `POST /p/{id}/flags/{key}`: `flags.update`, from the switch of its line.
async fn page_update(
    _: crate::access::Session,
    _: crate::access::ProjectWire,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, key)): Path<(String, String)>,
    Form(form): Form<FlagForm>,
) -> Response {
    let input = UpdateInput {
        project: id.clone(),
        key,
        enabled: Some(form.enabled.as_deref() == Some("on")),
        rollout: form.rollout.map(|r| r.min(100)),
        seen: Some(form.seen),
        ..UpdateInput::default()
    };
    match cmd::Update::run(&state, &Caller::default(), input).await {
        Ok(s) => {
            crate::privacy::audit(&state, &headers, Some(&id), "flag.save", &s.said);
            Redirect::to(&format!("/p/{id}/flags")).into_response()
        }
        Err(e) => {
            let body = maud::html! {
                (e.to_string()) " " a href={ "/p/" (id) "/flags" } { "Back to Flags" }
            };
            let status = match e {
                Error::Storage(_) => StatusCode::SERVICE_UNAVAILABLE,
                _ => StatusCode::BAD_REQUEST,
            };
            crate::web::html_page(
                status,
                openlens_ui::message_html("Can't change the flag", body),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn only_this_servers_own_origin_is_the_same() {
        let same = |name: &'static str, value: &'static str| {
            let mut h = HeaderMap::new();
            h.insert("host", "lens.test".parse().unwrap());
            h.insert(name, value.parse().unwrap());
            same_origin(&h)
        };
        for ok in [
            "http://lens.test",
            "http://lens.test/p/a?x=1",
            "http://lens.test?x",
        ] {
            assert!(same("referer", ok), "{ok}");
        }
        for other in [
            "http://lens.test.example/",
            "http://lens.test:81/",
            "http://lens.test\u{40}example.com/",
            "lens.test",
        ] {
            assert!(!same("referer", other), "{other}");
        }
        assert!(same("origin", "https://lens.test"));
        assert!(!same("origin", "http://lens.test.example"));
    }
}
