//! The team page (#216) and each viewer's profile (#215). `/users/*` is
//! admin-only (the access layer); `/me` is for anyone signed in.

use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use openlens_engine::commands::{Command, tokens};
use serde::Deserialize;

use crate::AppState;
use crate::auth;
use crate::web::html_page;

fn oops(msg: &str) -> Response {
    html_page(
        StatusCode::BAD_REQUEST,
        openlens_ui::message("Can't do that", msg),
    )
}

fn projects_list(s: &str) -> Vec<String> {
    s.split(',')
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect()
}

/// `active`, `invited` (never signed in, link open), `expired` (never
/// signed in, no open link) or `disabled`, and when the open link ends.
fn status(
    m: &openlens_meta::Meta,
    u: &openlens_meta::User,
) -> (&'static str, Option<chrono::DateTime<chrono::Utc>>) {
    if u.disabled {
        return ("disabled", None);
    }
    let pending = m.pending_link(&u.id).ok().flatten();
    let expires = pending.and_then(|t| chrono::DateTime::from_timestamp(t, 0));
    match (&u.last_sign_in, pending) {
        (Some(_), _) => ("active", None),
        (None, Some(_)) => ("invited", expires),
        (None, None) => ("expired", None),
    }
}

#[derive(Deserialize, Default)]
pub(crate) struct ListQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    done: Option<String>,
}

