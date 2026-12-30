//! Dashboard users and login links.

use super::*;

#[derive(Deserialize, Default)]
pub(super) struct LinkRequest {
    email: Option<String>,
    role: Option<String>,
    projects: Option<Vec<String>>,
}

/// `POST /api/login-links`: a one-time link. Without a body it logs in as the
/// owner; with `{email, role?, projects?}` it invites that user (a viewer
/// of every project unless told otherwise) and logs in as them (D-016). A
/// role or a project list without an email is refused.
/// For a user who already exists, a role or project list left out keeps
/// the stored one: a new link never changes anyone's access by default.
pub(super) async fn login_link(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    let req: LinkRequest = if body.is_empty() {
        LinkRequest::default()
    } else {
        match serde_json::from_slice(&body) {
            Ok(r) => r,
            Err(_) => {
                return err(
                    StatusCode::BAD_REQUEST,
                    "body must be {email, role, projects?}",
                );
            }
        }
    };
    if req.email.is_none() && (req.role.is_some() || req.projects.is_some()) {
        return err(
            StatusCode::BAD_REQUEST,
            "role and projects are for the user with this email: give it, or send no body for the owner's link",
        );
    }
    let meta = state.meta.clone();
    let host = crate::public_url(&headers);
    let res = tokio::task::spawn_blocking(move || {
        let user = match &req.email {
            Some(email) => Some(match meta.user_by_email(email)? {
                Some(u) if req.role.is_none() && req.projects.is_none() => u,
                Some(u) => meta.upsert_user(
                    email,
                    req.role.as_deref().unwrap_or(&u.role),
                    req.projects.as_deref().or(u.projects.as_deref()),
                )?,
                None => meta.upsert_user(
                    email,
                    req.role.as_deref().unwrap_or("viewer"),
                    req.projects.as_deref(),
                )?,
            }),
            None => None,
        };
        // An owner link opens everything: one day (#315). Invites: a week.
        let ttl = if user.is_some() {
            7 * 24 * 3600
        } else {
            24 * 3600
        };
        let t = meta.create_login_link_for(user.as_ref().map(|u| u.id.as_str()), ttl)?;
        Ok::<_, openlens_meta::MetaError>((user, t, ttl / (24 * 3600)))
    })
    .await;
    match res {
        Ok(Ok((user, t, days))) => {
            let who = user
                .as_ref()
                .map_or_else(|| "owner".to_owned(), crate::audit_log::access);
            crate::privacy::audit(
                &state,
                &headers,
                None,
                "user.invite",
                &format!("login link for {who} (api)"),
            );
            Json(json!({
                "url": format!("{host}/l/{t}"),
                "expires_in_days": days,
                "user": user,
            }))
            .into_response()
        }
        Ok(Err(openlens_meta::MetaError::Invalid(m))) => err(StatusCode::BAD_REQUEST, m),
        _ => err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "metadata store unavailable",
        ),
    }
}

/// `GET /api/users`: the team.
pub(super) async fn list_users(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    let meta = state.meta.clone();
    match tokio::task::spawn_blocking(move || meta.users()).await {
        Ok(Ok(u)) => Json(json!({ "users": u })).into_response(),
        _ => err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "metadata store unavailable",
        ),
    }
}

/// `DELETE /api/users/{id}`: remove someone; their sessions stop at once.
pub(super) async fn delete_user(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    let meta = state.meta.clone();
    // The log names people by their email: an id says nothing once they
    // are gone.
    let res = tokio::task::spawn_blocking(move || {
        let who = meta.user(&id)?.map_or_else(|| id.clone(), |u| u.email);
        Ok::<_, openlens_meta::MetaError>(meta.delete_user(&id)?.then_some(who))
    })
    .await;
    match res {
        Ok(Ok(Some(who))) => {
            crate::privacy::audit(
                &state,
                &headers,
                None,
                "user.delete",
                &format!("{who} (api)"),
            );
            Json(json!({ "deleted": true })).into_response()
        }
        Ok(Ok(None)) => err(StatusCode::NOT_FOUND, "no such user"),
        Ok(Err(openlens_meta::MetaError::Invalid(why))) => err(StatusCode::CONFLICT, why),
        _ => err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "metadata store unavailable",
        ),
    }
}

#[derive(Deserialize)]
pub(super) struct UserPatch {
    name: Option<String>,
    email: Option<String>,
    role: Option<String>,
    projects: Option<Vec<String>>,
    /// `[]` or `null`-free: give `"all"` to clear the project list.
    #[serde(default)]
    all_projects: bool,
    disabled: Option<bool>,
    timezone: Option<String>,
    /// Forget the account at the sign-in provider that is linked to them.
    #[serde(default)]
    unlink_sign_in: bool,
}

/// `PATCH /api/users/{id}` with any of `{name, email, role, projects,
/// all_projects, disabled, timezone, unlink_sign_in}`, all or nothing. 409 when it would
/// leave no admin.
pub(super) async fn update_user(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<UserPatch>,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    if let Some(tz) = b.timezone.as_deref().filter(|t| !t.is_empty())
        && check_timezone(tz).is_err()
    {
        return err(StatusCode::BAD_REQUEST, "timezone must be an IANA name");
    }
    let meta = state.meta.clone();
    let unlinked = if b.unlink_sign_in {
        ", single sign-on unlinked"
    } else {
        ""
    };
    let res = tokio::task::spawn_blocking(move || {
        let Some(u) = meta.user(&id)? else {
            return Ok(None);
        };
        let projects = if b.all_projects {
            None
        } else {
            b.projects.clone().or(u.projects.clone())
        };
        let name = b.name.clone().or(u.name.clone());
        // All or nothing: a refused part stores no other.
        meta.change_user(
            &id,
            &openlens_meta::UserChange {
                name: name.as_deref(),
                email: b.email.as_deref().unwrap_or(&u.email),
                role: b.role.as_deref().unwrap_or(&u.role),
                projects: projects.as_deref(),
                disabled: b.disabled,
                timezone: b.timezone.as_deref(),
                unlink_at: b.unlink_sign_in.then(|| chrono::Utc::now().timestamp()),
            },
        )
    })
    .await;
    match res {
        Ok(Ok(Some(u))) => {
            crate::privacy::audit(
                &state,
                &headers,
                None,
                "user.update",
                &format!("{}{unlinked} (api)", crate::audit_log::access(&u)),
            );
            Json(json!({ "user": u })).into_response()
        }
        Ok(Ok(None)) => err(StatusCode::NOT_FOUND, "no such user"),
        Ok(Err(openlens_meta::MetaError::Invalid(why))) => err(StatusCode::CONFLICT, why),
        _ => err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "metadata store unavailable",
        ),
    }
}
