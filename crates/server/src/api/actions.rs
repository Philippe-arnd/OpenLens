//! REST routes over engine commands that only a page ran before (#525,
//! follow-up of #308): deleting goals, objectives, the alert settings and
//! uptime, the GitHub repository of tickets, the win-back flag of Churn
//! and the explore reports. They exist so that the MCP tools, which are
//! HTTP clients of this API (D-020), reach every command (D-058). Each
//! handler checks the bearer token, builds the command's input and
//! answers its output as JSON; the scope a token needs comes from the
//! method (`crate::scopes`).

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use openlens_engine::commands::views::FilteredInput;
use openlens_engine::commands::{
    Caller, Command, Error, agent_visitors, alerts, explore, features, frictions, goals, journeys,
    mood, pages, replays, tickets, usage,
};
use openlens_meta::Project;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{FilterQuery, err, guard, known_project};
use crate::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/projects/{project}/goals/{goal}",
            delete(goal_remove).patch(crate::goals::api_change),
        )
        .route("/api/projects/{project}/objectives", post(objective_set))
        .route(
            "/api/projects/{project}/objectives/{objective}",
            delete(objective_remove),
        )
        .route("/api/projects/{project}/uptime", get(uptime))
        .route(
            "/api/projects/{project}/alerts",
            get(alert_settings).put(alerts_change),
        )
        .route("/api/projects/{project}/alerts/test", post(alerts_test))
        .route("/api/projects/{project}/tickets/target", put(ticket_repo))
        .route(
            "/api/projects/{project}/churn/flags",
            get(churn_flags).post(churn_flag_make),
        )
        .route("/api/projects/{project}/acquisition", get(acquisition))
        .route("/api/projects/{project}/lifecycle", get(lifecycle))
        .route("/api/projects/{project}/forms", get(forms))
        .route("/api/projects/{project}/audience", get(audience))
        .route("/api/projects/{project}/agent-visitors", get(agents))
        .route("/api/projects/{project}/live", get(live))
        .route("/api/projects/{project}/pages", get(pages_list))
        .route("/api/projects/{project}/pages/map", get(pages_map))
        .route(
            "/api/projects/{project}/replays/{session}/digest",
            get(session_digest),
        )
        .route("/api/projects/{project}/frictions", get(frictions_list))
        .route(
            "/api/projects/{project}/features/{key}/health",
            get(feature_health),
        )
        .route("/api/projects/{project}/handbook", get(handbook))
        .route("/api/projects/{project}/subtraction", get(subtraction))
        .route("/api/projects/{project}/brief", get(brief))
        .route("/api/projects/{project}/rhythm", get(rhythm))
        .route("/api/projects/{project}/use-shape", get(use_shape))
        .route("/api/projects/{project}/journeys", get(journeys_export))
        .route(
            "/api/projects/{project}/mood",
            get(mood_state).put(mood_set),
        )
}

/// The bearer check, then the project.
async fn open(state: &AppState, headers: &HeaderMap, id: &str) -> Result<Project, Box<Response>> {
    if let Some(r) = guard(state, headers) {
        return Err(Box::new(r));
    }
    known_project(state, id).await
}

/// A command's error as an API answer, as `POST /api/projects/{id}/goals`
/// answers them.
fn failed(e: Error) -> Response {
    match e {
        Error::NotFound => err(StatusCode::NOT_FOUND, "unknown project"),
        Error::Invalid(m) => err(StatusCode::UNPROCESSABLE_ENTITY, &m),
        Error::Unavailable(m) => err(StatusCode::BAD_REQUEST, &m),
        Error::Storage(m) => err(StatusCode::INTERNAL_SERVER_ERROR, &m),
    }
}

fn answer<T: serde::Serialize>(r: Result<T, Error>) -> Response {
    match r {
        Ok(v) => Json(v).into_response(),
        Err(e) => failed(e),
    }
}

/// `DELETE /api/projects/{id}/goals/{goal}`: `goals.delete`.
async fn goal_remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, goal)): Path<(String, String)>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = goals::DeleteGoalInput {
        project: p.id.clone(),
        goal: goal.clone(),
    };
    match goals::Delete::run(&state, &Caller::default(), input).await {
        Ok(()) => {
            crate::privacy::audit(&state, &headers, Some(&p.id), "goal.remove", &goal);
            Json(json!({ "removed": goal })).into_response()
        }
        Err(e) => failed(e),
    }
}