/// `GET /users?q=`.
pub(crate) async fn page(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> Response {
    let notice = match q.done.as_deref() {
        Some("removed") => Some("Removed. Their sessions ended."),
        _ => None,
    };
    let none = openlens_ui::FormErrors::new();
    render(&state, &headers, None, &q.q, notice, &none).await
}

/// Every project: its id and its name.
fn named(meta: &openlens_meta::Meta) -> Result<Vec<(String, String)>, openlens_meta::MetaError> {
    let all = meta.projects()?;
    Ok(all.into_iter().map(|p| (p.id, p.name)).collect())
}

/// A one-time link just made: whom it is for, the link, the hours it works.
type Made = (String, String, i64);

/// Hours an invitation or a sign-in link works, and the one that sets a new
/// password.
const LINK_HOURS: i64 = 7 * 24;
const RESET_HOURS: i64 = 24;

/// The page with a link just made.
async fn made(state: &AppState, headers: &HeaderMap, email: String, t: &str, h: i64) -> Response {
    let link = format!("{}/l/{t}", crate::public_url(headers));
    let none = openlens_ui::FormErrors::new();
    render(state, headers, Some((email, link, h)), "", None, &none).await
}

async fn render(
    state: &AppState,
    headers: &HeaderMap,
    link: Option<Made>,
    q: &str,
    notice: Option<&str>,
    errors: &openlens_ui::FormErrors,
) -> Response {
    let meta = state.meta.clone();
    let needle = q.trim().to_lowercase();
    let res = tokio::task::spawn_blocking(move || {
        let users = meta.users()?;
        let ids = named(&meta)?;
        let rows: Vec<_> = users
            .into_iter()
            .filter(|u| {
                needle.is_empty()
                    || u.email.contains(&needle)
                    || u.name
                        .as_deref()
                        .is_some_and(|n| n.to_lowercase().contains(&needle))
            })
            .map(|u| {
                let (s, e) = status(&meta, &u);
                (u, s, e)
            })
            .collect();
        Ok::<_, openlens_meta::MetaError>((rows, ids))
    })
    .await;
    // Every handler here took [`crate::access::Admin`]: list every token
    // (#807), to show each member's count and latest use.
    let caller = openlens_engine::commands::Caller {
        admin: true,
        ..Default::default()
    };
    let listed = tokens::List::run(state, &caller, tokens::ListInput::default()).await;
    let (Ok(Ok((rows, ids))), Ok(listed)) = (res, listed) else {
        return html_page(
            StatusCode::INTERNAL_SERVER_ERROR,
            openlens_ui::message("Oops", "The metadata store is unavailable."),
        );
    };
    let view: Vec<openlens_ui::UserRow<'_>> = rows
        .iter()
        .map(|(u, s, e)| {
            let held = listed
                .tokens
                .iter()
                .filter(|t| t.token.owner.as_deref() == Some(u.id.as_str()));
            openlens_ui::UserRow {
                user: u,
                status: s,
                expires: *e,
                tokens: held.clone().count(),
                tokens_used: held.filter_map(|t| t.token.last_used.clone()).max(),
            }
        })
        .collect();
    let status = if errors.is_empty() {
        StatusCode::OK
    } else {
        StatusCode::BAD_REQUEST
    };
    html_page(
        status,
        openlens_ui::users(&openlens_ui::TeamView {
            rows: &view,
            projects: &ids,
            link: link
                .as_ref()
                .map(|(email, link, hours)| openlens_ui::NewLink {
                    email,
                    link,
                    hours: *hours,
                }),
            q,
            notice,
            errors,
            tz: &auth::tz_for(state, headers),
        }),
    )
}

/// The fields of a person, posted by the invite dialog and by their page. The
/// projects come once per box ticked, or in one field, separated by commas.
#[derive(Default)]
struct Person {
    email: String,
    name: String,
    role: String,
    projects: Vec<String>,
}

impl Person {
    fn read(fields: Vec<(String, String)>) -> Self {
        let mut p = Self::default();
        for (key, value) in fields {
            match key.as_str() {
                "email" => p.email = value,
                "name" => p.name = value,
                "role" => p.role = value,
                "projects" => p.projects.extend(projects_list(&value)),
                _ => {}
            }
        }
        p
    }

    /// What was typed, for the form that comes back (#683).
    fn typed(&self, of: &str) -> openlens_ui::FormErrors {
        openlens_ui::FormErrors::new()
            .keep(&format!("{of}-email"), &self.email)
            .keep(&format!("{of}-name"), &self.name)
            .keep(&format!("{of}-role"), &self.role)
            .keep(&format!("{of}-projects"), &self.projects.join(","))
    }

    /// The projects as they are stored: `None` is every one of them, which
    /// `*` says in so many words. A maintainer has a list, never all, and it
    /// is empty until they create their app's project (#841). `has_list`:
    /// the person has one now, so without a box ticked they see no project;
    /// only `*` opens the rest.
    fn listed(&self, has_list: bool) -> Option<&[String]> {
        if self.projects.iter().any(|p| p == "*") {
            return None;
        }
        let list = !self.projects.is_empty() || has_list || self.role == "maintainer";
        list.then_some(&self.projects[..])
    }
}

/// `POST /users`: invite (or update) someone and show their login link.
pub(crate) async fn invite(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(fields): Form<Vec<(String, String)>>,
) -> Response {
    let f = Person::read(fields);
    // A failed invite comes back with what was typed (#683).
    let typed = f.typed("invite");
    let meta = state.meta.clone();
    let res = tokio::task::spawn_blocking(move || {
        let u = meta.invite_user(&f.email, Some(&f.name), &f.role, f.listed(false))?;
        let t = meta.create_login_link_for(Some(&u.id), LINK_HOURS * 3600)?;
        Ok::<_, openlens_meta::MetaError>((u, t))
    })
    .await;
    let errors = match res {
        Ok(Ok((u, t))) => {
            let what = crate::audit_log::access(&u);
            crate::privacy::audit(&state, &headers, None, "user.invite", &what);
            return made(&state, &headers, u.email, &t, LINK_HOURS).await;
        }
        Ok(Err(e)) => refused(typed, "invite", &e),
        Err(_) => typed.with_form("Try again."),
    };
    render(&state, &headers, None, "", None, &errors).await
}

/// `typed` with a store error on the field it is about, or on the whole form.
fn refused(
    typed: openlens_ui::FormErrors,
    of: &str,
    e: &openlens_meta::MetaError,
) -> openlens_ui::FormErrors {
    match field(e) {
        "" => typed.with_form(&e.to_string()),
        name => typed.with_field(&format!("{of}-{name}"), &e.to_string()),
    }
}

/// The field a store error is about (`""`: the whole form).
fn field(e: &openlens_meta::MetaError) -> &'static str {
    match e {
        openlens_meta::MetaError::Invalid(m) if m.contains("email") => "email",
        openlens_meta::MetaError::Invalid(m) if m.starts_with("role") => "role",
        openlens_meta::MetaError::Invalid(m) if m.contains("last admin") => "role",
        openlens_meta::MetaError::Invalid(m) if m.contains("maintainer") => "projects",
        openlens_meta::MetaError::Invalid(m) if m.starts_with("name") => "name",
        _ => "",
    }
}

