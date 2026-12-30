//! People and data explorer (#222): a person's profile, a breakdown page,
//! and read-only SQL for admins. The page, export and REST adapters of the
//! engine's `explore.*` commands (#507, D-042), which hold the logic and
//! the SQL (`openlens_engine::commands::explore`).

use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use openlens_engine::commands::explore::{self as cmd, FilteredInput};
use openlens_engine::commands::{Caller, Command, Error, Host};
use serde::Deserialize;

use crate::AppState;
use crate::api::FilterQuery;
use crate::auth;
use crate::web::html_page;

mod quiet;

use quiet::quiet_of;
pub(crate) use quiet::{api_churn, make_audience, quiet_export};

async fn project(state: &AppState, id: &str) -> Option<openlens_meta::Project> {
    state.project(id).await
}

/// The input of a report over `f`.
fn filtered(p: &openlens_meta::Project, f: &openlens_engine::Filters) -> FilteredInput {
    FilteredInput {
        project: p.id.clone(),
        filters: f.clone(),
    }
}

/// The options of a page's filter bar, for a page that reads nothing else
/// from the board: computing one only for them cost the page a whole board
/// (its fixed windows are not those the board page keeps in the cache).
async fn filter_bar(
    state: &AppState,
    project: &str,
    f: &openlens_engine::Filters,
    map: Option<&openlens_featuremap::FeatureMap>,
) -> openlens_engine::Result<openlens_engine::Board> {
    let mut b = openlens_engine::filter_options(&state.query, project, f, map).await?;
    crate::environments::offer(state, project, &mut b, &f.environment).await;
    Ok(b)
}

/// The value of a page's `block`, none when it could not be read: the page
/// says so in its place and shows the others (#1198). Why is in the log.
fn block<T, E: std::fmt::Display>(project: &str, block: &str, r: Result<T, E>) -> Option<T> {
    r.inspect_err(|err| tracing::warn!(project, block, %err, "page block not read"))
        .ok()
}

/// The page shown when a report cannot be computed.
fn cant_show(e: &str) -> Response {
    html_page(
        StatusCode::BAD_REQUEST,
        openlens_ui::message("Can't show that", e),
    )
}

fn not_found(what: &str) -> Response {
    html_page(
        StatusCode::NOT_FOUND,
        openlens_ui::message("Not found", what),
    )
}

/// `?confirm=<action>`: the destructive action whose dialog the page
/// opens (#545). Only the known names count; anything else is ignored.
/// With `&item=<id>`, the action is on one row of a list page (#681).
#[derive(Deserialize, Default)]
pub(crate) struct ConfirmQuery {
    #[serde(default)]
    confirm: Option<String>,
    #[serde(default)]
    item: Option<String>,
}

impl ConfirmQuery {
    pub(crate) fn action(&self) -> Option<openlens_ui::Confirm> {
        openlens_ui::Confirm::parse(self.confirm.as_deref())
    }

    /// The row action asked to confirm, if any.
    pub(crate) fn pending(&self) -> Option<openlens_ui::Pending> {
        openlens_ui::Pending::parse(self.confirm.as_deref(), self.item.as_deref())
    }
}

/// The field of a destructive form whose dialog asks to type the
/// action's own name (`delete`, `remove`, `revoke`, `rotate`, #681).
#[derive(Deserialize, Default)]
pub(crate) struct TypedConfirm {
    #[serde(default)]
    confirm: String,
}

impl TypedConfirm {
    /// `None` when `action`'s name was typed; otherwise the refusal: a
    /// destructive form acts only once confirmed in its dialog.
    pub(crate) fn refused(&self, action: openlens_ui::Confirm, what: &str) -> Option<Response> {
        (!action.typed(&self.confirm)).then(|| {
            html_page(
                StatusCode::BAD_REQUEST,
                openlens_ui::message(
                    "Not confirmed",
                    &format!("Type {} in the confirmation to {what}.", action.as_str()),
                ),
            )
        })
    }
}

