//! Tickets (#245): the page, form and REST adapters of the engine's
//! `tickets.*` commands (#503, D-042), and the GitHub transport they run
//! on: where the token comes from, and the HTTP calls. The drafting, the
//! recording and the hourly follow-up live in
//! `openlens_engine::commands::tickets`.
//!
//! OpenLens opens no issue (D-166): the coding agent files it with its
//! own tools and records its link (`POST /api/projects/{id}/tickets`). The
//! hourly pass only reads and comments on issues recorded on the
//! project's repository.

use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use openlens_engine::commands::tickets::{
    self as cmd, FindingInput, MeasureInput, ProjectInput, RecordInput, TargetInput,
};
use openlens_engine::commands::{Caller, Command, Error, Host};
use serde::Deserialize;
use serde_json::json;

use crate::AppState;
use crate::auth;
use crate::web::html_page;

/// The GitHub token of the instance, one for every project: the
/// environment's, else the one stored.
fn token(state: &AppState) -> Option<String> {
    std::env::var("OPENLENS_GITHUB_TOKEN")
        .ok()
        .filter(|t| !t.trim().is_empty())
        .or_else(|| {
            state
                .meta
                .setting("github_token")
                .ok()
                .flatten()
                .and_then(|s| crate::secrets::open(&state.data_dir, &s).ok())
        })
}

/// The GitHub target: (API base, owner/repo, token), when configured.
pub(crate) fn github(state: &AppState, project: &str) -> Option<(String, String, String)> {
    let repo = state
        .meta
        .project_setting(project, "tickets_repo")
        .ok()
        .flatten()
        .filter(|r| !r.is_empty() && cmd::repository(r).is_ok())?;
    let token = token(state)?;
    let api = state
        .meta
        .setting("github_api")
        .ok()
        .flatten()
        .unwrap_or_else(|| "https://api.github.com".into());
    Some((api, repo, token))
}

pub(crate) fn gh(
    method: &str,
    url: &str,
    token: &str,
    body: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(20)))
        .http_status_as_error(false)
        .build()
        .into();
    let auth = format!("Bearer {token}");
    let mut resp = match (method, body) {
        ("GET", _) => agent
            .get(url)
            .header("authorization", &auth)
            .header("accept", "application/vnd.github+json")
            .header("user-agent", "OpenLens")
            .call(),
        (m, b) => {
            let r = if m == "PATCH" {
                agent.patch(url)
            } else {
                agent.post(url)
            };
            r.header("authorization", &auth)
                .header("accept", "application/vnd.github+json")
                .header("user-agent", "OpenLens")
                .send_json(b.unwrap_or_default())
        }
    }
    .map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let v: serde_json::Value = resp.body_mut().read_json().unwrap_or_default();
    if status >= 300 {
        return Err(format!(
            "GitHub answered {status}: {}",
            v["message"].as_str().unwrap_or("")
        ));
    }
    Ok(v)
}

fn host(headers: &HeaderMap) -> String {
    crate::public_url(headers)
}

fn info(p: &openlens_meta::Project) -> openlens_ui::ProjectInfo<'_> {
    openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    }
}

fn not_found() -> Response {
    html_page(
        StatusCode::NOT_FOUND,
        openlens_ui::message("Not found", "No such project."),
    )
}

/// `GET /p/{id}/tickets`: tickets and the learning log.
pub(crate) async fn list(
    crate::access::Signed(v): crate::access::Signed,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    let Some(p) = state.project(&id).await else {
        return not_found();
    };
    let input = ProjectInput {
        project: p.id.clone(),
    };
    let out = match cmd::List::run(&state, &Caller::default(), input).await {
        Ok(out) => out,
        Err(e) => {
            let title = "The tickets could not be read now";
            let page = (StatusCode::SERVICE_UNAVAILABLE, title);
            return crate::documents::failed_page(&state, &p.id, page, &e);
        }
    };
    // What was predicted and concluded (#1092); the page shows without it
    // when it cannot be read.
    let (memory, calibration) =
        openlens_engine::commands::learnings::on_tickets(&state.meta, &p.id).unwrap_or_default();
    let rows: Vec<openlens_ui::TicketRow> = out
        .tickets
        .into_iter()
        .rev()
        .map(|t| openlens_ui::TicketRow {
            memory: memory
                .iter()
                .find(|m| m.id == t.fp && m.created == t.created)
                .cloned(),
            title: t.title,
            kind: t.kind,
            created: t.created,
            url: t.issue.map(|i| i.1),
            metric: t.metric.map(|m| openlens_engine::goals::kpi_info(&m).0),
            shipped_in: t
                .shipped_in
                .map(|s| s.split('|').next().unwrap_or("").to_owned()),
            dropped: t.dropped.is_some(),
            outcome: t.outcome,
            by: t.concluded.map(|c| match &c.days {
                Some(d) => format!("{}, over {d}", c.byline()),
                None => c.byline(),
            }),
        })
        .collect();
    html_page(
        StatusCode::OK,
        openlens_ui::tickets(
            &info(&p),
            &rows,
            &calibration,
            (&out.repo, token(&state).is_some()),
            v.admin && v.projects.is_none(),
        ),
    )
}

#[derive(Deserialize)]
pub(crate) struct TargetForm {
    #[serde(default)]
    repo: String,
    /// Empty keeps the stored token.
    #[serde(default)]
    token: String,
}