pub(crate) async fn load(state: &AppState, id: &str) -> Option<openlens_meta::User> {
    let meta = state.meta.clone();
    let id = id.to_owned();
    tokio::task::spawn_blocking(move || meta.user(&id))
        .await
        .ok()?
        .ok()?
}

#[derive(Deserialize, Default)]
pub(crate) struct EditQuery {
    /// `?confirm=delete` opens the removal's dialog, `?confirm=revoke` the
    /// invitation's (#681).
    #[serde(default)]
    confirm: Option<String>,
}

/// `GET /users/{id}[?confirm=delete|revoke]`.
pub(crate) async fn edit_page(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<EditQuery>,
) -> Response {
    let confirm = openlens_ui::Confirm::parse(q.confirm.as_deref());
    let none = openlens_ui::FormErrors::new();
    person_page(&state, &headers, &id, confirm, &none).await
}

/// The page of one person; with `errors`, what they were just refused.
async fn person_page(
    state: &AppState,
    headers: &HeaderMap,
    id: &str,
    confirm: Option<openlens_ui::Confirm>,
    errors: &openlens_ui::FormErrors,
) -> Response {
    let Some(u) = load(state, id).await else {
        return html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such user."),
        );
    };
    let (s, expires) = status(&state.meta, &u);
    let page = openlens_ui::user_edit(&openlens_ui::UserView {
        user: &u,
        status: s,
        expires,
        projects: &named(&state.meta).unwrap_or_default(),
        confirm,
        errors,
        tz: &auth::tz_for(state, headers),
    });
    let status = if errors.is_empty() {
        StatusCode::OK
    } else {
        StatusCode::BAD_REQUEST
    };
    html_page(status, page)
}

/// `POST /users/{id}`: name, email, role and projects.
pub(crate) async fn update(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(fields): Form<Vec<(String, String)>>,
) -> Response {
    let f = Person::read(fields);
    let typed = f.typed("user");
    let meta = state.meta.clone();
    let pid = id.clone();
    let res = tokio::task::spawn_blocking(move || {
        let now = meta.user(&pid)?;
        let has_list = now.is_some_and(|u| u.projects.is_some());
        meta.update_user(&pid, Some(&f.name), &f.email, &f.role, f.listed(has_list))
    })
    .await;
    let errors = match res {
        Ok(Ok(Some(u))) => {
            let what = crate::audit_log::access(&u);
            crate::privacy::audit(&state, &headers, None, "user.update", &what);
            return Redirect::to(&format!("/users/{id}")).into_response();
        }
        Ok(Ok(None)) => return oops("No such user."),
        Ok(Err(e)) => refused(typed, "user", &e),
        Err(_) => typed.with_form("Try again."),
    };
    person_page(&state, &headers, &id, None, &errors).await
}

#[derive(Deserialize, Default)]
pub(crate) struct ConfirmForm {
    #[serde(default)]
    confirm: String,
}

