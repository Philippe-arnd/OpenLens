//! Alert channels (#800, D-128): Settings → Alerts (the instance's
//! channels and every project's own), the channels card of a project's
//! *Alerts* tab, and their API, all over the engine's `alert_channels.*`
//! commands. Every change is audited with the channel's id and masked
//! target, never the target itself.

use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, patch, post, put};
use axum::{Json, Router};
use maud::Markup;
use openlens_engine::commands::alert_channels::{
    self as cmd, AddInput, ChannelInput, InheritInput, ListInput, UpdateInput,
};
use openlens_engine::commands::{Command, Error};
use openlens_ui::{ChannelAddFailed, ChannelsCard, Pending};
use serde::Deserialize;
use serde_json::json;

use crate::AppState;
use crate::web::html_page;

mod forms;
use forms::{AddForm, EditForm, Typed, filled, form_field, typed_headers};

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/settings/alerts", get(page))
        .route("/settings/alerts/channels", post(page_add))
        .route("/settings/alerts/channels/{cid}/test", post(page_test))
        .route("/settings/alerts/channels/{cid}/edit", post(page_edit))
        .route("/settings/alerts/channels/{cid}/delete", post(page_remove))
        .route("/p/{project}/settings/alerts/channels", post(project_add))
        .route(
            "/p/{project}/settings/alerts/channels/inherit",
            post(project_inherit),
        )
        .route(
            "/p/{project}/settings/alerts/channels/{cid}/test",
            post(project_test),
        )
        .route(
            "/p/{project}/settings/alerts/channels/{cid}/edit",
            post(project_edit),
        )
        .route(
            "/p/{project}/settings/alerts/channels/{cid}/delete",
            post(project_remove),
        )
        .route("/api/alert-channels", get(api_list).post(api_add))
        .route(
            "/api/alert-channels/{id}",
            patch(api_update).delete(api_remove),
        )
        .route("/api/alert-channels/{id}/test", post(api_test))
        .route(
            "/api/projects/{project}/alert-channels",
            get(api_project_list).post(api_project_add),
        )
        .route(
            "/api/projects/{project}/alert-channels/inherit",
            put(api_project_inherit),
        )
        .route(
            "/api/projects/{project}/alert-channels/{id}",
            patch(api_project_update).delete(api_project_remove),
        )
        .route(
            "/api/projects/{project}/alert-channels/{id}/test",
            post(api_project_test),
        )
}

/// The notices of the channel forms, after their redirect.
pub(crate) fn notice(done: &str) -> Option<&'static str> {
    match done {
        "channel-added" => Some("Alert channel added. Send it a test."),
        "channel-saved" => Some("Alert channel saved."),
        "channel-removed" => Some("Alert channel removed."),
        "channel-tested" => Some("Test delivered: the answer is first in the channel's messages."),
        "channel-failed" => Some(openlens_ui::CHANNEL_TEST_FAILED),
        "inherit" => Some("Saved: where this project's alerts go."),
        _ => None,
    }
}

/// The channels card of a project's *Alerts* tab.
pub(crate) async fn project_card(
    state: &AppState,
    headers: &HeaderMap,
    project: &str,
    admin: bool,
    pending: Option<&Pending>,
    open: Option<i64>,
    failed: Option<&ChannelAddFailed>,
) -> Option<Markup> {
    let caller = crate::commands::caller(state, headers);
    let input = ListInput {
        project: Some(project.to_owned()),
    };
    let listing = cmd::List::run(state, &caller, input).await.ok()?;
    Some(openlens_ui::alert_channels_card(&ChannelsCard {
        listing: &listing,
        action: format!("/p/{project}/settings/alerts/channels"),
        project: Some(project),
        admin,
        pending,
        projects: &[],
        failed,
        open,
        timezone: &crate::auth::tz_for(state, headers),
    }))
}

fn audit(state: &AppState, headers: &HeaderMap, project: Option<&str>, action: &str, detail: &str) {
    crate::privacy::audit(state, headers, project, action, detail);
}

/// What the audit log says of a channel: its id, masked target and
/// format, never a key or a header value.
fn named(c: &cmd::ChannelView) -> String {
    let label = match c.label.as_str() {
        "" => String::new(),
        label => format!(" \"{label}\""),
    };
    format!("#{}{label} {} ({})", c.id, c.target, c.delivery.format)
}

