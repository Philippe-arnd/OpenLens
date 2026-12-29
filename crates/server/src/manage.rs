//! Create, edit and delete flags and surveys from the dashboard (#220),
//! with the same validation as the API and CLI (the models check
//! themselves). Admin-only: the access layer refuses other POSTs.

use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use openlens_engine::commands::flags as flags_cmd;
use openlens_flags::Flag;
use openlens_flags::survey::{Survey, Target};
use serde::Deserialize;

use crate::AppState;
use crate::web::html_page;

fn list(s: &str) -> Vec<String> {
    s.split(',')
        .map(|x| x.trim().to_owned())
        .filter(|x| !x.is_empty())
        .collect()
}

async fn project(state: &AppState, id: &str) -> Option<openlens_meta::Project> {
    let meta = state.meta.clone();
    let id = id.to_owned();
    tokio::task::spawn_blocking(move || meta.project(&id))
        .await
        .ok()?
        .ok()?
}

#[derive(Deserialize, Default)]
pub(crate) struct KeyQuery {
    #[serde(default)]
    key: Option<String>,
    /// `?confirm=delete` opens the deletion's dialog (#545).
    #[serde(default)]
    confirm: Option<String>,
}

/// Run a deletion off the async threads: whether there was something to
/// delete, or why it is still there.
async fn deleted(
    task: impl FnOnce() -> openlens_meta::Result<bool> + Send + 'static,
) -> Result<bool, String> {
    tokio::task::spawn_blocking(task)
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// The page when the store refused a deletion.
fn not_deleted(text: &str) -> Response {
    html_page(
        StatusCode::INTERNAL_SERVER_ERROR,
        openlens_ui::message("Not deleted", text),
    )
}

fn not_found() -> Response {
    html_page(
        StatusCode::NOT_FOUND,
        openlens_ui::message("Not found", "No such project."),
    )
}

/// May whoever asks change flags and surveys: an admin or an App
/// maintainer, as `access::ProjectWire` says of the POSTs.
fn may_change(state: &AppState, headers: &axum::http::HeaderMap) -> bool {
    crate::auth::viewer(state, headers).is_some_and(|v| v.can_wire())
}

/// `GET /p/{id}/flags-edit?key=` (no key: a new flag).
pub(crate) async fn flag_page(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<KeyQuery>,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found();
    };
    let flags = match crate::flags::read(&state, &p.id).await {
        Ok(f) => f,
        Err(e) => return crate::flags::unread(&e),
    };
    let current = q
        .key
        .as_deref()
        .and_then(|k| flags.iter().find(|f| f.key == k));
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let readout = match current.filter(|f| !f.variants.is_empty()) {
        Some(f) => {
            let map = crate::load_map(&state, &p.id).await;
            // Days in the reader's zone (D-137).
            let filters = openlens_engine::Filters {
                tz: crate::auth::tz_for(&state, &headers),
                ..openlens_engine::Filters::default()
            };
            openlens_engine::variant_readout(
                &state.query,
                &p.id,
                map.as_ref().map(|(m, _)| m),
                &filters,
                &f.key,
                &f.variants.iter().map(|v| v.key.clone()).collect::<Vec<_>>(),
            )
            .await
            .unwrap_or_default()
        }
        None => Vec::new(),
    };
    html_page(
        StatusCode::OK,
        openlens_ui::flag_edit(
            &info,
            current,
            None,
            &readout,
            openlens_ui::Confirm::parse(q.confirm.as_deref()),
            may_change(&state, &headers),
        ),
    )
}

#[derive(Deserialize)]
pub(crate) struct FlagForm {
    /// Empty for a new flag.
    #[serde(default)]
    original: String,
    key: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    enabled: Option<String>,
    #[serde(default)]
    rollout: Option<u8>,
    #[serde(default)]
    roles: String,
    #[serde(default)]
    accounts: String,
    #[serde(default)]
    variants: String,
    /// One rule per line (#279).
    #[serde(default)]
    rules: String,
    /// Control group share, 0-50 (#269).
    #[serde(default)]
    holdout: Option<u8>,
    /// The mark of the flag the form was filled with (D-351).
    #[serde(default)]
    seen: String,
}

/// `control:50, short:50` → variants (empty: none).
fn parse_variants(s: &str) -> Result<Vec<openlens_flags::Variant>, String> {
    s.split(',')
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(|x| {
            let (k, w) = x
                .split_once(':')
                .ok_or_else(|| format!("`{x}`: write key:weight"))?;
            Ok(openlens_flags::Variant {
                key: k.trim().to_owned(),
                weight: w
                    .trim()
                    .parse()
                    .map_err(|_| format!("`{x}`: the weight is a whole percentage"))?,
            })
        })
        .collect()
}