#[derive(Deserialize)]
struct ObjectiveBody {
    title: String,
    #[serde(default)]
    goals: Vec<String>,
    end: String,
}

/// `POST /api/projects/{id}/objectives`: `goals.set_objective`.
async fn objective_set(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<ObjectiveBody>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = goals::SetObjectiveInput {
        project: p.id.clone(),
        title: b.title,
        goals: b.goals,
        end: b.end,
    };
    match goals::SetObjective::run(&state, &Caller::default(), input).await {
        Ok(o) => {
            let said = crate::audit_log::objective(&o);
            crate::privacy::audit(&state, &headers, Some(&p.id), "objective.set", &said);
            Json(json!({ "stored": true, "objective": o })).into_response()
        }
        Err(e) => failed(e),
    }
}

/// `DELETE /api/projects/{id}/objectives/{objective}`:
/// `goals.delete_objective`.
async fn objective_remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, objective)): Path<(String, String)>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = goals::DeleteObjectiveInput {
        project: p.id.clone(),
        objective: objective.clone(),
    };
    match goals::DeleteObjective::run(&state, &Caller::default(), input).await {
        Ok(()) => {
            crate::privacy::audit(
                &state,
                &headers,
                Some(&p.id),
                "objective.remove",
                &objective,
            );
            Json(json!({ "removed": objective })).into_response()
        }
        Err(e) => failed(e),
    }
}

/// `GET /api/projects/{id}/uptime`: `alerts.uptime`.
async fn uptime(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = alerts::ProjectInput { project: p.id };
    answer(alerts::GetUptime::run(&state, &Caller::default(), input).await)
}

/// What a client may send back of a value it was shown hidden: the
/// stored value is kept.
const HIDDEN: &str = "(set)";

/// The settings as the API shows them. Webhooks and ntfy topics are alert
/// channels (#800), listed masked by `GET …/alert-channels`.
fn shown(s: &alerts::Settings) -> Value {
    json!(s)
}

/// `GET /api/projects/{id}/alerts`: `alerts.settings`.
async fn alert_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = alerts::ProjectInput { project: p.id };
    match alerts::GetSettings::run(&state, &Caller::default(), input).await {
        Ok(s) => Json(shown(&s)).into_response(),
        Err(e) => failed(e),
    }
}

/// The stored settings with the fields of `change` over them. A hidden
/// value sent back unchanged keeps the stored one; an unknown field is
/// refused.
fn merged(stored: &alerts::Settings, change: &Value) -> Result<alerts::Settings, String> {
    let Some(change) = change.as_object() else {
        return Err("send the settings to change as an object".into());
    };
    let mut v = json!(stored);
    let Some(o) = v.as_object_mut() else {
        return Err("settings unreadable".into());
    };
    for (k, val) in change {
        if k == "webhook" || k == "ntfy" {
            // What an older client read and sends back is no change.
            if matches!(val.as_str(), Some("" | HIDDEN)) {
                continue;
            }
            return Err(format!(
                "`{k}` is an alert channel now: POST /api/projects/{{id}}/alert-channels (#800)"
            ));
        }
        if let Some(why) = alerts::replaced(k) {
            return Err(why);
        }
        if !o.contains_key(k) {
            return Err(format!("unknown setting `{k}`"));
        }
        if val.as_str() == Some(HIDDEN) {
            continue;
        }
        o.insert(k.clone(), val.clone());
    }
    serde_json::from_value(v).map_err(|e| e.to_string())
}

/// `PUT /api/projects/{id}/alerts`: `alerts.set` with the fields sent over
/// the stored settings (the others unchanged).
async fn alerts_change(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(change): Json<Value>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let caller = Caller::default();
    let stored = match alerts::GetSettings::run(
        &state,
        &caller,
        alerts::ProjectInput {
            project: p.id.clone(),
        },
    )
    .await
    {
        Ok(s) => s,
        Err(e) => return failed(e),
    };
    let settings = match merged(&stored, &change) {
        Ok(s) => s,
        Err(m) => return err(StatusCode::UNPROCESSABLE_ENTITY, &m),
    };
    let input = alerts::SetSettingsInput {
        project: p.id.clone(),
        settings: settings.clone(),
    };
    match alerts::SetSettings::run(&state, &caller, input).await {
        Ok(()) => {
            let said = crate::audit_log::alerts(&settings);
            crate::privacy::audit(&state, &headers, Some(&p.id), "alerts.update", &said);
            Json(json!({ "stored": true, "settings": shown(&settings) })).into_response()
        }
        Err(e) => failed(e),
    }
}