/// What the audit log says of a test: the channel, and whether it answered.
fn tested(t: &cmd::Tested) -> String {
    let done = if t.attempt.error.is_none() {
        "delivered"
    } else {
        "not delivered"
    };
    format!("#{} {}: {done}", t.id, t.target)
}

/// What the audit log calls a test message.
pub(crate) const TESTED: &str = "alert_channels.test";

// ----- The pages (admins change; the access layer checks) -----

fn oops(e: &Error) -> Response {
    let msg = match e {
        Error::NotFound => "No such project.".to_owned(),
        e => e.to_string(),
    };
    html_page(
        StatusCode::BAD_REQUEST,
        openlens_ui::message("Can't do that", &msg),
    )
}

/// Where a form goes back to: the page, with the line of `item` open.
fn back(project: Option<&str>, done: &str, item: Option<i64>) -> Response {
    let page = match project {
        Some(p) => format!("/p/{p}/settings/alerts?done={done}"),
        None => format!("/settings/alerts?done={done}"),
    };
    let to = match item {
        Some(id) => format!("{page}&item={id}#channel-{id}"),
        None => format!("{page}#channels"),
    };
    Redirect::to(&to).into_response()
}

#[derive(Deserialize, Default)]
pub(crate) struct Done {
    #[serde(default)]
    done: Option<String>,
    /// `?confirm=remove&item=<id>`: that channel's removal dialog (#681);
    /// `item` alone opens its line.
    #[serde(default)]
    confirm: Option<String>,
    #[serde(default)]
    item: Option<String>,
}

/// `GET /settings/alerts`: the instance's channels and every project's.
async fn page(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<Done>,
) -> Response {
    instance_page(&state, &headers, &q, None).await
}

/// The channel whose line a page opens.
pub(crate) fn opened(item: Option<&str>) -> Option<i64> {
    item?.parse().ok()
}

/// The instance's page; `failed`: a form just refused (#1028 B2), the
/// page then comes back as a 400 with that form open.
async fn instance_page(
    state: &AppState,
    headers: &HeaderMap,
    q: &Done,
    failed: Option<&ChannelAddFailed>,
) -> Response {
    let caller = crate::commands::caller(state, headers);
    let pending = Pending::parse(q.confirm.as_deref(), q.item.as_deref());
    // The projects an instance channel's routing may be limited to.
    let projects: Vec<(String, String)> = state
        .meta
        .projects()
        .unwrap_or_default()
        .into_iter()
        .map(|p| (p.id, p.name))
        .collect();
    let status = if failed.is_some() {
        StatusCode::BAD_REQUEST
    } else {
        StatusCode::OK
    };
    match cmd::List::run(state, &caller, ListInput::default()).await {
        Ok(l) => html_page(
            status,
            openlens_ui::alert_channels_page(
                &ChannelsCard {
                    listing: &l,
                    action: "/settings/alerts/channels".into(),
                    project: None,
                    admin: true,
                    pending: pending.as_ref(),
                    projects: &projects,
                    failed,
                    open: opened(q.item.as_deref()),
                    timezone: &crate::auth::tz_for(state, headers),
                },
                q.done.as_deref().and_then(notice),
            ),
        ),
        Err(e) => oops(&e),
    }
}

/// A form the engine refused (`Invalid`): the page again, that form open
/// with the error and what was typed (#1028 B2). Any other error stays the
/// plain error page.
async fn form_refused(
    state: &AppState,
    headers: &HeaderMap,
    project: Option<String>,
    failed: ChannelAddFailed,
) -> Response {
    match project {
        Some(id) => {
            crate::settings::alerts_failed(state.clone(), headers.clone(), id, failed).await
        }
        None => instance_page(state, headers, &Done::default(), Some(&failed)).await,
    }
}

async fn add(
    state: &AppState,
    headers: &HeaderMap,
    project: Option<String>,
    f: AddForm,
) -> Response {
    let typed = match typed_headers(&f.headers) {
        Ok(h) => h,
        Err(Error::Invalid(m)) => {
            let failed = Typed::add(&f).refused("headers", &m);
            return form_refused(state, headers, project, failed).await;
        }
        Err(e) => return oops(&e),
    };
    let input = AddInput {
        project: project.clone(),
        target: f.target.clone(),
        kind: filled(f.kind.clone()),
        label: f.label.clone(),
        format: filled(f.format.clone()),
        chat_id: filled(f.chat_id.clone()),
        headers: typed,
        key: filled(f.key.clone()),
        routing: crate::alert_routing::from_form(&f.rest),
    };
    let caller = crate::commands::caller(state, headers);
    match cmd::Add::run(state, &caller, input).await {
        Ok(c) => {
            audit(
                state,
                headers,
                project.as_deref(),
                "alert_channels.add",
                &named(&c),
            );
            back(project.as_deref(), "channel-added", Some(c.id))
        }
        Err(Error::Invalid(m)) => {
            let failed = Typed::add(&f).refused(form_field(&m), &m);
            form_refused(state, headers, project, failed).await
        }
        Err(e) => oops(&e),
    }
}