/// `POST /p/{id}/tickets/target` (instance admins, D-254): the GitHub
/// repository (and the token, shared by every project, stored sealed).
pub(crate) async fn target(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<TargetForm>,
) -> Response {
    let input = TargetInput {
        project: id.clone(),
        repo: f.repo,
        token: f.token,
    };
    match cmd::SetTarget::run(&state, &Caller::default(), input).await {
        Ok(repo) => {
            crate::privacy::audit(&state, &headers, Some(&id), "tickets.target", &repo);
            Redirect::to(&format!("/p/{id}/tickets")).into_response()
        }
        Err(Error::Invalid(e)) => html_page(
            StatusCode::BAD_REQUEST,
            openlens_ui::message("Not a repository", &e),
        ),
        Err(Error::NotFound) => html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        ),
        Err(e) => html_page(
            StatusCode::BAD_REQUEST,
            openlens_ui::message("Can't store it", &e.to_string()),
        ),
    }
}

/// `GET /api/projects/{id}/tickets` (bearer): tickets and the learning log.
pub(crate) async fn api_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match cmd::List::run(&state, &Caller::default(), ProjectInput { project: id }).await {
        Ok(out) => axum::Json(json!({
            "tickets": out.tickets,
            "learning": out.learning,
        }))
        .into_response(),
        Err(e) => crate::apierr::json(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// The query of `GET /api/projects/{id}/tickets/draft`: a finding.
#[derive(Deserialize)]
pub(crate) struct DraftQuery {
    kind: String,
    subject: String,
    /// The flag the change ships behind (#704): read on its cohorts.
    #[serde(default)]
    flag: Option<String>,
}

/// `GET /api/projects/{id}/tickets/draft?kind=&subject=` (bearer, read):
/// `tickets.draft`, the ticket for a finding, for the agent to file with
/// its own tools. Nothing is posted.
pub(crate) async fn api_draft(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<DraftQuery>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let input = FindingInput {
        project: id,
        kind: q.kind,
        subject: q.subject,
        host: host(&headers),
        flag: q.flag,
    };
    match cmd::DraftTicket::run(&state, &Caller::default(), input).await {
        Ok(d) => axum::Json(json!({
            "title": d.draft.ticket.title,
            "markdown": d.draft.markdown,
            "fingerprint": d.draft.ticket.fp,
            "metric": d.draft.ticket.metric,
            "baseline": d.draft.ticket.baseline,
            "target": d.draft.ticket.target,
            "flag": d.draft.ticket.flag,
            "repo": d.repo,
            "existing": d.existing,
        }))
        .into_response(),
        Err(Error::NotFound) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => crate::apierr::json(StatusCode::UNPROCESSABLE_ENTITY, e),
    }
}

/// The body of `POST /api/projects/{id}/tickets`: a finding and the issue
/// the agent filed for it.
#[derive(Deserialize)]
pub(crate) struct ApiRecord {
    kind: String,
    subject: String,
    url: String,
    #[serde(default)]
    number: Option<u64>,
    #[serde(default)]
    flag: Option<String>,
    #[serde(default)]
    closed: Option<String>,
    #[serde(default)]
    prediction: Option<openlens_engine::commands::learnings::predictions::Prediction>,
}

/// `POST /api/projects/{id}/tickets` (bearer, write): `tickets.record`, the
/// issue the agent filed for a finding, so OpenLens follows it
/// to its release and can measure it (D-166). OpenLens opens no issue.
pub(crate) async fn api_record(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::Json(b): axum::Json<ApiRecord>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let input = RecordInput {
        project: id.clone(),
        kind: b.kind,
        subject: b.subject,
        url: b.url,
        number: b.number,
        flag: b.flag,
        closed: b.closed,
        prediction: b.prediction,
        host: host(&headers),
    };
    match cmd::Record::run(&state, &Caller::default(), input).await {
        Ok(t) => {
            crate::privacy::audit(&state, &headers, Some(&id), "ticket.record", &t.title);
            axum::Json(json!({ "ticket": t })).into_response()
        }
        Err(Error::NotFound) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => crate::apierr::json(StatusCode::UNPROCESSABLE_ENTITY, e),
    }
}

/// The query of `GET …/tickets/{ticket}/measure`.
#[derive(Deserialize)]
pub(crate) struct MeasureQuery {
    from: Option<String>,
    to: Option<String>,
    base_from: Option<String>,
    base_to: Option<String>,
    period_days: Option<i64>,
    effect: Option<f64>,
    false_alarm: Option<f64>,
}

/// `GET /api/projects/{id}/tickets/{ticket}/measure` (bearer, read):
/// `tickets.measure` (#1146), the ticket's metric before and after over
/// the days asked for. Numbers, never a verdict.
pub(crate) async fn api_measure(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, ticket)): Path<(String, String)>,
    Query(q): Query<MeasureQuery>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let input = MeasureInput {
        project: id,
        ticket,
        from: q.from,
        to: q.to,
        base_from: q.base_from,
        base_to: q.base_to,
        period_days: q.period_days,
        effect: q.effect,
        false_alarm: q.false_alarm,
    };
    let caller = crate::commands::caller(&state, &headers);
    match cmd::Measure::run(&state, &caller, input).await {
        Ok(m) => axum::Json(m).into_response(),
        Err(Error::NotFound) => StatusCode::NOT_FOUND.into_response(),
        Err(e @ Error::Invalid(_)) => crate::apierr::json(StatusCode::UNPROCESSABLE_ENTITY, e),
        Err(e) => crate::apierr::json(StatusCode::BAD_REQUEST, e),
    }
}