/// `POST /api/projects/{id}/alerts/test`: `alerts.test`, one message on
/// every channel set; `sent` is empty when none is.
async fn alerts_test(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let id = p.id.clone();
    let input = alerts::ProjectInput { project: p.id };
    match alerts::Test::run(&state, &Caller::default(), input).await {
        Ok(sent) => {
            crate::audit_log::tested_all(&state, &headers, &id, sent.len());
            Json(json!({ "sent": sent })).into_response()
        }
        Err(e) => failed(e),
    }
}

#[derive(Deserialize)]
struct RepoBody {
    #[serde(default)]
    repo: String,
}

/// `PUT /api/projects/{id}/tickets/target`: `tickets.target`, the GitHub
/// repository only. The token is shared by every project: it is set on
/// the Tickets page, and only an instance admin's token changes the
/// repository (D-254); an agent files it with `request_approval`.
async fn ticket_repo(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<RepoBody>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    if crate::commands::caller(&state, &headers).projects.is_some() {
        return err(StatusCode::FORBIDDEN, crate::scopes::REPOSITORY_BY);
    }
    let input = tickets::TargetInput {
        project: p.id.clone(),
        repo: b.repo,
        token: String::new(),
    };
    match tickets::SetTarget::run(&state, &Caller::default(), input).await {
        Ok(repo) => {
            crate::privacy::audit(&state, &headers, Some(&p.id), "tickets.target", &repo);
            Json(json!({ "repo": repo })).into_response()
        }
        Err(e) => failed(e),
    }
}

/// `GET /api/projects/{id}/churn/flags`: `explore.flag_audiences`, the
/// flags made from the quiet users and how many of each group were
/// active in the last 7 days, under the filters given if any.
async fn churn_flags(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<FilterQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let asked = q.env.is_some() || q.role.is_some() || q.release.is_some();
    let input = explore::FlagAudiencesInput {
        project: p.id,
        filters: asked.then(|| q.filters("UTC")),
    };
    match explore::FlagAudiences::run(&state, &Caller::default(), input).await {
        Ok(flags) => Json(json!({ "flags": flags })).into_response(),
        Err(e) => failed(e),
    }
}

#[derive(Deserialize)]
struct HoldoutBody {
    #[serde(default)]
    holdout: Option<u8>,
    #[serde(flatten)]
    quiet: openlens_engine::churn::Quiet,
    #[serde(flatten)]
    f: FilterQuery,
}

/// `POST /api/projects/{id}/churn/flags`: `explore.make_audience`, a flag,
/// off, listing the quiet users the limits and the filters keep, as
/// `GET …/churn` does with the same ones, with a control group.
async fn churn_flag_make(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<HoldoutBody>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = explore::MakeAudienceInput {
        project: p.id.clone(),
        holdout: b.holdout,
        quiet: b.quiet,
        filters: Some(b.f.filters("UTC")),
    };
    match explore::MakeAudience::run(&state, &Caller::default(), input).await {
        Ok(made) => {
            crate::privacy::audit(&state, &headers, Some(&p.id), "flag.save", &made.key);
            Json(json!({ "flag": made.key, "enabled": false })).into_response()
        }
        Err(e) => failed(e),
    }
}

#[derive(Deserialize)]
struct AcquisitionQuery {
    #[serde(flatten)]
    f: FilterQuery,
    by: Option<String>,
    touch: Option<String>,
}

/// `GET /api/projects/{id}/acquisition[?by=&touch=]`:
/// `explore.acquisition`.
async fn acquisition(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<AcquisitionQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = explore::AcquisitionInput {
        filters: q.f.filters("UTC"),
        project: p.id,
        by: q.by,
        touch: q.touch,
    };
    answer(explore::GetAcquisition::run(&state, &Caller::default(), input).await)
}

