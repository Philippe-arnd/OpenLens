//! People and data explorer (#222): a person's profile, a breakdown page,
//! and read-only SQL for admins. The page, export and REST adapters of the
//! engine's `explore.*` commands (#507, D-042), which hold the logic and
//! the SQL (`openlens_engine::commands::explore`).

use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use openlens_engine::churn::Quiet;
use openlens_engine::commands::explore::{self as cmd, FilteredInput};
use openlens_engine::commands::{Caller, Command, Error, Host};
use serde::Deserialize;

use crate::AppState;
use crate::api::FilterQuery;
use crate::auth;
use crate::web::html_page;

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
        crate::boards::board(&state, &p.id, &f, map.as_ref().map(|(m, v)| (m, *v))),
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

/// A result as CSV (RFC 4180 quoting; cells that a spreadsheet would run
/// as a formula are prefixed with `'`).
pub(crate) fn csv(res: &openlens_query::QueryResult) -> String {
    let cell = |s: &str| {
        let s = if s.starts_with(['=', '+', '-', '@']) {
            format!("'{s}")
        } else {
            s.to_owned()
        };
        if s.contains([',', '"', '\n', '\r']) {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s
        }
    };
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
        crate::boards::board(&state, &p.id, &f, map.as_ref().map(|(m, v)| (m, *v))),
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
        crate::boards::board(&state, &p.id, &f, map.as_ref().map(|(m, v)| (m, *v))),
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
        Ok((b, r)) => html_page(
            StatusCode::OK,
            openlens_ui::revenue(&info, &b, &f, r.as_ref()),
        ),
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
    let caller = Caller::default();
    let (b, c) = tokio::join!(
        crate::boards::board(&state, &p.id, &f, map.as_ref().map(|(m, v)| (m, *v))),
        cmd::Churn::run(&state, &caller, input)
    );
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

/// `GET /p/{id}/retention` (#619): the weekly cohorts the board computed
/// (`Board::retention`, the same numbers the board showed) and the
/// survival curve of the churn report, the shape of use (#1105) and the
/// app's rhythm (#1098).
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
    let shell = waiting(&p, "Retention", "Computing the cohorts…");
    // Streamed when slow (#686, D-073).
    crate::streamed::page(shell, async move {
        let map = crate::load_map(&state, &p.id).await;
        let input = cmd::ChurnInput {
            project: p.id.clone(),
            filters: Some(f.clone()),
            quiet: Quiet::default(),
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
        let (b, c, rhythm, shape) = tokio::join!(
            crate::boards::board(&state, &p.id, &f, map.as_ref().map(|(m, v)| (m, *v))),
            cmd::Churn::run(&state, &caller, input),
            openlens_engine::commands::usage::Rhythm::run(&state, &caller, of),
            openlens_engine::commands::usage::Shape::run(&state, &caller, shape)
        );
        let info = openlens_ui::ProjectInfo {
            id: &p.id,
            name: &p.name,
            key: &p.api_key,
        };
        match (b, c) {
            (Ok(b), Ok(c)) => html_page(
                StatusCode::OK,
                openlens_ui::retention(
                    &info,
                    &b,
                    &f,
                    &c,
                    rhythm.as_ref().ok(),
                    shape.as_ref().ok(),
                ),
            ),
            (Err(e), _) => cant_show(&e.to_string()),
            (_, Err(e)) => cant_show(&e.to_string()),
        }
    })
    .await
}

/// The shell of the page `title` of `p` with a waiting panel saying
/// `doing`, sent first when the page is slow (#686).
fn waiting(p: &openlens_meta::Project, title: &str, doing: &str) -> maud::Markup {
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    openlens_ui::waiting_shell(title, &info, doing, None)
}

/// Answers of the surveys shown on the map's `churn_event` (an exit
/// survey, #269).
async fn exit_answers(
    state: &AppState,
    project: &str,
    churn_event: Option<&str>,
) -> Vec<openlens_engine::SurveyResults> {
    let Some(ev) = churn_event else {
        return Vec::new();
    };
    let keys: Vec<String> = crate::surveys::load(state, project)
        .await
        .into_iter()
        .filter(|s| s.trigger == ev)
        .map(|s| s.key)
        .collect();
    if keys.is_empty() {
        return Vec::new();
    }
    crate::surveys::results(state, project)
        .await
        .into_iter()
        .filter(|r| keys.contains(&r.key))
        .collect()
}

/// Flags made from the quiet users (#269): how many of the treated and
/// of the held-out users were active in the last 7 days.
async fn audiences(state: &AppState, project: &str) -> Vec<openlens_ui::Audience> {
    let input = cmd::ProjectInput {
        project: project.to_owned(),
    };
    cmd::FlagAudiences::run(state, &Caller::default(), input)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|a| openlens_ui::Audience {
            flag: a.flag,
            enabled: a.enabled,
            treated: a.treated,
            treated_active: a.treated_active,
            held: a.held,
            held_active: a.held_active,
        })
        .collect()
}

/// The limits of the quiet users in a page's query or a form, as typed: an
/// empty box is no limit, and one that cannot be read or is out of range
/// is left out, so the page still shows.
#[derive(serde::Deserialize, Default)]
struct QuietQuery {
    #[serde(default)]
    idle_days: String,
    #[serde(default)]
    min_drop: String,
}

fn quiet_of(raw: &str) -> Quiet {
    let q: QuietQuery = serde_urlencoded::from_str(raw).unwrap_or_default();
    quiet_typed(&q.idle_days, &q.min_drop)
}

fn quiet_typed(idle_days: &str, min_drop: &str) -> Quiet {
    let days = |s: &str| s.trim().parse().ok().filter(|d| (0..=90).contains(d));
    Quiet {
        idle_days: days(idle_days),
        min_drop: days(min_drop),
    }
}