async fn edit(
    state: &AppState,
    headers: &HeaderMap,
    project: Option<String>,
    id: i64,
    f: EditForm,
) -> Response {
    let kept = Typed::edit(id, &f);
    let typed = match typed_headers(&f.headers) {
        Ok(h) => h,
        Err(Error::Invalid(m)) => {
            return form_refused(state, headers, project, kept.refused("headers", &m)).await;
        }
        Err(e) => return oops(&e),
    };
    let input = UpdateInput {
        project: project.clone(),
        id,
        label: Some(f.label),
        target: filled(f.target),
        kind: None,
        // The select always sends a value: `""` is "detected".
        format: f.format,
        chat_id: f.chat_id,
        headers: if f.clear_headers.is_some() {
            Some(Vec::new())
        } else {
            typed
        },
        key: if f.clear_key.is_some() {
            Some(String::new())
        } else {
            filled(f.key)
        },
        routing: crate::alert_routing::from_form(&f.rest),
    };
    let caller = crate::commands::caller(state, headers);
    match cmd::Update::run(state, &caller, input).await {
        Ok(c) => {
            audit(
                state,
                headers,
                project.as_deref(),
                "alert_channels.update",
                &named(&c),
            );
            back(project.as_deref(), "channel-saved", Some(id))
        }
        Err(Error::Invalid(m)) => {
            form_refused(state, headers, project, kept.refused(form_field(&m), &m)).await
        }
        Err(e) => oops(&e),
    }
}

async fn remove(
    state: &AppState,
    headers: &HeaderMap,
    project: Option<String>,
    id: i64,
) -> Response {
    let input = ChannelInput {
        project: project.clone(),
        id,
    };
    let caller = crate::commands::caller(state, headers);
    match cmd::Remove::run(state, &caller, input).await {
        Ok(()) => {
            audit(
                state,
                headers,
                project.as_deref(),
                "alert_channels.remove",
                &format!("#{id}"),
            );
            back(project.as_deref(), "channel-removed", None)
        }
        Err(e) => oops(&e),
    }
}

async fn test(state: &AppState, headers: &HeaderMap, project: Option<String>, id: i64) -> Response {
    let input = ChannelInput {
        project: project.clone(),
        id,
    };
    let caller = crate::commands::caller(state, headers);
    match cmd::Test::run(state, &caller, input).await {
        Ok(t) => {
            audit(state, headers, project.as_deref(), TESTED, &tested(&t));
            let ok = t.attempt.error.is_none();
            let said = if ok {
                "channel-tested"
            } else {
                "channel-failed"
            };
            back(project.as_deref(), said, Some(id))
        }
        Err(e) => oops(&e),
    }
}

async fn page_add(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(f): Form<AddForm>,
) -> Response {
    add(&state, &headers, None, f).await
}

async fn page_edit(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(cid): Path<i64>,
    Form(f): Form<EditForm>,
) -> Response {
    edit(&state, &headers, None, cid, f).await
}

/// Removing a channel is confirmed in its dialog (#681).
async fn page_remove(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(cid): Path<i64>,
    Form(f): Form<crate::explore::TypedConfirm>,
) -> Response {
    if let Some(no) = f.refused(openlens_ui::Confirm::Remove, "remove the channel") {
        return no;
    }
    remove(&state, &headers, None, cid).await
}

async fn page_test(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(cid): Path<i64>,
) -> Response {
    test(&state, &headers, None, cid).await
}

async fn project_add(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<AddForm>,
) -> Response {
    add(&state, &headers, Some(id), f).await
}

async fn project_edit(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, cid)): Path<(String, i64)>,
    Form(f): Form<EditForm>,
) -> Response {
    edit(&state, &headers, Some(id), cid, f).await
}

/// Removing a channel is confirmed in its dialog (#681).
async fn project_remove(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, cid)): Path<(String, i64)>,
    Form(f): Form<crate::explore::TypedConfirm>,
) -> Response {
    if let Some(no) = f.refused(openlens_ui::Confirm::Remove, "remove the channel") {
        return no;
    }
    remove(&state, &headers, Some(id), cid).await
}