#[derive(Deserialize)]
struct LifecycleQuery {
    #[serde(flatten)]
    f: FilterQuery,
    by: Option<String>,
}

/// `GET /api/projects/{id}/lifecycle[?by=channel|role|plan|release]`:
/// `explore.lifecycle` (#708).
async fn lifecycle(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<LifecycleQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = explore::LifecycleInput {
        filters: q.f.filters("UTC"),
        project: p.id,
        by: q.by,
    };
    answer(explore::GetLifecycle::run(&state, &Caller::default(), input).await)
}

fn filtered(p: Project, q: &FilterQuery) -> explore::FilteredInput {
    explore::FilteredInput {
        filters: q.filters("UTC"),
        project: p.id,
    }
}

/// `GET /api/projects/{id}/forms`: `explore.forms`.
async fn forms(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<FilterQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    match explore::Forms::run(&state, &Caller::default(), filtered(p, &q)).await {
        Ok(forms) => Json(json!({ "forms": forms })).into_response(),
        Err(e) => failed(e),
    }
}

/// `GET /api/projects/{id}/audience`: `explore.audience`; `geo` says
/// whether countries can be known on this server.
async fn audience(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<FilterQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    crate::audience::init(&state.data_dir);
    match explore::GetAudience::run(&state, &Caller::default(), filtered(p, &q)).await {
        Ok(a) => Json(json!({ "audience": a, "geo": crate::audience::has_geo() })).into_response(),
        Err(e) => failed(e),
    }
}

#[derive(Deserialize)]
struct AgentsQuery {
    /// Days read (a string: a query takes no numbers).
    days: Option<String>,
}

/// `GET /api/projects/{id}/agent-visitors[?days=]`: `visitors.agents`
/// (#1094, D-233).
async fn agents(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<AgentsQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let days = match q.days.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        None => None,
        Some(v) => match v.parse::<i64>() {
            Ok(n) => Some(n),
            Err(_) => {
                return err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "days must be a whole number",
                );
            }
        },
    };
    let input = agent_visitors::Input {
        project: p.id,
        days,
    };
    answer(agent_visitors::Agents::run(&state, &Caller::default(), input).await)
}

/// `GET /api/projects/{id}/live`: `explore.live`.
async fn live(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<FilterQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    answer(explore::GetLive::run(&state, &Caller::default(), filtered(p, &q)).await)
}

#[derive(Deserialize)]
struct PagesQuery {
    #[serde(flatten)]
    board: crate::board_query::BoardQuery,
    /// The page, for `/pages/map`.
    path: Option<String>,
    /// `mobile`, `tablet` or `desktop`.
    viewport: Option<String>,
    /// Cells of the click map, 1 to 3000 (a string: flattened queries
    /// take no numbers).
    cells: Option<String>,
}

/// `GET /api/projects/{id}/pages[?viewport=]`: `pages.list` (#961).
async fn pages_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<PagesQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = pages::ListInput {
        filters: q.board.f.filters("UTC"),
        project: p.id,
        viewport: q.viewport,
    };
    answer(pages::List::run(&state, &Caller::default(), input).await)
}

/// `GET /api/projects/{id}/pages/map?path=[&viewport=][&cells=]`, with the
/// board's period: `pages.click_map` (#961, #1438).
async fn pages_map(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<PagesQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let cells = match q.cells.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        None => None,
        Some(c) => match c.parse::<usize>() {
            Ok(n) => Some(n),
            Err(_) => {
                return err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "cells must be a whole number",
                );
            }
        },
    };
    let filters = match q.board.filters("UTC") {
        Ok(f) => f,
        Err(e) => return err(StatusCode::UNPROCESSABLE_ENTITY, &e.to_string()),
    };
    let input = pages::ClickMapInput {
        filters,
        project: p.id,
        path: q.path.unwrap_or_default(),
        viewport: q.viewport,
        cells,
        clicks_only: false,
    };
    answer(pages::GetClickMap::run(&state, &Caller::default(), input).await)
}

#[derive(Deserialize)]
struct DigestQuery {
    /// Seconds into the recording (strings: a query takes no numbers).
    from: Option<String>,
    to: Option<String>,
}