/// `POST /p/{id}/flags-edit`: create or update; errors show on the form.
pub(crate) async fn flag_save(
    _: crate::access::ProjectWire,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<FlagForm>,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found();
    };
    let flag = Flag {
        key: f.key.trim().to_owned(),
        description: f.description.trim().to_owned(),
        enabled: f.enabled.as_deref() == Some("on"),
        rollout: f.rollout.unwrap_or(0).min(100),
        roles: list(&f.roles),
        accounts: list(&f.accounts),
        variants: Vec::new(),
        rules: Vec::new(),
        users: Vec::new(),
        holdout: 0,
    };
    let mut flag = flag;
    let variant_err = match parse_variants(&f.variants) {
        Ok(v) => {
            flag.variants = v;
            None
        }
        Err(e) => Some(e),
    };
    let rules: Result<Vec<_>, String> = f
        .rules
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(openlens_flags::Rule::parse)
        .collect();
    let variant_err = match rules {
        Ok(r) => {
            flag.rules = r;
            variant_err
        }
        Err(e) => variant_err.or(Some(e)),
    };
    // Unread, the flag would be saved without its user list.
    let existing = match crate::flags::read(&state, &p.id).await {
        Ok(f) => f,
        Err(e) => return crate::flags::unread(&e),
    };
    // The user list comes from the churn page (#269): keep it on edit.
    let old = existing.iter().find(|x| x.key == f.original);
    if let Some(old) = old {
        flag.users.clone_from(&old.users);
    }
    // Without a mark (a page opened before the upgrade), the flag as it is
    // now: its users were just read from it.
    let seen = match f.seen.trim() {
        "" => old.map_or_else(|| flags_cmd::NO_FLAG.to_owned(), flags_cmd::mark),
        seen => seen.to_owned(),
    };
    flag.holdout = f.holdout.unwrap_or(0);
    let renamed = !f.original.is_empty() && f.original != flag.key;
    let err = if (f.original.is_empty() || renamed) && existing.iter().any(|x| x.key == flag.key) {
        Some(format!("A flag `{}` already exists.", flag.key))
    } else if let Err(e) = flags_cmd::same(Some(&seen), old) {
        Some(e.to_string())
    } else {
        variant_err.or_else(|| flag.validate().err())
    };
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let refused = |why: &str| {
        let r = openlens_ui::FlagRefused {
            why,
            original: &f.original,
            seen: &seen,
        };
        html_page(
            StatusCode::BAD_REQUEST,
            openlens_ui::flag_edit(&info, Some(&flag), Some(&r), &[], None, true),
        )
    };
    if let Some(e) = err {
        return refused(&e);
    }
    // Under another key, it must not take the place of a flag there.
    let made_from = if renamed {
        flags_cmd::NO_FLAG
    } else {
        seen.as_str()
    };
    if let Err(e) = crate::flags::save(&state, &p.id, &flag, Some(made_from)).await {
        return refused(&e);
    }
    crate::privacy::audit(&state, &headers, Some(&p.id), "flag.save", &flag.key);
    if renamed {
        let meta = state.meta.clone();
        let (pid, old) = (p.id.clone(), f.original.clone());
        if let Err(e) = deleted(move || meta.delete_flag(&pid, &old)).await {
            return not_deleted(&format!(
                "The flag is saved as `{}`, but `{}` is still there: {e}",
                flag.key, f.original
            ));
        }
    }
    Redirect::to(&format!("/p/{}/flags", p.id)).into_response()
}

#[derive(Deserialize, Default)]
pub(crate) struct ConfirmForm {
    #[serde(default)]
    confirm: String,
}

/// `POST /p/{id}/flags/{key}/delete`: the key must be typed again.
pub(crate) async fn flag_delete(
    _: crate::access::ProjectWire,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, key)): Path<(String, String)>,
    Form(f): Form<ConfirmForm>,
) -> Response {
    if f.confirm.trim() != key {
        return html_page(
            StatusCode::BAD_REQUEST,
            openlens_ui::message("Not deleted", "Type the flag's key exactly to delete it."),
        );
    }
    let meta = state.meta.clone();
    let pid = id.clone();
    match deleted(move || meta.delete_flag(&pid, &key)).await {
        Ok(true) => crate::privacy::audit(&state, &headers, Some(&id), "flag.delete", ""),
        // Already gone: nothing was done.
        Ok(false) => {}
        Err(e) => return not_deleted(&format!("The flag is still there: {e}")),
    }
    Redirect::to(&format!("/p/{id}/flags")).into_response()
}

/// `GET /p/{id}/surveys-edit?key=` (no key: a new survey).
pub(crate) async fn survey_page(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<KeyQuery>,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found();
    };
    let all = match crate::surveys::read(&state, &p.id).await {
        Ok(s) => s,
        Err(e) => return crate::surveys::unread(&e),
    };
    let current = q
        .key
        .as_deref()
        .and_then(|k| all.iter().find(|s| s.key == k));
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    html_page(
        StatusCode::OK,
        openlens_ui::survey_edit(
            &info,
            current,
            None,
            openlens_ui::Confirm::parse(q.confirm.as_deref()),
            may_change(&state, &headers),
        ),
    )
}