async fn project_test(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, cid)): Path<(String, i64)>,
) -> Response {
    test(&state, &headers, Some(id), cid).await
}

/// The inheritance form: `on` or `off`.
#[derive(Deserialize)]
pub(crate) struct InheritForm {
    inherit: String,
}

async fn project_inherit(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<InheritForm>,
) -> Response {
    let input = InheritInput {
        project: id.clone(),
        inherit: f.inherit != "off",
    };
    let caller = crate::commands::caller(&state, &headers);
    match cmd::SetInherit::run(&state, &caller, input).await {
        Ok(on) => {
            let detail = if on { "inherit" } else { "replace" };
            audit(
                &state,
                &headers,
                Some(&id),
                "alert_channels.inherit",
                detail,
            );
            back(Some(&id), "inherit", None)
        }
        Err(e) => oops(&e),
    }
}

// ----- The API (the bearer token; instance writes need `admin`) -----

fn api_failed(e: Error) -> Response {
    let (status, m) = match e {
        Error::NotFound => (StatusCode::NOT_FOUND, "unknown project".to_owned()),
        Error::Invalid(m) => (StatusCode::UNPROCESSABLE_ENTITY, m),
        Error::Unavailable(m) => (StatusCode::BAD_REQUEST, m),
        Error::Storage(m) => (StatusCode::INTERNAL_SERVER_ERROR, m),
    };
    crate::apierr::json(status, m)
}

/// The bearer check, then the project when there is one.
async fn api_open(
    state: &AppState,
    headers: &HeaderMap,
    project: Option<&str>,
) -> Result<Option<String>, Box<Response>> {
    if let Some(r) = crate::api::guard(state, headers) {
        return Err(Box::new(r));
    }
    match project {
        Some(id) => crate::api::known_project(state, id)
            .await
            .map(|p| Some(p.id)),
        None => Ok(None),
    }
}

/// The body of an add.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddBody {
    target: String,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    label: String,
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    chat_id: Option<String>,
    #[serde(default)]
    headers: Option<Vec<cmd::Header>>,
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    routing: Option<cmd::Routing>,
}

/// The body of an update.
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct UpdateBody {
    label: Option<String>,
    target: Option<String>,
    kind: Option<String>,
    format: Option<String>,
    chat_id: Option<String>,
    headers: Option<Vec<cmd::Header>>,
    key: Option<String>,
    routing: Option<cmd::Routing>,
}

/// The body of `PUT …/alert-channels/inherit`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InheritBody {
    inherit: bool,
}

async fn list_api(state: &AppState, headers: &HeaderMap, project: Option<&str>) -> Response {
    let project = match api_open(state, headers, project).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let caller = crate::commands::caller(state, headers);
    match cmd::List::run(state, &caller, ListInput { project }).await {
        Ok(l) => Json(l).into_response(),
        Err(e) => api_failed(e),
    }
}

async fn add_api(
    state: &AppState,
    headers: &HeaderMap,
    project: Option<&str>,
    b: AddBody,
) -> Response {
    let project = match api_open(state, headers, project).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = AddInput {
        project: project.clone(),
        target: b.target,
        kind: b.kind,
        label: b.label,
        format: b.format,
        chat_id: b.chat_id,
        headers: b.headers,
        key: b.key,
        routing: b.routing,
    };
    let caller = crate::commands::caller(state, headers);
    match cmd::Add::run(state, &caller, input).await {
        Ok(c) => {
            audit(
                state,
                headers,
                project.as_deref(),
                "alert_channels.add",
                &named(&c),
            );
            (StatusCode::CREATED, Json(c)).into_response()
        }
        Err(e) => api_failed(e),
    }
}

async fn update_api(
    state: &AppState,
    headers: &HeaderMap,
    project: Option<&str>,
    id: i64,
    b: UpdateBody,
) -> Response {
    let project = match api_open(state, headers, project).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = UpdateInput {
        project: project.clone(),
        id,
        label: b.label,
        target: b.target,
        kind: b.kind,
        format: b.format,
        chat_id: b.chat_id,
        headers: b.headers,
        key: b.key,
        routing: b.routing,
    };
    let caller = crate::commands::caller(state, headers);
    match cmd::Update::run(state, &caller, input).await {
        Ok(c) => {
            audit(
                state,
                headers,
                project.as_deref(),
                "alert_channels.update",
                &named(&c),
            );
            Json(c).into_response()
        }
        Err(e) => api_failed(e),
    }
}

