//! `POST /projects`: a new project.

use super::*;

#[derive(Deserialize)]
pub(crate) struct NewForm {
    name: String,
}

/// `POST /projects`: a new project (admins and App maintainers; it joins
/// the projects of a creator who sees only some, #860, D-134), then its
/// settings page. The UI uses *Connect an app* (#857); this form stays
/// for older pages. A `timezone` field (an older form) is ignored (D-137).
pub(crate) async fn create(
    crate::access::Signed(viewer): crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(f): Form<NewForm>,
) -> Response {
    if !viewer.can_wire() {
        return crate::web::html_page(
            StatusCode::FORBIDDEN,
            openlens_ui::message(
                "Read-only",
                "Your role can look but not change things. Ask an admin to make you an App maintainer.",
            ),
        );
    }
    let creator = viewer.id.clone();
    let name = f.name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 80 {
        return oops("The name must be 1-80 characters.");
    }
    let meta = state.meta.clone();
    match tokio::task::spawn_blocking(move || {
        let p = meta.create_project(&name, None)?;
        // It joins the projects of whoever has a list, an admin's too.
        meta.grant_project_to_user(&creator, &p.id)?;
        Ok::<_, openlens_meta::MetaError>(p.id)
    })
    .await
    {
        Ok(Ok(id)) => {
            crate::privacy::audit(&state, &headers, Some(&id), "project.create", "");
            Redirect::to(&format!("/p/{id}/settings/install?done=created")).into_response()
        }
        Ok(Err(_)) => oops("A project with that name already exists."),
        Err(_) => oops("Try again."),
    }
}