/// `GET /p/{id}/people/{distinct_id}` (`?confirm=forget`: the dialog that
/// forgets them; the POST still checks the typed id).
pub(crate) async fn person(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, who)): Path<(String, String)>,
    Query(q): Query<ConfirmQuery>,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found("No such project.");
    };
    let input = cmd::PersonInput {
        project: p.id.clone(),
        distinct_id: who.clone(),
    };
    // Their answers to the mood check are read for an admin only (#1120).
    let admin = auth::viewer(&state, &headers).is_some_and(|v| v.admin);
    let caller = Caller {
        detail: admin,
        ..Caller::default()
    };
    let mut prof = match cmd::GetPerson::run(&state, &caller, input).await {
        Ok(prof) => prof,
        Err(Error::NotFound) => return not_found("No such project."),
        Err(e) => return not_found(&e.to_string()),
    };
    // Their events link a replay only where a recording exists (#1040),
    // including one made while they were still anonymous.
    crate::replay::keep_recorded(&state, &p.id, &mut prof.events, |e| &mut e.session_id).await;
    let tz = auth::tz_for(&state, &headers);
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    html_page(
        StatusCode::OK,
        openlens_ui::person(
            &info,
            openlens_ui::PersonPage {
                who: &who,
                person: prof.person.as_ref(),
                roles: &prof.roles,
                replays: &prof.replays,
                events: &prof.events,
                plans: &prof.plans,
                story: prof.story.as_ref(),
                mood: &prof.mood,
            },
            &tz,
            admin,
            q.action(),
        ),
    )
}

#[derive(Deserialize)]
pub(crate) struct BreakdownQuery {
    #[serde(flatten)]
    f: FilterQuery,
    by: Option<String>,
}

/// `GET /p/{id}/breakdown?by=role|plan|account|environment|release|page|feature`.
pub(crate) async fn breakdown(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found("No such project.");
    };
    let Ok(q) = serde_urlencoded::from_str::<BreakdownQuery>(&raw.unwrap_or_default()) else {
        return not_found("Unreadable filters.");
    };
    let by = q.by.unwrap_or_else(|| "role".into());
    let f = q.f.filters(&auth::tz_for(&state, &headers));
    let map = crate::load_map(&state, &p.id).await;
    let input = cmd::BreakdownInput {
        project: p.id.clone(),
        filters: f.clone(),
        by: by.clone(),
    };
    let caller = Caller::default();
    let (b, rows) = tokio::join!(
        filter_bar(&state, &p.id, &f, map.as_ref().map(|(m, _)| m)),
        cmd::Breakdown::run(&state, &caller, input)
    );
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    match (b, rows) {
        (Ok(b), Ok(rows)) => html_page(
            StatusCode::OK,
            openlens_ui::breakdown(&info, &b, &f, &by, &rows),
        ),
        (Err(e), _) => cant_show(&e.to_string()),
        (_, Err(e)) => cant_show(&e.to_string()),
    }
}

/// `GET /p/{id}/sql`: the query box and the schema (admins).
pub(crate) async fn sql_page(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found("No such project.");
    };
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    html_page(
        StatusCode::OK,
        openlens_ui::sql(&info, cmd::DEFAULT_SQL, None, None),
    )
}

#[derive(Deserialize)]
pub(crate) struct SqlForm {
    sql: String,
    #[serde(default)]
    format: String,
}

/// `POST /p/{id}/sql`: run it (read-only, the API's limits); `format=csv`
/// downloads the result.
pub(crate) async fn sql_run(
    _: crate::access::ProjectWrite,
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Form(f): Form<SqlForm>,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found("No such project.");
    };
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let input = cmd::SqlInput {
        project: p.id.clone(),
        sql: f.sql.clone(),
    };
    match cmd::Sql::run(&state, &Caller::default(), input).await {
        Ok(res) if f.format == "csv" => {
            let mut r = csv(&res).into_response();
            let h = r.headers_mut();
            h.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/csv; charset=utf-8"),
            );
            if let Ok(v) =
                HeaderValue::from_str(&format!("attachment; filename=\"{}-query.csv\"", p.id))
            {
                h.insert(header::CONTENT_DISPOSITION, v);
            }
            r
        }
        Ok(res) => html_page(
            StatusCode::OK,
            openlens_ui::sql(&info, &f.sql, Some(&res), None),
        ),
        Err(e) => html_page(
            StatusCode::BAD_REQUEST,
            openlens_ui::sql(&info, &f.sql, None, Some(&e.to_string())),
        ),
    }
}