async fn remove_api(
    state: &AppState,
    headers: &HeaderMap,
    project: Option<&str>,
    id: i64,
) -> Response {
    let project = match api_open(state, headers, project).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = ChannelInput {
        project: project.clone(),
        id,
    };
    let caller = crate::commands::caller(state, headers);
    match cmd::Remove::run(state, &caller, input).await {
        Ok(()) => {
            audit(
                state,
                headers,
                project.as_deref(),
                "alert_channels.remove",
                &format!("#{id}"),
            );
            Json(json!({ "removed": id })).into_response()
        }
        Err(e) => api_failed(e),
    }
}

async fn test_api(
    state: &AppState,
    headers: &HeaderMap,
    project: Option<&str>,
    id: i64,
) -> Response {
    let project = match api_open(state, headers, project).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let caller = crate::commands::caller(state, headers);
    let input = ChannelInput {
        project: project.clone(),
        id,
    };
    match cmd::Test::run(state, &caller, input).await {
        Ok(t) => {
            audit(state, headers, project.as_deref(), TESTED, &tested(&t));
            Json(t).into_response()
        }
        Err(e) => api_failed(e),
    }
}

/// `GET /api/alert-channels`: `alert_channels.list` of the instance.
async fn api_list(State(state): State<AppState>, headers: HeaderMap) -> Response {
    list_api(&state, &headers, None).await
}

/// `POST /api/alert-channels`: `alert_channels.add` to the instance.
async fn api_add(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<AddBody>,
) -> Response {
    add_api(&state, &headers, None, b).await
}

/// `PATCH /api/alert-channels/{id}`: `alert_channels.update`.
async fn api_update(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(cid): Path<i64>,
    Json(b): Json<UpdateBody>,
) -> Response {
    update_api(&state, &headers, None, cid, b).await
}

/// `DELETE /api/alert-channels/{id}`: `alert_channels.remove`.
async fn api_remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(cid): Path<i64>,
) -> Response {
    remove_api(&state, &headers, None, cid).await
}

/// `POST /api/alert-channels/{id}/test`: `alert_channels.test`.
async fn api_test(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(cid): Path<i64>,
) -> Response {
    test_api(&state, &headers, None, cid).await
}

/// `GET /api/projects/{id}/alert-channels`: `alert_channels.list`.
async fn api_project_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    list_api(&state, &headers, Some(&id)).await
}

/// `POST /api/projects/{id}/alert-channels`: `alert_channels.add`.
async fn api_project_add(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<AddBody>,
) -> Response {
    add_api(&state, &headers, Some(&id), b).await
}

/// `PATCH /api/projects/{id}/alert-channels/{cid}`: `alert_channels.update`.
async fn api_project_update(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, cid)): Path<(String, i64)>,
    Json(b): Json<UpdateBody>,
) -> Response {
    update_api(&state, &headers, Some(&id), cid, b).await
}

/// `DELETE /api/projects/{id}/alert-channels/{cid}`: `alert_channels.remove`.
async fn api_project_remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, cid)): Path<(String, i64)>,
) -> Response {
    remove_api(&state, &headers, Some(&id), cid).await
}

/// `POST /api/projects/{id}/alert-channels/{cid}/test`: `alert_channels.test`.
async fn api_project_test(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, cid)): Path<(String, i64)>,
) -> Response {
    test_api(&state, &headers, Some(&id), cid).await
}

/// `PUT /api/projects/{id}/alert-channels/inherit`: `alert_channels.inherit`.
async fn api_project_inherit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<InheritBody>,
) -> Response {
    let project = match api_open(&state, &headers, Some(&id)).await {
        Ok(Some(p)) => p,
        Ok(None) => return api_failed(Error::NotFound),
        Err(r) => return *r,
    };
    let input = InheritInput {
        project: project.clone(),
        inherit: b.inherit,
    };
    let caller = crate::commands::caller(&state, &headers);
    match cmd::SetInherit::run(&state, &caller, input).await {
        Ok(on) => {
            let detail = if on { "inherit" } else { "replace" };
            audit(
                &state,
                &headers,
                Some(&project),
                "alert_channels.inherit",
                detail,
            );
            Json(json!({ "inherit": on })).into_response()
        }
        Err(e) => api_failed(e),
    }
}
