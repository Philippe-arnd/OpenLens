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

/// What *Left* and the other words count as; none when it cannot be read.
pub(super) async fn counts(state: &AppState, project: &str) -> Option<openlens_ui::CountsAs> {
    let (st, id) = (state.clone(), project.to_owned());
    let read = tokio::task::spawn_blocking(move || {
        let map = st.meta.feature_map(&id)?;
        Ok::<_, openlens_meta::MetaError>((map, st.meta.anonymous_users_since(&id)?.is_some()))
    });
    let (map, anonymous) = match read.await {
        Ok(Ok(read)) => read,
        Ok(Err(err)) => {
            tracing::warn!(project, %err, "what the words count as was not read");
            return None;
        }
        Err(_) => return None,
    };
    let stored = map
        .as_ref()
        .and_then(|(_, yaml)| openlens_featuremap::stored(yaml));
    Some(openlens_ui::CountsAs {
        map: map.as_ref().map(|(version, _)| *version),
        features: stored.as_ref().map_or(0, |m| m.features.len()),
        left_after: stored.and_then(|m| m.churn_after_days),
        anonymous,
    })
}

/// The tab with the line `key` open, after its form was refused.
async fn refused(
    viewer: crate::access::Signed,
    state: &AppState,
    headers: &HeaderMap,
    id: &str,
    key: &str,
    errors: openlens_ui::FormErrors,
) -> Response {
    let nq = Notice {
        edit: Some(key.to_owned()),
        ..Notice::default()
    };
    page_at(
        viewer,
        State(state.clone()),
        headers.clone(),
        id.to_owned(),
        Query(nq),
        openlens_ui::SettingsTab::General,
        errors,
    )
    .await
}

fn saved(id: &str) -> Response {
    Redirect::to(&format!("/p/{id}/settings?done=saved")).into_response()
}

fn no_project() -> Response {
    html_page(
        StatusCode::NOT_FOUND,
        openlens_ui::message("Not found", "No such project."),
    )
}

/// One line sends one field: the other one is left as it is.
#[derive(Deserialize)]
pub(crate) struct SaveForm {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    app_url: Option<String>,
}

/// `POST /p/{id}/settings`: the name, the app address, or both. A `timezone`
/// field (an older form) is ignored: projects own no zone (D-137).
pub(crate) async fn save(
    _: crate::access::ProjectWrite,
    viewer: crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<SaveForm>,
) -> Response {
    // A refused save comes back as the tab with its line open, the error on
    // its field and what was typed (#683).
    let mut typed = openlens_ui::FormErrors::new();
    for (field, value) in [("project-name", &f.name), ("project-url", &f.app_url)] {
        if let Some(value) = value {
            typed = typed.keep(field, value);
        }
    }
    let app_url = match f.app_url.as_deref().map(str::trim) {
        None => None,
        Some("") => Some(String::new()),
        Some(url) => match crate::icon::origin(url) {
            Some(o) => Some(o),
            None => {
                let why = "The app address must start with https:// (or http://).";
                let errors = typed.with_field("project-url", why);
                return refused(viewer, &state, &headers, &id, "address", errors).await;
            }
        },
    };
    let said: Vec<&str> = [
        f.name.as_ref().map(|_| "name"),
        app_url.as_ref().map(|_| "app address"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if said.is_empty() {
        return oops("Nothing to save.");
    }
    let line = if f.name.is_some() { "name" } else { "address" };
    let origin = app_url.clone().unwrap_or_default();
    let (st, pid, name) = (state.clone(), id.clone(), f.name.clone());
    let res = tokio::task::spawn_blocking(move || {
        let (m, id) = (&st.meta, pid);
        let known = match &name {
            Some(name) => m.rename_project(&id, name)?,
            None => m.project(&id)?.is_some(),
        };
        if !known {
            return Ok(None);
        }
        let Some(app_url) = app_url else {
            return Ok(Some(false));
        };
        let before = m.project_setting(&id, "app_url")?.unwrap_or_default();
        let changed = before != app_url;
        if changed {
            m.set_project_setting(&id, "app_url", &app_url)?;
            crate::icon::forget(&st, &id);
        }
        Ok::<_, openlens_meta::MetaError>(Some(changed && !app_url.is_empty()))
    })
    .await;
    let errors = match res {
        Ok(Ok(Some(address_set))) => {
            if address_set {
                classify_app_host(&state, &headers, &id, origin);
            }
            let said = said.join(", ");
            crate::privacy::audit(&state, &headers, Some(&id), "project.update", &said);
            return saved(&id);
        }
        Ok(Ok(None)) => return no_project(),
        Ok(Err(openlens_meta::MetaError::Invalid(m))) if m.starts_with("project name") => {
            typed.with_field("project-name", m)
        }
        Ok(Err(e)) => typed.with_form(&e.to_string()),
        Err(_) => typed.with_form("Try again."),
    };
    refused(viewer, &state, &headers, &id, line, errors).await
}

/// The form of *Left*.
#[derive(Deserialize)]
pub(crate) struct LeftForm {
    #[serde(default)]
    days: String,
    /// The version of the map that the page showed.
    #[serde(default)]
    seen: Option<i64>,
}

/// `POST /p/{id}/settings/left`: after how many days without use somebody
/// has left (`features.set_churn_window`, D-420).
pub(crate) async fn left(
    _: crate::access::ProjectWrite,
    viewer: crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<LeftForm>,
) -> Response {
    // Not a number: 0 is refused with the limits.
    let days = f.days.trim().parse().unwrap_or(0);
    let why = match crate::api::save_churn_window(&state, &headers, &id, days, f.seen).await {
        Ok(_) => return saved(&id),
        Err(Error::NotFound) => return no_project(),
        Err(Error::Invalid(why)) => why,
        Err(e) => e.to_string(),
    };
    let errors = openlens_ui::FormErrors::field("left-days", &why).keep("left-days", &f.days);
    refused(viewer, &state, &headers, &id, "left", errors).await
}

/// `POST /p/{id}/settings/icon`: fetch the icon again.
pub(crate) async fn icon(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let Some(p) = load(&state, &id).await else {
        return no_project();
    };
    if let Err(e) = crate::icon::fetch_again(&state, &p.id) {
        return unread(&e);
    }
    crate::privacy::audit(&state, &headers, Some(&p.id), "project.icon", "");
    Redirect::to(&format!("/p/{}/settings?done=icon", p.id)).into_response()
}