/// A text as a CSV cell (RFC 4180 quoting). One that a spreadsheet would run
/// as a formula is prefixed with `'`, also behind a leading tab or carriage
/// return, which some of them skip.
fn csv_cell(s: &str) -> String {
    let s = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{s}")
    } else {
        s.to_owned()
    };
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

/// A result as CSV, its texts through [`csv_cell`].
pub(crate) fn csv(res: &openlens_query::QueryResult) -> String {
    let cell = csv_cell;
    let mut out = res
        .columns
        .iter()
        .map(|c| cell(c))
        .collect::<Vec<_>>()
        .join(",");
    out.push('\n');
    for row in &res.rows {
        let line = res
            .columns
            .iter()
            .map(|c| match row.get(c) {
                None | Some(serde_json::Value::Null) => String::new(),
                Some(serde_json::Value::String(s)) => cell(s),
                // A number is never a formula: `-3` stays one.
                Some(serde_json::Value::Number(n)) => n.to_string(),
                Some(v) => cell(&v.to_string()),
            })
            .collect::<Vec<_>>()
            .join(",");
        out.push_str(&line);
        out.push('\n');
    }
    out
}

#[derive(Deserialize)]
pub(crate) struct AcqParams {
    #[serde(flatten)]
    f: FilterQuery,
    by: Option<String>,
    touch: Option<String>,
}

/// `GET /p/{id}/acquisition?by=channel|source|campaign|referrer&touch=first|last` (#226).
pub(crate) async fn acquisition(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found("No such project.");
    };
    let Ok(q) = serde_urlencoded::from_str::<AcqParams>(&raw.unwrap_or_default()) else {
        return not_found("Unreadable filters.");
    };
    let f = q.f.filters(&auth::tz_for(&state, &headers));
    let map = crate::load_map(&state, &p.id).await;
    let input = cmd::AcquisitionInput {
        project: p.id.clone(),
        filters: f.clone(),
        by: q.by,
        touch: q.touch,
    };
    let caller = Caller::default();
    let (b, a) = tokio::join!(
        filter_bar(&state, &p.id, &f, map.as_ref().map(|(m, _)| m)),
        cmd::GetAcquisition::run(&state, &caller, input)
    );
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    match (b, a) {
        (Ok(b), Ok(a)) => html_page(
            StatusCode::OK,
            openlens_ui::acquisition(&info, &b, &f, &a.rows, a.by, a.last),
        ),
        (Err(e), _) => cant_show(&e.to_string()),
        (_, Err(e)) => cant_show(&e.to_string()),
    }
}

/// `GET /p/{id}/forms` (#232).
pub(crate) async fn forms(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found("No such project.");
    };
    let Ok(q) = serde_urlencoded::from_str::<FilterQuery>(&raw.unwrap_or_default()) else {
        return not_found("Unreadable filters.");
    };
    let f = q.filters(&auth::tz_for(&state, &headers));
    let map = crate::load_map(&state, &p.id).await;
    let caller = Caller::default();
    let (b, list) = tokio::join!(
        filter_bar(&state, &p.id, &f, map.as_ref().map(|(m, _)| m)),
        cmd::Forms::run(&state, &caller, filtered(&p, &f))
    );
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    match (b, list) {
        (Ok(b), Ok(mut list)) => {
            // "Replay a session that gave up" only when it was recorded (#1040).
            crate::replay::keep_recorded(&state, &p.id, &mut list, |x| &mut x.abandoned_session)
                .await;
            html_page(StatusCode::OK, openlens_ui::forms(&info, &b, &f, &list))
        }
        (Err(e), _) => cant_show(&e.to_string()),
        (_, Err(e)) => cant_show(&e.to_string()),
    }
}