/// `GET /p/{id}/churn/quiet.csv` or `.json` (admins, #269), with the
/// page's `idle_days` and `min_drop`: the quiet users listed, for a CRM or
/// a mailing.
pub(crate) async fn quiet_export(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, file)): Path<(String, String)>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let input = cmd::ChurnInput {
        project: p.id.clone(),
        filters: None,
        quiet: quiet_of(&raw.unwrap_or_default()),
    };
    let Ok(c) = cmd::Churn::run(&state, &Caller::default(), input).await else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    crate::privacy::audit(
        &state,
        &headers,
        Some(&p.id),
        "churn.export",
        &format!("{} quiet users ({file})", c.quiet.len()),
    );
    let (body, mime) = match file.as_str() {
        "quiet.json" => (
            serde_json::to_string_pretty(&c.quiet).unwrap_or_default(),
            "application/json",
        ),
        "quiet.csv" => {
            let cell = |s: &str| {
                let s = if s.starts_with(['=', '+', '-', '@']) {
                    format!("'{s}")
                } else {
                    s.to_owned()
                };
                if s.contains([',', '"', '\n', '\r']) {
                    format!("\"{}\"", s.replace('"', "\"\""))
                } else {
                    s
                }
            };
            let mut s =
                String::from("distinct_id,role,last_day,idle_days,recent_days,before_days\n");
            for a in &c.quiet {
                s.push_str(&format!(
                    "{},{},{},{},{},{}\n",
                    cell(&a.distinct_id),
                    cell(a.role.as_deref().unwrap_or("")),
                    a.last_day,
                    a.idle_days,
                    a.recent_days,
                    a.before_days
                ));
            }
            (s, "text/csv; charset=utf-8")
        }
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let mut r = body.into_response();
    let h = r.headers_mut();
    if let Ok(v) = axum::http::HeaderValue::from_str(mime) {
        h.insert(axum::http::header::CONTENT_TYPE, v);
    }
    if let Ok(v) = axum::http::HeaderValue::from_str(&format!(
        "attachment; filename=\"openlens-{}-{file}\"",
        p.id
    )) {
        h.insert(axum::http::header::CONTENT_DISPOSITION, v);
    }
    r
}

#[derive(serde::Deserialize)]
pub(crate) struct AudienceForm {
    #[serde(default)]
    holdout: Option<u8>,
    #[serde(default)]
    idle_days: String,
    #[serde(default)]
    min_drop: String,
}

/// `POST /p/{id}/churn/audience` (admins, #269): a flag, off, listing the
/// quiet users the form's limits keep, with a control group, for a win-back nudge behind
/// `openlens.isEnabled(key)`.
pub(crate) async fn make_audience(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::Form(form): axum::extract::Form<AudienceForm>,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found("No such project.");
    };
    let input = cmd::MakeAudienceInput {
        project: p.id.clone(),
        holdout: form.holdout,
        quiet: quiet_typed(&form.idle_days, &form.min_drop),
    };
    let key = match cmd::MakeAudience::run(&state, &Caller::default(), input).await {
        Ok(made) => made.key,
        Err(Error::NotFound) => return not_found("No such project."),
        Err(Error::Unavailable(e)) => return not_found(&e),
        Err(Error::Invalid(e)) => {
            return html_page(
                StatusCode::BAD_REQUEST,
                openlens_ui::message("Nobody to list", &e),
            );
        }
        Err(Error::Storage(e)) => {
            return html_page(
                StatusCode::BAD_REQUEST,
                openlens_ui::message("Can't make it", &e),
            );
        }
    };
    crate::privacy::audit(&state, &headers, Some(&p.id), "flag.save", &key);
    Redirect::to(&format!("/p/{}/flags-edit?key={key}", p.id)).into_response()
}

/// `GET /api/projects/{id}/churn[?idle_days=][&min_drop=]` (bearer): the
/// same report as JSON.
pub(crate) async fn api_churn(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::Query(quiet): axum::extract::Query<Quiet>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let input = cmd::ChurnInput {
        project: id,
        filters: None,
        quiet,
    };
    match cmd::Churn::run(&state, &Caller::default(), input).await {
        Ok(c) => axum::Json(c).into_response(),
        Err(Error::NotFound) => crate::apierr::json(StatusCode::NOT_FOUND, "unknown project"),
        Err(e) => crate::apierr::json(StatusCode::BAD_REQUEST, e.to_string()),
    }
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
    let shell = waiting(&p, "Audience", "Computing the audience…");
    // Streamed when slow (#686, D-073).
    crate::streamed::page(shell, async move {
        let map = crate::load_map(&state, &p.id).await;
        let caller = Caller::default();
        let (b, a, accounts) = tokio::join!(
            crate::boards::board(&state, &p.id, &f, map.as_ref().map(|(m, v)| (m, *v))),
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
    let shell = waiting(&p, "Feature flow", "Computing the flow…");
    // Streamed when slow (#686, D-073).
    crate::streamed::page(shell, async move {
        let map = crate::load_map(&state, &p.id).await;
        let caller = Caller::default();
        let (b, flow) = tokio::join!(
            crate::boards::board(&state, &p.id, &f, map.as_ref().map(|(m, v)| (m, *v))),
            cmd::Flows::run(&state, &caller, flows_input(&p, &f, &q))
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
                openlens_ui::flows(
                    &info,
                    &b,
                    &f,
                    &flow,
                    &features,
                    fq.from.as_deref(),
                    fq.to_success,
                ),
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
        .filter(|(k, _)| ["env", "role", "release", "internal"].contains(&k.as_str()))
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