/// `POST /users/{id}/{link|revoke|disable|enable|unlink|delete}`.
pub(crate) async fn action(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, action)): Path<(String, String)>,
    Form(f): Form<ConfirmForm>,
) -> Response {
    let Some(u) = load(&state, &id).await else {
        return oops("No such user.");
    };
    let meta = state.meta.clone();
    let back = format!("/users/{id}");
    match action.as_str() {
        "link" => {
            if u.disabled {
                return oops("Enable sign-in first.");
            }
            let pid = id.clone();
            let link = tokio::task::spawn_blocking(move || {
                meta.create_login_link_for(Some(&pid), LINK_HOURS * 3600)
            });
            match link.await {
                Ok(Ok(t)) => {
                    crate::privacy::audit(&state, &headers, None, "user.link", &u.email);
                    made(&state, &headers, u.email, &t, LINK_HOURS).await
                }
                _ => oops("Try again."),
            }
        }
        "reset-password" => {
            // #428: no password is ever shown or sent; the old one stops
            // working, their sessions end, and a one-time link (24 h) lets
            // them in to set a new one on My profile.
            if u.disabled {
                return oops("Enable sign-in first.");
            }
            // #440: the second factor goes with it, in the same statement.
            let pid = id.clone();
            match tokio::task::spawn_blocking(move || {
                let had_totp = meta.totp_enabled(&pid)?;
                meta.clear_password(&pid, chrono::Utc::now().timestamp())?;
                Ok::<_, openlens_meta::MetaError>((
                    meta.create_login_link_for(Some(&pid), RESET_HOURS * 3600)?,
                    had_totp,
                ))
            })
            .await
            {
                Ok(Ok((t, had_totp))) => {
                    let what = if had_totp {
                        format!("{} (second factor cleared)", u.email)
                    } else {
                        u.email.clone()
                    };
                    crate::privacy::audit(&state, &headers, None, "user.password_reset", &what);
                    made(&state, &headers, u.email, &t, RESET_HOURS).await
                }
                _ => oops("Try again."),
            }
        }
        "revoke" | "disable" | "enable" | "unlink" | "delete" => {
            if action == "delete" && f.confirm.trim().to_lowercase() != u.email {
                return oops("Type the user's email exactly to remove them.");
            }
            // Revoking the invitation is confirmed in its dialog (#681).
            if action == "revoke" && !openlens_ui::Confirm::Revoke.typed(&f.confirm) {
                return oops("Type revoke in the confirmation to revoke the invitation.");
            }
            let (act, pid) = (action.clone(), id.clone());
            let res = tokio::task::spawn_blocking(move || match act.as_str() {
                "revoke" => meta.revoke_links(&id).map(|_| true),
                "disable" => meta.set_user_disabled(&id, true),
                "enable" => meta.set_user_disabled(&id, false),
                "unlink" => meta.unlink_oidc(&id, chrono::Utc::now().timestamp()),
                _ => meta.delete_user(&id),
            })
            .await;
            match res {
                Ok(Ok(_)) if action == "delete" => {
                    crate::privacy::audit(&state, &headers, None, "user.delete", &u.email);
                    Redirect::to("/users?done=removed").into_response()
                }
                Ok(Ok(_)) => {
                    crate::privacy::audit(
                        &state,
                        &headers,
                        None,
                        &format!("user.{action}"),
                        &u.email,
                    );
                    Redirect::to(&back).into_response()
                }
                // The last admin stays: said on their page.
                Ok(Err(e)) => {
                    let errors = openlens_ui::FormErrors::form(&e.to_string());
                    person_page(&state, &headers, &pid, None, &errors).await
                }
                Err(_) => oops("Try again."),
            }
        }
        _ => html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such action."),
        ),
    }
}

#[derive(Deserialize, Default)]
pub(crate) struct MeQuery {
    #[serde(default)]
    done: Option<String>,
}

/// `GET /me`.
pub(crate) async fn me_page(
    crate::access::Signed(v): crate::access::Signed,
    State(state): State<AppState>,
    Query(q): Query<MeQuery>,
) -> Response {
    let user = if v.id == auth::OWNER {
        None
    } else {
        load(&state, &v.id).await
    };
    let notice = q.done.is_some().then_some("Saved.");
    me_view(
        &state,
        &v,
        user.as_ref(),
        notice,
        None,
        openlens_ui::MeTab::Profile,
    )
}

/// `GET /me/sign-in` (#438): the password.
pub(crate) async fn sign_in_page(
    crate::access::Signed(v): crate::access::Signed,
    State(state): State<AppState>,
    Query(q): Query<MeQuery>,
) -> Response {
    let user = if v.id == auth::OWNER {
        None
    } else {
        load(&state, &v.id).await
    };
    let notice = match q.done.as_deref() {
        Some("password") => Some("Password saved. Your other sessions are signed out."),
        Some("totp-off") => {
            Some("The authenticator app is off. Your other sessions are signed out.")
        }
        Some("account") => Some(
            "Your admin account is ready: log in with your email and password from now on. The admin token still works, as the way back in.",
        ),
        Some(_) => Some("Saved."),
        None => None,
    };
    me_view(
        &state,
        &v,
        user.as_ref(),
        notice,
        None,
        openlens_ui::MeTab::SignIn,
    )
}

/// *My profile* with a form-level error, if any (the second factor's
/// forms; their fields are not tied to the error yet).
pub(crate) fn me_view(
    state: &AppState,
    v: &auth::Viewer,
    user: Option<&openlens_meta::User>,
    notice: Option<&str>,
    error: Option<&str>,
    tab: openlens_ui::MeTab,
) -> Response {
    let errors = error.map(openlens_ui::FormErrors::form).unwrap_or_default();
    me_form_view(state, v, user, notice, errors, tab)
}

