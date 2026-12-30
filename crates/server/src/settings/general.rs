//! The form of the *General* tab.

use super::*;

/// The app address's host is production (#799, point 7a): its rule and
/// the re-labelling of its past events, in the background (the rewrite
/// reads 30 days of files).
pub(super) fn classify_app_host(state: &AppState, headers: &HeaderMap, id: &str, origin: String) {
    let (st, pid, h) = (state.clone(), id.to_owned(), headers.clone());
    tokio::task::spawn_blocking(move || {
        match crate::environments::classify_app_host(&st, &pid, &origin) {
            Some(Ok(r)) => crate::environments::audit_relabel(&st, &h, &pid, &r),
            Some(Err(err)) => {
                tracing::warn!(project = %pid, %err, "environments: app address host not classified")
            }
            None => {}
        }
    });
}

#[derive(Deserialize)]
pub(crate) struct SaveForm {
    name: String,
    #[serde(default)]
    app_url: String,
}

/// `POST /p/{id}/settings`: name and app address. A `timezone` field (an
/// older form) is ignored: projects own no zone (D-137).
pub(crate) async fn save(
    _: crate::access::ProjectWrite,
    viewer: crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<SaveForm>,
) -> Response {
    // A failed save comes back as the tab, each error on its field, with
    // what was typed (#683); both field checks run, so both show at once.
    let typed = openlens_ui::FormErrors::new()
        .keep("project-name", &f.name)
        .keep("project-url", &f.app_url);
    let mut errors = typed.clone();
    let url = f.app_url.trim().to_owned();
    let app_url = if url.is_empty() {
        String::new()
    } else {
        match crate::icon::origin(&url) {
            Some(o) => o,
            None => {
                errors = errors.with_field(
                    "project-url",
                    "The app address must start with https:// (or http://).",
                );
                String::new()
            }
        }
    };
    let general = |errors| {
        page_at(
            viewer,
            State(state.clone()),
            headers.clone(),
            id.clone(),
            Query(Notice::default()),
            openlens_ui::SettingsTab::General,
            errors,
        )
    };
    if !errors.is_empty() {
        return general(errors).await;
    }
    let origin = app_url.clone();
    let (st, pid, name) = (state.clone(), id.clone(), f.name.clone());
    let res = tokio::task::spawn_blocking(move || {
        let (m, id) = (&st.meta, pid);
        if !m.rename_project(&id, &name)? {
            return Ok(None);
        }
        let before = m.project_setting(&id, "app_url")?.unwrap_or_default();
        let changed = before != app_url;
        if changed {
            m.set_project_setting(&id, "app_url", &app_url)?;
            crate::icon::forget(&st, &id);
        }
        Ok::<_, openlens_meta::MetaError>(Some((id, changed && !app_url.is_empty())))
    })
    .await;
    match res {
        Ok(Ok(Some((id, address_set)))) => {
            if address_set {
                classify_app_host(&state, &headers, &id, origin);
            }
            crate::privacy::audit(
                &state,
                &headers,
                Some(&id),
                "project.update",
                "name, app address",
            );
            Redirect::to(&format!("/p/{id}/settings?done=saved")).into_response()
        }
        Ok(Ok(None)) => html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        ),
        Ok(Err(openlens_meta::MetaError::Invalid(m))) if m.starts_with("project name") => {
            general(typed.with_field("project-name", m)).await
        }
        Ok(Err(e)) => general(typed.with_form(&e.to_string())).await,
        Err(_) => general(typed.with_form("Try again.")).await,
    }
}