/// `GET /p/{id}/revenue` (#231).
pub(crate) async fn revenue(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found("No such project.");
    };
    let Ok(q) = serde_urlencoded::from_str::<FilterQuery>(&raw.unwrap_or_default()) else {
        return not_found("Unreadable filters.");
    };
    let f = q.filters(&auth::tz_for(&state, &headers));
    let map = crate::load_map(&state, &p.id).await;
    let found =
        crate::boards::with_revenue(&state, &p.id, &f, map.as_ref().map(|(m, v)| (m, *v))).await;
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let found = found
        .map_err(|e| e.to_string())
        .and_then(|(b, r)| Ok((b, r?)));
    match found {
        Ok((b, r)) => {
            // Shown only when a subscription paid (#1102).
            let rec = crate::subscriptions::of_project(&state, &p.id, &f.environment).await;
            html_page(
                StatusCode::OK,
                openlens_ui::revenue(&info, &b, &f, r.as_ref(), rec.as_ref()),
            )
        }
        Err(e) => html_page(
            StatusCode::BAD_REQUEST,
            openlens_ui::message("Can't show that", &e),
        ),
    }
}

/// `GET /p/{id}/churn` (#247).
pub(crate) async fn churn(
    crate::access::Signed(viewer): crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found("No such project.");
    };
    let raw = raw.unwrap_or_default();
    let Ok(q) = serde_urlencoded::from_str::<FilterQuery>(&raw) else {
        return not_found("Unreadable filters.");
    };
    let f = q.filters(&auth::tz_for(&state, &headers));
    let map = crate::load_map(&state, &p.id).await;
    let input = cmd::ChurnInput {
        project: p.id.clone(),
        filters: Some(f.clone()),
        quiet: quiet_of(&raw),
    };
    let (b, c) = tokio::join!(
        filter_bar(&state, &p.id, &f, map.as_ref().map(|(m, _)| m)),
        cmd::churn_at_once(&state, input)
    );
    let c = c.map(|(report, start)| {
        if start {
            let map = map.as_ref().map(|(m, _)| m.clone());
            crate::churn_daily::start(&state, p.id.clone(), map, f.clone());
        }
        report
    });
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let churn_event = map.as_ref().and_then(|(m, _)| m.churn_event.clone());
    let extras = openlens_ui::ChurnExtras {
        admin: viewer.admin,
        exit: exit_answers(&state, &p.id, churn_event.as_deref()).await,
        audiences: audiences(&state, &p.id).await,
        churn_event,
    };
    match (b, c) {
        (Ok(b), Ok(c)) => html_page(
            StatusCode::OK,
            openlens_ui::churn(&info, &b, &f, &c, &extras),
        ),
        (Err(e), _) => cant_show(&e.to_string()),
        (_, Err(e)) => cant_show(&e.to_string()),
    }
}