/// *My profile* after a failed form: the errors tied to their fields
/// (#683), with the values typed.
pub(crate) fn me_form_view(
    state: &AppState,
    v: &auth::Viewer,
    user: Option<&openlens_meta::User>,
    notice: Option<&str>,
    errors: openlens_ui::FormErrors,
    tab: openlens_ui::MeTab,
) -> Response {
    let has_password = user.is_some_and(|u| state.meta.password_of(&u.id).ok().flatten().is_some());
    let totp = match user {
        Some(u) if has_password && crate::password::enabled() => crate::web::totp_card(state, u),
        _ => openlens_ui::TotpCard::Hidden,
    };
    html_page(
        if errors.is_empty() {
            StatusCode::OK
        } else {
            StatusCode::BAD_REQUEST
        },
        openlens_ui::me(
            tab,
            user.and_then(|u| u.name.as_deref()),
            user.map(|u| u.email.as_str()),
            v.tz.as_deref(),
            notice,
            &openlens_ui::MePassword {
                enabled: crate::password::enabled(),
                owner: v.id == auth::OWNER,
                has_password,
                errors,
                totp,
            },
            &openlens_ui::MeLook::default(),
        ),
    )
}

#[derive(Deserialize)]
pub(crate) struct PasswordForm {
    #[serde(default)]
    email: String,
    #[serde(default)]
    current: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    again: String,
}

/// `POST /me/password` (#428): set or change my password; signed in with
/// the admin token, create my admin account (email + password) instead.
pub(crate) async fn me_password(
    crate::access::Signed(v): crate::access::Signed,
    State(state): State<AppState>,
    peer: crate::capture::Peer,
    headers: HeaderMap,
    Form(f): Form<PasswordForm>,
) -> Response {
    let user = if v.id == auth::OWNER {
        None
    } else {
        load(&state, &v.id).await
    };
    // The error tied to its field (`""`: the whole form), the email typed
    // kept, never a password (#683).
    let failed = |field: &str, m: &str| {
        let errors = openlens_ui::FormErrors::new()
            .with_field(field, m)
            .keep("pw-email", &f.email);
        me_form_view(
            &state,
            &v,
            user.as_ref(),
            None,
            errors,
            openlens_ui::MeTab::SignIn,
        )
    };
    let err = |m: &str| failed("", m);
    if !crate::password::enabled() {
        return err("Password sign-in is turned off (OPENLENS_PASSWORD_LOGIN=off).");
    }
    if let Err((field, m)) = crate::password::check_new(&f.password, &f.again) {
        return failed(
            if field == "again" {
                "pw-again"
            } else {
                "pw-new"
            },
            m,
        );
    }
    let meta = state.meta.clone();
    let owner = v.id == auth::OWNER;
    // Guessing the current password from a stolen session is slowed down
    // like the sign-in page, and audited (#428).
    let mine = user.as_ref().map(|u| u.email.clone()).unwrap_or_default();
    let attempt = if owner {
        None
    } else {
        let ip = crate::capture::client_ip(&peer, &headers);
        match crate::password::Attempt::begin(&mine, ip.as_deref()).await {
            Some(a) => Some(a),
            None => return err("Too many attempts; wait a moment and try again."),
        }
    };
    let (id, email, current, pw) = (
        v.id.clone(),
        f.email.trim().to_lowercase(),
        f.current.clone(),
        f.password.clone(),
    );
    if owner {
        return match create_owner_account(&state, &email, Some(&pw)).await {
            Ok(target) => signed_in_as(&state, &headers, &target, "/me/sign-in?done=account"),
            Err(m) => failed("pw-email", &m),
        };
    }
    let res = tokio::task::spawn_blocking(move || -> Result<String, (bool, String)> {
        let other = |e: String| (false, e);
        if let Some((hash, _)) = meta.password_of(&id).map_err(|e| other(e.to_string()))?
            && !crate::password::verify(&hash, &current)
        {
            return Err((true, "The current password is not right.".into()));
        }
        let h = crate::password::hash(&pw).map_err(other)?;
        meta.set_password_hash(&id, &h, chrono::Utc::now().timestamp())
            .map_err(|e| other(e.to_string()))?;
        Ok(id)
    })
    .await
    .unwrap_or_else(|e| Err((false, e.to_string())));
    if let Some(a) = attempt {
        let wrong = matches!(&res, Err((true, _)));
        if wrong {
            crate::privacy::audit_as(
                &state,
                &v.id,
                None,
                "auth.password_failed",
                "current password on My profile",
            );
        }
        a.done(!wrong);
    }
    match res {
        Ok(target) => {
            crate::privacy::audit_as(&state, &target, None, "auth.password_set", "");
            signed_in_as(&state, &headers, &target, "/me/sign-in?done=password")
        }
        Err((true, m)) => failed("pw-current", &m),
        Err((false, m)) => err(&m),
    }
}

