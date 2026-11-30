//! `/welcome/account` (#860 A): an invited person's first sign-in. Their
//! login link opens it instead of `/` while they have no password and no
//! company (OIDC) identity yet: they set their sign-in, then go on to
//! their *Get started*.
//!
//! Fails closed: only a signed-in team member (never the admin-token
//! session) with no password and no OIDC identity reaches the form or
//! may post it. Anyone else is sent to `/`, so a replayed link or an old
//! form never changes a sign-in that exists (no account takeover); a
//! login link is single-use. CSRF is the server-wide origin check, like
//! every form.

use super::*;

/// The member `id` may create their sign-in here: an account, enabled,
/// with no password and no OIDC identity. `None` otherwise, or when the
/// store cannot be read (fail closed).
pub(super) async fn needs_account(state: &AppState, id: &str) -> Option<openlens_meta::User> {
    if id == auth::OWNER {
        return None;
    }
    let meta = state.meta.clone();
    let id = id.to_owned();
    tokio::task::spawn_blocking(move || {
        let u = meta.user(&id).ok().flatten()?;
        let no_password = meta.password_of(&u.id).ok()?.is_none();
        (no_password && u.oidc_sub.is_none() && !u.disabled).then_some(u)
    })
    .await
    .ok()
    .flatten()
}

/// Another way back in exists, so the step may be skipped: email sign-in
/// links (SMTP and the public URL) or OIDC. Without one the person would
/// be locked out once the link expires.
fn may_skip() -> bool {
    super::login::email_login().is_some() || crate::oidc::enabled()
}

fn view(u: &openlens_meta::User, status: StatusCode, errors: &openlens_ui::FormErrors) -> Response {
    let v = openlens_ui::WelcomeAccount {
        email: &u.email,
        name: u.name.as_deref().unwrap_or_default(),
        password: crate::password::enabled(),
        sso: crate::oidc::enabled(),
        skip: may_skip(),
    };
    let mut r = html(status, openlens_ui::welcome_account(&v, errors));
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

/// The member `id` has their sign-in (a password or an OIDC identity);
/// also true when it cannot be read, so *Get started* never sends a
/// member with one back to this page.
pub(crate) async fn has_sign_in(state: &AppState, id: &str) -> bool {
    needs_account(state, id).await.is_none()
}

/// `GET /welcome/account`.
pub(super) async fn page(
    crate::access::Signed(viewer): crate::access::Signed,
    State(state): State<AppState>,
) -> Response {
    match needs_account(&state, &viewer.id).await {
        Some(u) => view(&u, StatusCode::OK, &openlens_ui::FormErrors::new()),
        None => Redirect::to("/").into_response(),
    }
}

#[derive(Deserialize)]
pub(super) struct AccountForm {
    #[serde(default)]
    name: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    again: String,
}

/// `POST /welcome/account`: set the password (the rules of My profile),
/// the name if given, audit `user.account_created`, and continue with a
/// new session (setting a password ends the sessions issued before).
pub(super) async fn create(
    crate::access::Signed(viewer): crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(f): Form<AccountForm>,
) -> Response {
    let Some(u) = needs_account(&state, &viewer.id).await else {
        return Redirect::to("/").into_response();
    };
    if !crate::password::enabled() {
        return Redirect::to("/welcome/account").into_response();
    }
    // A failed form keeps the name typed, never the password (#683).
    let failed = |field: &str, m: &str| {
        let errors = openlens_ui::FormErrors::field(field, m).keep("name", &f.name);
        view(&u, StatusCode::BAD_REQUEST, &errors)
    };
    let name = f.name.trim().to_owned();
    if name.chars().count() > 80 {
        return failed("name", "Use at most 80 characters.");
    }
    if let Err((field, m)) = crate::password::check_new(&f.password, &f.again) {
        return failed(field, m);
    }
    let (meta, id, pw) = (state.meta.clone(), u.id.clone(), f.password.clone());
    let set = tokio::task::spawn_blocking(move || -> Result<(), String> {
        // Checked again under the write: a password set meanwhile (another
        // tab, My profile) is never replaced from here.
        if meta.password_of(&id).map_err(|e| e.to_string())?.is_some() {
            return Err(String::new());
        }
        let h = crate::password::hash(&pw)?;
        meta.set_password_hash(&id, &h, chrono::Utc::now().timestamp())
            .map_err(|e| e.to_string())?;
        if let Some(fresh) = meta.user(&id).map_err(|e| e.to_string())?
            && !name.is_empty()
            && fresh.name.as_deref() != Some(name.as_str())
        {
            meta.update_user(
                &fresh.id,
                Some(&name),
                &fresh.email,
                &fresh.role,
                fresh.projects.as_deref(),
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match set {
        Ok(()) => {
            crate::privacy::audit_as(&state, &u.id, None, "user.account_created", "password");
            // Their *Get started*, whatever their role (#860 B, C).
            crate::users::signed_in_as(&state, &headers, &u.id, "/setup")
        }
        Err(m) if m.is_empty() => Redirect::to("/").into_response(),
        Err(m) => failed("password", &m),
    }
}