/// `GET /p/{id}/retention` (#619): the weekly cohorts, as the whole board
/// gives them, the survival curve, as in the churn report, the shape of use
/// (#1105) and the app's rhythm (#1098). One that cannot be read leaves the
/// others on the page (#1198).
pub(crate) async fn retention(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found("No such project.");
    };
    let Ok(q) = serde_urlencoded::from_str::<FilterQuery>(&raw.unwrap_or_default()) else {
        return not_found("Unreadable filters.");
    };
    let f = q.filters(&auth::tz_for(&state, &headers));
    let shell = waiting(
        &p,
        "Retention",
        "Computing the cohorts…",
        &bar_of(&f, "/retention", &[]),
    );
    // Streamed when slow (#686, D-073).
    crate::streamed::page(shell, async move {
        let map = crate::load_map(&state, &p.id).await;
        // 90 days of people, on a page that already shows it is working: as
        // patient as a board (D-267).
        let state = AppState {
            query: state.query.patient(),
            ..state
        };
        let caller = Caller::default();
        let of = openlens_engine::commands::views::FilteredInput {
            project: p.id.clone(),
            filters: f.clone(),
        };
        let shape = openlens_engine::commands::usage::ShapeInput {
            project: p.id.clone(),
            filters: f.clone(),
            feature: None,
            account: None,
            period: None,
        };
        let m = map.as_ref().map(|(m, v)| (m, *v));
        let (b, cohorts, stay, rhythm, shape) = tokio::join!(
            filter_bar(&state, &p.id, &f, m.map(|(m, _)| m)),
            openlens_engine::retention_cohorts(&state.query, &p.id, &f, m),
            openlens_engine::churn::stay(&state.query, &p.id, m.map(|(m, _)| m), &f),
            openlens_engine::commands::usage::Rhythm::run(&state, &caller, of),
            openlens_engine::commands::usage::Shape::run(&state, &caller, shape)
        );
        let b = match b {
            Ok(b) => b,
            Err(e) => return cant_show(&e.to_string()),
        };
        let info = openlens_ui::ProjectInfo {
            id: &p.id,
            name: &p.name,
            key: &p.api_key,
        };
        html_page(
            StatusCode::OK,
            openlens_ui::retention(
                &info,
                &b,
                &f,
                block(&p.id, "cohorts", cohorts).as_deref(),
                block(&p.id, "survival", stay).as_ref(),
                block(&p.id, "rhythm", rhythm).as_ref(),
                block(&p.id, "shape", shape).as_ref(),
            ),
        )
    })
    .await
}

/// The filter bar of the shell of a page at `path`, with its own query.
fn bar_of<'a>(
    filters: &'a openlens_engine::Filters,
    path: &'a str,
    page: &'a [(&'a str, &'a str)],
) -> openlens_ui::ShellFilters<'a> {
    openlens_ui::ShellFilters {
        filters,
        path,
        page,
        with_period: false,
    }
}

/// The shell of the page `title` of `p` with a waiting panel saying
/// `doing`, sent first when the page is slow (#686).
fn waiting(
    p: &openlens_meta::Project,
    title: &str,
    doing: &str,
    bar: &openlens_ui::ShellFilters<'_>,
) -> maud::Markup {
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    openlens_ui::waiting_shell(title, &info, doing, None, bar)
}

/// Answers of the surveys shown on the map's `churn_event` (an exit
/// survey, #269); none when they, or the surveys, could not be read.
async fn exit_answers(
    state: &AppState,
    project: &str,
    churn_event: Option<&str>,
) -> Option<Vec<openlens_engine::SurveyResults>> {
    let Some(ev) = churn_event else {
        return Some(Vec::new());
    };
    let unread = |err: &String| {
        tracing::warn!(project, %err, "the answers of the exit survey could not be read");
    };
    let surveys = crate::surveys::read(state, project).await;
    let keys: Vec<String> = surveys
        .inspect_err(unread)
        .ok()?
        .into_iter()
        .filter(|s| s.trigger == ev)
        .map(|s| s.key)
        .collect();
    if keys.is_empty() {
        return Some(Vec::new());
    }
    let mut answers = crate::surveys::results(state, project)
        .await
        .inspect_err(unread)
        .ok()?;
    answers.retain(|r| keys.contains(&r.key));
    // One that nobody answered is there all the same.
    for key in keys {
        if !answers.iter().any(|r| r.key == key) {
            answers.push(openlens_engine::SurveyResults {
                key,
                ..Default::default()
            });
        }
    }
    Some(answers)
}

/// Flags made from the quiet users (#269): how many of the treated and
/// of the held-out users were active in the last 7 days; none when that
/// could not be read.
async fn audiences(state: &AppState, project: &str) -> Option<Vec<openlens_ui::Audience>> {
    let input = cmd::FlagAudiencesInput {
        project: project.to_owned(),
        filters: None,
    };
    let read = cmd::FlagAudiences::run(state, &Caller::default(), input).await;
    let shown = block(project, "win-back flags", read)?
        .into_iter()
        .map(|a| openlens_ui::Audience {
            flag: a.flag,
            enabled: a.enabled,
            treated: a.treated,
            treated_active: a.treated_active,
            held: a.held,
            held_active: a.held_active,
        })
        .collect();
    Some(shown)
}