#[derive(Deserialize)]
pub(crate) struct SurveyForm {
    #[serde(default)]
    original: String,
    key: String,
    question: String,
    kind: String,
    #[serde(default)]
    choices: String,
    trigger: String,
    #[serde(default)]
    enabled: Option<String>,
    #[serde(default)]
    sample: Option<u8>,
    #[serde(default)]
    roles: String,
    /// Who a follow-up question asks (#1131): a cohort, or empty.
    #[serde(default)]
    cohort: String,
    #[serde(default)]
    target_feature: String,
    #[serde(default)]
    target_step: String,
    /// What makes an account at risk, as typed; empty is no limit.
    #[serde(default)]
    target_idle_days: String,
    #[serde(default)]
    target_min_drop: String,
}

/// `POST /p/{id}/surveys-edit`. A follow-up question (one with a target)
/// is never switched on here, and changing its question or target
/// switches it off (#1131, D-186): an admin switches it on from the
/// Surveys page.
pub(crate) async fn survey_save(
    _: crate::access::ProjectWire,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<SurveyForm>,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found();
    };
    let s = Survey {
        key: f.key.trim().to_owned(),
        question: f.question.trim().to_owned(),
        kind: f.kind.trim().to_owned(),
        choices: if f.kind == "choice" {
            list(&f.choices)
        } else {
            Vec::new()
        },
        trigger: f.trigger.trim().to_owned(),
        enabled: f.enabled.as_deref() == Some("on"),
        sample: f.sample.unwrap_or(0).min(100),
        roles: list(&f.roles),
        target: (!f.cohort.trim().is_empty()).then(|| Target {
            cohort: f.cohort.trim().to_owned(),
            feature: Some(f.target_feature.trim().to_owned()).filter(|x| !x.is_empty()),
            step: Some(f.target_step.trim().to_owned()).filter(|x| !x.is_empty()),
            // An unreadable number is 0, which the check refuses.
            idle_days: Some(f.target_idle_days.trim())
                .filter(|x| !x.is_empty())
                .map(|x| x.parse().unwrap_or(0)),
            min_drop: Some(f.target_min_drop.trim())
                .filter(|x| !x.is_empty())
                .map(|x| x.parse().unwrap_or(0)),
        }),
    };
    let existing = match crate::surveys::read(&state, &p.id).await {
        Ok(s) => s,
        Err(e) => return crate::surveys::unread(&e),
    };
    let was = if f.original.is_empty() {
        s.key.clone()
    } else {
        f.original.clone()
    };
    let s = s.held_off(existing.iter().find(|x| x.key == was));
    let renamed = !f.original.is_empty() && f.original != s.key;
    let err = if (f.original.is_empty() || renamed) && existing.iter().any(|x| x.key == s.key) {
        Some(format!("A survey `{}` already exists.", s.key))
    } else {
        s.validate().err()
    };
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    if let Some(e) = err {
        return html_page(
            StatusCode::BAD_REQUEST,
            openlens_ui::survey_edit(&info, Some(&s), Some(&e), None, true),
        );
    }
    if let Err(e) = crate::surveys::save(&state, &p.id, &s).await {
        return html_page(
            StatusCode::BAD_REQUEST,
            openlens_ui::survey_edit(&info, Some(&s), Some(&e), None, true),
        );
    }
    crate::privacy::audit(&state, &headers, Some(&p.id), "survey.save", &s.key);
    if renamed {
        let meta = state.meta.clone();
        let (pid, old) = (p.id.clone(), f.original.clone());
        if let Err(e) = deleted(move || meta.delete_survey(&pid, &old)).await {
            return not_deleted(&format!(
                "The survey is saved as `{}`, but `{}` is still there: {e}",
                s.key, f.original
            ));
        }
    }
    Redirect::to(&format!("/p/{}/surveys", p.id)).into_response()
}

/// `POST /p/{id}/surveys/{key}/delete`: the key must be typed again (the
/// answers, which are events, stay).
pub(crate) async fn survey_delete(
    _: crate::access::ProjectWire,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, key)): Path<(String, String)>,
    Form(f): Form<ConfirmForm>,
) -> Response {
    if f.confirm.trim() != key {
        return html_page(
            StatusCode::BAD_REQUEST,
            openlens_ui::message("Not deleted", "Type the survey's key exactly to delete it."),
        );
    }
    let meta = state.meta.clone();
    let pid = id.clone();
    match deleted(move || meta.delete_survey(&pid, &key)).await {
        Ok(true) => crate::privacy::audit(&state, &headers, Some(&id), "survey.delete", ""),
        // Already gone: nothing was done.
        Ok(false) => {}
        Err(e) => return not_deleted(&format!("The survey is still there: {e}")),
    }
    Redirect::to(&format!("/p/{id}/surveys")).into_response()
}
