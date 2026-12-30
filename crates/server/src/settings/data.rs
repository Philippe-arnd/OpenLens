//! The forms of the *Data* tab: export, one person, erase and delete.

use openlens_engine::commands::explore::{GetPerson, PersonInput};

use super::*;

/// `POST /p/{id}/settings/erase-data`: `projects.erase_data`, with the
/// project's name typed (#1423).
pub(crate) async fn erase_data(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<ConfirmForm>,
) -> Response {
    let Some(p) = load(&state, &id).await else {
        return oops("No such project.");
    };
    if f.confirm.trim() != p.name.trim() {
        return oops("Nothing is erased. Type the project's name exactly to erase its data.");
    }
    let by = crate::privacy::actor(&state, &headers);
    match crate::api::erase_collected(&state, by, id, f.confirm).await {
        Ok(e) => {
            let done = if e.s3_copy_pending {
                "erased-s3"
            } else {
                "erased"
            };
            Redirect::to(&format!("/p/{}/settings/data?done={done}", p.id)).into_response()
        }
        Err((status, why)) => html_page(
            status,
            openlens_ui::message("The data is not all erased", &why),
        ),
    }
}

/// What `GET /p/{id}/settings/person` is asked.
#[derive(Deserialize)]
pub(crate) struct PersonQuery {
    #[serde(default)]
    who: String,
    /// `export`, or `erase`: the confirmation on the person's page.
    #[serde(default)]
    to: String,
}

/// `GET /p/{id}/settings/person?who=…&to=…`: leads to the export of a person
/// or to the page that asks to confirm their erasure. It changes nothing.
pub(crate) async fn find_person(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<PersonQuery>,
) -> Response {
    let who = q.who.trim();
    let refused = |why: &str| {
        let errors = openlens_ui::FormErrors::field("person-id", why).keep("person-id", who);
        let tab = openlens_ui::SettingsTab::Data;
        tab_failed(state.clone(), headers.clone(), id.clone(), tab, errors)
    };
    if who.is_empty() {
        return refused("Write the email or the id of the person.").await;
    }
    let input = PersonInput {
        project: id.clone(),
        distinct_id: who.to_owned(),
        filters: openlens_engine::Filters::default(),
        days: None,
    };
    match GetPerson::run(&state, &Caller::default(), input).await {
        Ok(_) => {}
        Err(Error::NotFound) => return oops("No such project."),
        Err(_) => return refused("Nobody has this id. Check it, capital letters too.").await,
    }
    let page = format!("/p/{id}/people/{}", openlens_ui::url_enc(who));
    let to = if q.to == "erase" {
        format!("{page}?confirm=forget")
    } else {
        format!("{page}/export.json")
    };
    Redirect::to(&to).into_response()
}

/// `POST /p/{id}/settings/delete`: the id must be typed again.
pub(crate) async fn delete(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<ConfirmForm>,
) -> Response {
    // The name, as the page asks (the id, as `delete-project --confirm`, works too).
    let typed = f.confirm.trim();
    let Some(p) = load(&state, &id).await else {
        return oops("No such project.");
    };
    if typed.is_empty() || (typed != p.name && typed != p.id) {
        return oops("Type the project's name exactly to delete it.");
    }
    let st = state.clone();
    let pid = id.clone();
    match tokio::task::spawn_blocking(move || crate::purge::purge_project(&st, &pid)).await {
        Ok(Ok(_)) => {
            crate::privacy::audit(&state, &headers, Some(&id), "project.delete", "");
            Redirect::to("/projects").into_response()
        }
        Ok(Err(e)) => oops(&e),
        Err(_) => oops("Try again."),
    }
}

#[derive(Deserialize)]
pub(crate) struct ExportQuery {
    date: String,
}

/// `GET /p/{id}/export?date=YYYY-MM-DD`: one day as an NDJSON download
/// (admins: the export holds every event property).
pub(crate) async fn export(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<ExportQuery>,
) -> Response {
    let Some(p) = load(&state, &id).await else {
        return oops("No such project.");
    };
    let mut r = crate::api::export_day(&state, &p.id, &q.date).await;
    if r.status().is_success()
        && let Ok(v) = axum::http::HeaderValue::from_str(&format!(
            "attachment; filename=\"{}-{}.ndjson\"",
            p.id, q.date
        ))
    {
        r.headers_mut()
            .insert(axum::http::header::CONTENT_DISPOSITION, v);
    }
    r
}