/// `GET /api/projects/{id}/vitals` (#408): every Web Vital explained, for
/// agents (the `vitals` MCP tool).
pub(crate) async fn api_vitals(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::Query(q): axum::extract::Query<crate::api::FilterQuery>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let Some(p) = project(&state, &id).await else {
        return crate::apierr::json(StatusCode::NOT_FOUND, "unknown project");
    };
    let f = q.filters("UTC");
    match cmd::Vitals::run(&state, &Caller::default(), filtered(&p, &f)).await {
        Ok(v) => axum::Json(serde_json::json!({ "filters": f, "vitals": v })).into_response(),
        Err(Error::NotFound) => crate::apierr::json(StatusCode::NOT_FOUND, "unknown project"),
        Err(e) => crate::apierr::json(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

#[derive(serde::Deserialize)]
struct AccountsSort {
    #[serde(default)]
    accounts_sort: Option<String>,
}

/// `GET /p/{id}/audience` (#225).
pub(crate) async fn audience(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found("No such project.");
    };
    let raw = raw.unwrap_or_default();
    let Ok(q) = serde_urlencoded::from_str::<FilterQuery>(&raw) else {
        return not_found("Unreadable filters.");
    };
    // The column the accounts are sorted by (#1147).
    let sort = serde_urlencoded::from_str::<AccountsSort>(&raw)
        .ok()
        .and_then(|s| s.accounts_sort);
    crate::audience::init(&state.data_dir);
    let f = q.filters(&auth::tz_for(&state, &headers));
    let shell = waiting(
        &p,
        "Audience",
        "Computing the audience…",
        &bar_of(&f, "/audience", &[]),
    );
    // Streamed when slow (#686, D-073).
    crate::streamed::page(shell, async move {
        let map = crate::load_map(&state, &p.id).await;
        let caller = Caller::default();
        let (b, a, accounts) = tokio::join!(
            filter_bar(&state, &p.id, &f, map.as_ref().map(|(m, _)| m)),
            cmd::GetAudience::run(&state, &caller, filtered(&p, &f)),
            // Account health, shown when the app sends `account` (#719).
            crate::accounts::of_project(&state, &p.id, &f.environment, sort.as_deref())
        );
        let info = openlens_ui::ProjectInfo {
            id: &p.id,
            name: &p.name,
            key: &p.api_key,
        };
        match (b, a) {
            (Ok(b), Ok(a)) => html_page(
                StatusCode::OK,
                openlens_ui::audience(
                    &info,
                    &b,
                    &f,
                    &a,
                    crate::audience::has_geo(),
                    accounts.as_ref(),
                ),
            ),
            (Err(e), _) => cant_show(&e.to_string()),
            (_, Err(e)) => cant_show(&e.to_string()),
        }
    })
    .await
}

#[derive(Deserialize)]
pub(crate) struct FlowParams {
    #[serde(flatten)]
    f: FilterQuery,
    from: Option<String>,
    to: Option<String>,
}

fn flows_input(
    p: &openlens_meta::Project,
    f: &openlens_engine::Filters,
    q: &FlowParams,
) -> cmd::FlowsInput {
    cmd::FlowsInput {
        project: p.id.clone(),
        filters: f.clone(),
        from: q.from.clone(),
        to: q.to.clone(),
    }
}

/// `GET /p/{id}/flows[?from=<feature>|to=success]` (#224).
pub(crate) async fn flows(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found("No such project.");
    };
    let Ok(q) = serde_urlencoded::from_str::<FlowParams>(&raw.unwrap_or_default()) else {
        return not_found("Unreadable filters.");
    };
    let f = q.f.filters(&auth::tz_for(&state, &headers));
    let fq = cmd::flow_query(q.from.as_deref(), q.to.as_deref());
    // The view asked for, as the page keeps it.
    let view: Vec<(&str, &str)> = fq
        .from
        .as_deref()
        .map(|k| ("from", k))
        .into_iter()
        .chain(fq.to_success.then_some(("to", "success")))
        .collect();
    let bar = bar_of(&f, "/flows", &view);
    let shell = waiting(&p, "Feature flow", "Computing the flow…", &bar);
    // Streamed when slow (#686, D-073).
    crate::streamed::page(shell, async move {
        let map = crate::load_map(&state, &p.id).await;
        let m = map.as_ref().map(|(m, v)| (m, *v));
        let caller = Caller::default();
        // The paths of the *Paths to success* view, under its flow: one that
        // cannot be read leaves the flow on the page (#1198).
        let paths = async {
            if !fq.to_success {
                return None;
            }
            let paths = openlens_engine::paths_to_success(&state.query, &p.id, &f, m).await;
            block(&p.id, "paths to success", paths)
        };
        let (b, flow, paths) = tokio::join!(
            filter_bar(&state, &p.id, &f, m.map(|(m, _)| m)),
            cmd::Flows::run(&state, &caller, flows_input(&p, &f, &q)),
            paths
        );
        let features: Vec<(String, String)> = map
            .as_ref()
            .map(|(m, _)| {
                m.features
                    .iter()
                    .map(|x| (x.key.clone(), x.name.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let info = openlens_ui::ProjectInfo {
            id: &p.id,
            name: &p.name,
            key: &p.api_key,
        };
        match (b, flow) {
            (Ok(b), Ok(flow)) => html_page(
                StatusCode::OK,
                openlens_ui::flows(&info, &b, &f, &flow, &features, &fq, paths.as_deref()),
            ),
            (Err(e), _) => cant_show(&e.to_string()),
            (_, Err(e)) => cant_show(&e.to_string()),
        }
    })
    .await
}

/// `GET /api/projects/{id}/flows[?from=&to=success]` (bearer): the same
/// flow as JSON, for the CLI and agents.
pub(crate) async fn api_flows(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let Some(p) = project(&state, &id).await else {
        return crate::apierr::json(StatusCode::NOT_FOUND, "unknown project");
    };
    let Ok(q) = serde_urlencoded::from_str::<FlowParams>(&raw.unwrap_or_default()) else {
        return crate::apierr::json(StatusCode::BAD_REQUEST, "bad query");
    };
    let f = q.f.filters("UTC");
    match cmd::Flows::run(&state, &Caller::default(), flows_input(&p, &f, &q)).await {
        Ok(flow) => axum::Json(flow).into_response(),
        Err(Error::NotFound) => crate::apierr::json(StatusCode::NOT_FOUND, "unknown project"),
        Err(e) => crate::apierr::json(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

/// `GET /p/{id}/live` (#228).
pub(crate) async fn live(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found("No such project.");
    };
    let raw = raw.unwrap_or_default();
    let Ok(q) = serde_urlencoded::from_str::<FilterQuery>(&raw) else {
        return not_found("Unreadable filters.");
    };
    let f = q.filters(&auth::tz_for(&state, &headers));
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    // Keep the filters across refreshes (re-encoded, so nothing else rides along).
    let keep = serde_urlencoded::from_str::<Vec<(String, String)>>(&raw)
        .unwrap_or_default()
        .into_iter()
        .filter(|(k, _)| ["env", "role", "release", "internal", "tz"].contains(&k.as_str()))
        .collect::<Vec<_>>();
    let query = if keep.is_empty() {
        String::new()
    } else {
        format!(
            "?{}",
            serde_urlencoded::to_string(&keep).unwrap_or_default()
        )
    };
    match cmd::GetLive::run(&state, &Caller::default(), filtered(&p, &f)).await {
        Ok(mut l) => {
            crate::replay::keep_recorded(&state, &p.id, &mut l.events, |r| &mut r.session_id).await;
            let mut r = html_page(StatusCode::OK, openlens_ui::live(&info, &f, &l));
            if let Ok(v) = HeaderValue::from_str(&format!("10;url=/p/{}/live{query}", p.id)) {
                r.headers_mut().insert(header::REFRESH, v);
            }
            r
        }
        Err(e) => cant_show(&e.to_string()),
    }
}