/// A whole number of seconds from a query, or why not.
fn seconds(v: Option<&str>, name: &str) -> Result<Option<i64>, Box<Response>> {
    match v.map(str::trim).filter(|v| !v.is_empty()) {
        None => Ok(None),
        Some(v) => v.parse::<i64>().map(Some).map_err(|_| {
            Box::new(err(
                StatusCode::UNPROCESSABLE_ENTITY,
                &format!("{name} must be a whole number of seconds"),
            ))
        }),
    }
}

/// `GET /api/projects/{id}/replays/{session}/digest[?from=][&to=]`:
/// `replays.digest` (#961).
async fn session_digest(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, session)): Path<(String, String)>,
    Query(q): Query<DigestQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let (from, to) = match (
        seconds(q.from.as_deref(), "from"),
        seconds(q.to.as_deref(), "to"),
    ) {
        (Ok(f), Ok(t)) => (f, t),
        (Err(r), _) | (_, Err(r)) => return *r,
    };
    let input = replays::DigestInput {
        project: p.id,
        session,
        from,
        to,
    };
    answer(replays::Digest::run(&state, &Caller::default(), input).await)
}

#[derive(Deserialize)]
struct FrictionsQuery {
    /// The window in days (a string: a query takes no numbers).
    days: Option<String>,
    feature: Option<String>,
    path: Option<String>,
    release: Option<String>,
    segment: Option<String>,
    /// One environment (#1062); every one when absent.
    env: Option<String>,
}

/// `GET /api/projects/{id}/frictions[?days=][&feature=][&path=][&release=][&segment=errors][&env=]`:
/// `frictions.list` (#961), within the caller's limits (#1149).
async fn frictions_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<FrictionsQuery>,
    Query(limits): Query<super::limits::LimitsQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let days = match q.days.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        None => None,
        Some(d) => match d.parse::<i64>() {
            Ok(n) => Some(n),
            Err(_) => {
                return err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "days must be a whole number",
                );
            }
        },
    };
    let input = frictions::ListInput {
        project: p.id,
        days,
        feature: q.feature,
        path: q.path,
        release: q.release,
        segment: q.segment,
        environment: q.env,
        ..frictions::ListInput::default()
    };
    let input = match limits.frictions(input) {
        Ok(i) => i,
        Err(e) => return err(StatusCode::UNPROCESSABLE_ENTITY, &e),
    };
    answer(frictions::List::run(&state, &Caller::default(), input).await)
}

#[derive(Deserialize)]
struct HealthQuery {
    env: Option<String>,
}

/// `GET /api/projects/{id}/features/{key}/health[?env=]`:
/// `features.health` (#1062), a feature's health in words.
async fn feature_health(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, key)): Path<(String, String)>,
    Query(q): Query<HealthQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = features::HealthInput {
        project: p.id,
        key,
        environment: q.env,
    };
    let caller = crate::commands::caller(&state, &headers);
    answer(features::Health::run(&state, &caller, input).await)
}

/// `GET /api/projects/{id}/handbook[?env=]`: `features.handbook`
/// (#1081, D-174), the product handbook; its `markdown` says the same.
async fn handbook(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<HealthQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = features::HandbookInput {
        project: p.id,
        environment: q.env,
    };
    let caller = crate::commands::caller(&state, &headers);
    answer(features::Handbook::run(&state, &caller, input).await)
}

#[derive(Deserialize)]
struct SubtractionQuery {
    env: Option<String>,
    days: Option<i64>,
}

/// `GET /api/projects/{id}/subtraction[?env=&days=]`:
/// `features.subtraction` (#1082, D-176), what each feature costs against
/// what it gives.
async fn subtraction(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<SubtractionQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = features::SubtractionInput {
        project: p.id,
        environment: q.env,
        days: q.days,
    };
    let caller = crate::commands::caller(&state, &headers);
    answer(features::Subtraction::run(&state, &caller, input).await)
}