/// Redirect to `to` with a new session for `user`.
pub(crate) fn signed_in_as(
    state: &AppState,
    headers: &HeaderMap,
    user: &str,
    to: &str,
) -> Response {
    with_session(state, headers, user, Redirect::to(to).into_response())
}

/// `r`, with a new session for `user`.
pub(crate) fn with_session(
    state: &AppState,
    headers: &HeaderMap,
    user: &str,
    mut r: Response,
) -> Response {
    let c = auth::set_cookie(&auth::new_session(state, user), headers, auth::SESSION_SECS);
    if let Ok(h) = axum::http::HeaderValue::from_str(&c) {
        r.headers_mut().append(axum::http::header::SET_COOKIE, h);
    }
    r
}

/// The one way the admin-token holder gets their own admin account (#775),
/// from `/welcome` and from *My profile*. It never takes over an existing
/// member's account (that would promote them silently), sets the password
/// when one is given (the caller checked it with `check_new`), and audits
/// the creation. Returns the new user's id.
pub(crate) async fn create_owner_account(
    state: &AppState,
    email: &str,
    password: Option<&str>,
) -> Result<String, String> {
    let meta = state.meta.clone();
    let email = email.trim().to_lowercase();
    let pw = password.map(str::to_owned);
    let with_password = pw.is_some();
    let id = tokio::task::spawn_blocking(move || -> Result<String, String> {
        if meta
            .user_by_email(&email)
            .map_err(|e| e.to_string())?
            .is_some()
        {
            return Err(
                "That email already belongs to a team member: sign in as them, or use another email."
                    .into(),
            );
        }
        let hash = pw.as_deref().map(crate::password::hash).transpose()?;
        let id = meta
            .upsert_user(&email, "admin", None)
            .map_err(|e| e.to_string())?
            .id;
        if let Some(h) = hash {
            meta.set_password_hash(&id, &h, chrono::Utc::now().timestamp())
                .map_err(|e| e.to_string())?;
        }
        Ok(id)
    })
    .await
    .map_err(|e| e.to_string())??;
    crate::privacy::audit_as(
        state,
        &id,
        None,
        if with_password {
            "auth.password_set"
        } else {
            "auth.account_created"
        },
        "account created",
    );
    Ok(id)
}

#[derive(Deserialize)]
pub(crate) struct MeForm {
    #[serde(default)]
    name: String,
    #[serde(default)]
    timezone: String,
}

/// `POST /me`: my time zone (and name).
pub(crate) async fn me_save(
    crate::access::Signed(v): crate::access::Signed,
    State(state): State<AppState>,
    Form(f): Form<MeForm>,
) -> Response {
    let tz = f.timezone.trim().to_owned();
    if !tz.is_empty() && crate::api::check_timezone(&tz).is_err() {
        // The form again, the error on the field, what was typed kept (#683).
        let user = if v.id == auth::OWNER {
            None
        } else {
            load(&state, &v.id).await
        };
        let errors = openlens_ui::FormErrors::field(
            "me-tz",
            "The time zone must be an IANA name like Europe/Paris.",
        )
        .keep("me-tz", &f.timezone)
        .keep("me-name", &f.name);
        return me_form_view(
            &state,
            &v,
            user.as_ref(),
            None,
            errors,
            openlens_ui::MeTab::Profile,
        );
    }
    let meta = state.meta.clone();
    let res = tokio::task::spawn_blocking(move || {
        if v.id == auth::OWNER {
            return meta.set_setting("owner_timezone", &tz);
        }
        let tzo = (!tz.is_empty()).then_some(tz.as_str());
        meta.set_user_timezone(&v.id, tzo)?;
        if let Some(u) = meta.user(&v.id)? {
            meta.update_user(
                &u.id,
                Some(&f.name),
                &u.email,
                &u.role,
                u.projects.as_deref(),
            )?;
        }
        Ok(())
    })
    .await;
    match res {
        Ok(Ok(())) => Redirect::to("/me?done=1").into_response(),
        Ok(Err(e)) => oops(&e.to_string()),
        Err(_) => oops("Try again."),
    }
}
