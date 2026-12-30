//! The quiet users of the Churn page (#269, D-217): the limits the caller
//! gives, the export, the flag made from them and the report as JSON.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use openlens_engine::churn::Quiet;
use openlens_engine::commands::explore as cmd;
use openlens_engine::commands::{Caller, Command, Error};
use openlens_ui::FormErrors;

use super::{not_found, project};
use crate::AppState;
use crate::api::FilterQuery;
use crate::auth;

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

pub(super) fn quiet_of(raw: &str) -> Quiet {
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
/// page's `idle_days`, `min_drop` and filters: the quiet users listed, for
/// a CRM or a mailing.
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
    let raw = raw.unwrap_or_default();
    let Ok(q) = serde_urlencoded::from_str::<FilterQuery>(&raw) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let input = cmd::ChurnInput {
        project: p.id.clone(),
        filters: Some(q.filters(&auth::tz_for(&state, &headers))),
        quiet: quiet_of(&raw),
    };
    let Ok(quiet) = cmd::quiet_people(&state, input).await else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    crate::privacy::audit(
        &state,
        &headers,
        Some(&p.id),
        "churn.export",
        &format!("{} quiet users ({file})", quiet.len()),
    );
    let (body, mime) = match file.as_str() {
        "quiet.json" => (
            serde_json::to_string_pretty(&quiet).unwrap_or_default(),
            "application/json",
        ),
        "quiet.csv" => {
            let cell = super::sql::csv_cell;
            let mut s =
                String::from("distinct_id,role,last_day,idle_days,recent_days,before_days\n");
            for a in &quiet {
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
    #[serde(flatten)]
    f: FilterQuery,
    #[serde(default)]
    holdout: String,
    #[serde(default)]
    idle_days: String,
    #[serde(default)]
    min_drop: String,
}

/// `POST /p/{id}/churn/audience` (admins, #269): a flag, off, listing the
/// quiet users the form's limits keep, with a control group, for a win-back nudge behind
/// `openlens.isEnabled(key)`. Refused, the page comes back with the dialog
/// open and the reason inside.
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
    let filters = form.f.filters(&auth::tz_for(&state, &headers));
    let quiet = quiet_typed(&form.idle_days, &form.min_drop);
    let field = openlens_ui::HOLDOUT_FIELD;
    let typed = form.holdout.trim();
    let made = match typed.parse::<u8>().ok().filter(|share| *share <= 50) {
        None if !typed.is_empty() => {
            Err(FormErrors::field(field, "Give a share between 0 and 50."))
        }
        holdout => {
            let input = cmd::MakeAudienceInput {
                project: p.id.clone(),
                holdout,
                quiet,
                filters: Some(filters.clone()),
            };
            match cmd::MakeAudience::run(&state, &Caller::default(), input).await {
                Ok(made) => Ok(made),
                Err(Error::NotFound) => return not_found("No such project."),
                Err(Error::Unavailable(e)) => return not_found(&e),
                Err(Error::Invalid(e) | Error::Storage(e)) => Err(FormErrors::form(&e)),
            }
        }
    };
    let made = match made {
        Ok(made) => made,
        Err(errors) => {
            let asked = super::churn::Asked {
                quiet,
                admin: true,
                flag_errors: errors.keep(field, typed),
            };
            return super::churn::content(state, p, filters, asked).await;
        }
    };
    crate::privacy::audit(&state, &headers, Some(&p.id), "flag.save", &made.said);
    Redirect::to(&format!("/p/{}/flags-edit?key={}", p.id, made.key)).into_response()
}

/// `GET /api/projects/{id}/churn[?idle_days=][&min_drop=]` with the page's
/// filters (bearer): the same report as JSON.
pub(crate) async fn api_churn(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::Query(quiet): axum::extract::Query<Quiet>,
    axum::extract::Query(f): axum::extract::Query<FilterQuery>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let input = cmd::ChurnInput {
        project: id,
        filters: Some(f.filters("UTC")),
        quiet,
    };
    match cmd::Churn::run(&state, &Caller::default(), input).await {
        Ok(c) => axum::Json(c).into_response(),
        Err(Error::NotFound) => crate::apierr::json(StatusCode::NOT_FOUND, "unknown project"),
        Err(e) => crate::apierr::json(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_formula_behind_a_tab_or_a_carriage_return_is_text() {
        let cell = super::super::sql::csv_cell;
        assert_eq!(cell("=1+1"), "'=1+1");
        assert_eq!(cell("\t=1+1"), "'\t=1+1");
        assert_eq!(cell("\r=1+1"), "\"'\r=1+1\"");
        assert_eq!(cell("ana"), "ana");
    }
}