/// `GET /api/projects/{id}/brief?feature=&path=&path=[&env=]`:
/// `features.brief` (#1088, D-188), the change brief. `path` repeats,
/// one file of the change each, so a read token can ask it.
async fn brief(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let Ok(pairs) = serde_urlencoded::from_str::<Vec<(String, String)>>(&raw.unwrap_or_default())
    else {
        return crate::apierr::json(StatusCode::BAD_REQUEST, "the query cannot be read");
    };
    let one = |k: &str| pairs.iter().find(|(x, _)| x == k).map(|(_, v)| v.clone());
    let input = features::BriefInput {
        project: p.id,
        feature: one("feature"),
        paths: pairs
            .iter()
            .filter(|(k, _)| k == "path")
            .map(|(_, v)| v.clone())
            .collect(),
        environment: one("env"),
    };
    let caller = crate::commands::caller(&state, &headers);
    answer(features::Brief::run(&state, &caller, input).await)
}

/// `GET /api/projects/{id}/rhythm`: `use.rhythm` (#1098, D-226), how
/// often people come back to the app and to each feature.
async fn rhythm(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<FilterQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = FilteredInput {
        project: p.id,
        filters: q.filters("UTC"),
    };
    answer(usage::Rhythm::run(&state, &Caller::default(), input).await)
}

#[derive(Deserialize)]
struct ShapeQuery {
    feature: Option<String>,
    account: Option<String>,
    /// `week`, `month` or `quarter`.
    period: Option<String>,
}

/// `GET /api/projects/{id}/use-shape[?feature=][&account=][&period=]`:
/// `use.shape` (#1105, D-227), how many days people are active, and who
/// came and left.
async fn use_shape(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<FilterQuery>,
    Query(s): Query<ShapeQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = usage::ShapeInput {
        project: p.id,
        filters: q.filters("UTC"),
        feature: s.feature,
        account: s.account,
        period: s.period,
    };
    answer(usage::Shape::run(&state, &Caller::default(), input).await)
}

/// `GET /api/projects/{id}/journeys[?env=]`: `journeys.export` (#1093,
/// D-248), the paths people really take, as a spec for tests.
async fn journeys_export(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<HealthQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = journeys::ExportInput {
        project: p.id,
        environment: q.env,
    };
    answer(journeys::Export::run(&state, &Caller::default(), input).await)
}

/// `GET /api/projects/{id}/mood`: `mood.get` (#1083, D-177), whether
/// the mood check is on and how it asks.
async fn mood_state(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = mood::GetInput { project: p.id };
    answer(mood::Get::run(&state, &Caller::default(), input).await)
}

/// The body of `PUT /api/projects/{id}/mood`.
#[derive(Deserialize)]
struct MoodBody {
    on: bool,
}

/// `PUT /api/projects/{id}/mood` (admin scope): `mood.set` (#1083,
/// D-177). It changes what the app's users see: an agent files it with
/// `request_approval` instead, and a person approves it.
async fn mood_set(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<MoodBody>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = mood::SetInput {
        project: p.id.clone(),
        on: b.on,
    };
    match mood::Set::run(&state, &Caller::default(), input).await {
        Ok(on) => {
            let d = if on { "on" } else { "off" };
            crate::privacy::audit(&state, &headers, Some(&p.id), "mood.set", d);
            Json(json!({ "on": on })).into_response()
        }
        Err(e) => failed(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_alert_change_keeps_what_it_does_not_name_and_refuses_unknown_fields() {
        let stored = alerts::Settings::default();
        let mut back = shown(&stored);
        back["cert"] = json!(!stored.cert);
        let s = merged(&stored, &back).unwrap();
        assert_ne!(s.cert, stored.cert);
        assert_eq!(s.down_wait, stored.down_wait);
        assert!(merged(&stored, &json!({ "nope": true })).is_err());
        assert!(merged(&stored, &json!({ "down_wait": "soon" })).is_err());
        // The alerts rules replaced (#1143): said, whatever the value.
        for old in alerts::REPLACED {
            for on in [true, false] {
                let gone = merged(&stored, &json!({ old: on, "down_wait": 5 }));
                assert!(gone.is_err_and(|m| m.contains("alert rules")), "{old}");
            }
        }
        // A webhook is an alert channel now (#800): said, not dropped.
        let moved = merged(&stored, &json!({ "webhook": "https://hooks.example/x" }));
        assert!(moved.is_err_and(|m| m.contains("alert-channels")));
    }
}
