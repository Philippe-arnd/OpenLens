//! Sign-in, sign-out, login links and the first-start welcome. Moved out of web.rs as is (#307).

use super::*;

/// Password sign-in shows first once an account has a password (#428).
fn with_password(state: &AppState) -> bool {
    crate::password::enabled() && state.meta.any_password().unwrap_or(false)
}

pub(super) async fn login_page(State(state): State<AppState>) -> Response {
    html(
        StatusCode::OK,
        openlens_ui::login(
            false,
            crate::oidc::enabled(),
            email_login().is_some(),
            with_password(&state),
        ),
    )
}

#[derive(Deserialize)]
pub(super) struct PasswordForm {
    #[serde(default)]
    email: String,
    #[serde(default)]
    password: String,
}

/// `POST /login/password` (#428): one answer for every failure, after the
/// same delay. Repeated failures slow the next attempts down (per email and
/// per client address, see [`crate::password::Attempt`]); nothing locks.
pub(super) async fn login_password(
    State(state): State<AppState>,
    peer: crate::capture::Peer,
    headers: HeaderMap,
    Form(f): Form<PasswordForm>,
) -> Response {
    let email = f.email.trim().to_lowercase();
    let fail = |state: &AppState| {
        html(
            StatusCode::UNAUTHORIZED,
            openlens_ui::login(
                true,
                crate::oidc::enabled(),
                email_login().is_some(),
                with_password(state),
            ),
        )
    };
    if !crate::password::enabled() || email.len() > 200 || f.password.len() > 200 {
        return fail(&state);
    }
    let ip = crate::capture::client_ip(&peer, &headers);
    let attempt = crate::password::Attempt::begin(&email, ip.as_deref()).await;
    let user = match &attempt {
        None => None,
        Some(_) => {
            let meta = state.meta.clone();
            let (e2, pw) = (email.clone(), f.password.clone());
            // One Argon2 run whatever the account (SEC-F).
            tokio::task::spawn_blocking(move || crate::password::check_account(&meta, &e2, &pw))
                .await
                .ok()
                .flatten()
        }
    };
    let Some(u) = user else {
        // An attempt refused before its check is not a failure to audit:
        // the address's budget bounds the rows it can add.
        if let Some(a) = attempt {
            a.done(false);
            crate::privacy::audit_as(&state, "anonymous", None, "auth.password_failed", &email);
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        return fail(&state);
    };
    crate::privacy::audit_as(&state, &u.id, None, "auth.password_ok", "");
    // #440: an enrolled account gets the code step, not a session; its
    // failures are kept so a known password cannot reset the slow-down.
    if super::second_factor::enrolled(&state, &u.id) {
        if let Some(a) = attempt {
            a.keep();
        }
        return super::second_factor::code_form(&state, &u.id, StatusCode::OK);
    }
    if let Some(a) = attempt {
        a.done(true);
    }
    super::second_factor::sign_in(&state, &u, &headers)
}

#[derive(Deserialize)]
pub(super) struct LoginForm {
    token: String,
}

/// `POST /login`, the admin token. A wrong one counts against the client
/// address's failure budget, the passwords' (D-141), and is audited; once
/// the address used it up, the token is not even checked.
pub(super) async fn login(
    State(state): State<AppState>,
    peer: crate::capture::Peer,
    headers: HeaderMap,
    Form(f): Form<LoginForm>,
) -> Response {
    let ip = crate::capture::client_ip(&peer, &headers);
    let blocked = crate::password::address_blocked(ip.as_deref());
    if !blocked && crate::admin_token_matches(&state, f.token.trim()) {
        let c = auth::set_cookie(
            &auth::new_session(&state, auth::OWNER),
            &headers,
            auth::SESSION_SECS,
        );
        let to = after_owner_login(&state).await;
        return with_cookie(Redirect::to(to).into_response(), &c);
    }
    if !blocked {
        crate::password::address_failed(ip.as_deref());
        crate::privacy::audit_as(&state, "anonymous", None, "auth.admin_token_failed", "");
    }
    // Slow down guessing.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    html(
        StatusCode::UNAUTHORIZED,
        openlens_ui::login(
            true,
            crate::oidc::enabled(),
            email_login().is_some(),
            with_password(&state),
        ),
    )
}

/// Sign-in links by email: needs SMTP and the public URL, which the link
/// is built from (never from the request's Host header, which a caller
/// controls). Returns (SMTP URL, sender, public URL).
pub(super) fn email_login() -> Option<(String, String, String)> {
    let (smtp, from) = crate::digest::login_mail()?;
    let base = crate::fixed_public_url()
        .filter(|u| u.starts_with("https://") || u.starts_with("http://localhost"))?;
    Some((smtp, from, base))
}

/// At most one email per address every 10 minutes, and 30 an hour in all.
pub(super) fn email_allowed(state: &AppState, email: &str) -> bool {
    use std::time::{Duration, Instant};
    let now = Instant::now();
    let sent = &state.caches.login_emails;
    let lately = sent
        .get(&email.to_owned())
        .and_then(|v| v.last().copied())
        .is_some_and(|t| now.duration_since(t) < Duration::from_secs(600));
    if lately {
        return false;
    }
    // The empty key holds every send of the last hour.
    let ok = sent
        .update(String::new(), |all| {
            let mut all = all.unwrap_or_default();
            all.retain(|t| now.duration_since(*t) < Duration::from_secs(3600));
            if all.len() >= 30 {
                return (Some(all), false);
            }
            all.push(now);
            (Some(all), true)
        })
        .unwrap_or(false);
    if ok {
        sent.insert(email.to_owned(), vec![now]);
    }
    ok
}

#[derive(Deserialize)]
pub(super) struct EmailForm {
    email: String,
}

/// "Email me a login link": the same answer whether the address has an
/// account or not, and the email goes out in the background.
pub(super) async fn login_email(
    State(state): State<AppState>,
    Form(f): Form<EmailForm>,
) -> Response {
    let done = html(
        StatusCode::OK,
        openlens_ui::message(
            "Check your inbox",
            "If this address was invited, a login link is on its way. It works once, within 15 minutes.",
        ),
    );
    let Some(by) = email_login() else {
        return done;
    };
    let email = f.email.trim().to_lowercase();
    if email.len() > 200 || !email.contains('@') {
        return done;
    }
    tokio::spawn(async move { send_login_link(&state, by, email).await });
    done
}

/// Email a login link to the account with the address `email`, if there is
/// one, `by` what [`email_login`] gives. Plain text alone: the link is written
/// out whole, so the reader sees where it goes.
pub(crate) async fn send_login_link(
    state: &AppState,
    (smtp, from, base): (String, String, String),
    email: String,
) {
    let (st, e) = (state.clone(), email.clone());
    // Only a real, active account counts against the sending budget, so
    // made-up addresses cannot use it up (review of v0.3.0).
    let link = tokio::task::spawn_blocking(move || {
        let u = st.meta.user_by_email(&e).ok()??;
        if u.disabled || !email_allowed(&st, &e) {
            return None;
        }
        st.meta.create_login_link_for(Some(&u.id), 15 * 60).ok()
    })
    .await
    .ok()
    .flatten();
    let Some(token) = link else { return };
    let body = format!(
        "Here is your OpenLens login link. It works once, within 15 minutes:\n\n{base}/l/{token}\n\nIf you did not ask for it, ignore this email.\n"
    );
    let subject = "Your OpenLens login link";
    if let Err(err) = crate::digest::send_mail(&smtp, &from, &[email], subject, &body, None).await {
        tracing::warn!(%err, "login email failed");
    }
}

/// `POST /logout`: ends every session of the signed-in person on the
/// server (SEC-G), not only this browser's cookie, then clears it.
pub(super) async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(id) = auth::session_id(&state, &headers) {
        let st = state.clone();
        let who = id.clone();
        let done = tokio::task::spawn_blocking(move || auth::sign_out(&st, &who))
            .await
            .unwrap_or(false);
        if done {
            crate::privacy::audit_as(&state, &id, None, "auth.signed_out", "");
        }
    }
    let mut r = Redirect::to("/login").into_response();
    for c in auth::clear_cookies() {
        if let Ok(v) = HeaderValue::from_str(&c) {
            r.headers_mut().append(header::SET_COOKIE, v);
        }
    }
    r
}

/// GET of a login link: a "Continue" page that leaves the link valid
/// (#315). It does not look the token up: an expired link shows "Link
/// expired" after the POST, and the GET tells nothing about a token.
pub(super) async fn login_link_page(Path(token): Path<String>) -> Response {
    if token.len() > 100
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return link_expired().await;
    }
    let mut r = html(
        StatusCode::OK,
        openlens_ui::login_continue(&format!("/l/{token}")),
    );
    let h = r.headers_mut();
    h.insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    h.insert(
        axum::http::header::REFERRER_POLICY,
        axum::http::HeaderValue::from_static("no-referrer"),
    );
    r
}

pub(super) async fn link_expired() -> Response {
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    html(
        StatusCode::UNAUTHORIZED,
        openlens_ui::message(
            "Link expired",
            "This login link was already used or has expired. Ask your agent for a new one.",
        ),
    )
}

/// POST of a login link (the "Continue" button): uses it, once.
pub(super) async fn login_link(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(token): Path<String>,
) -> Response {
    let meta = state.meta.clone();
    let who = match tokio::task::spawn_blocking(move || meta.consume_login_link(&token)).await {
        Ok(Ok(Some(user))) => Some(user.unwrap_or_else(|| auth::OWNER.to_owned())),
        _ => None,
    };
    let Some(who) = who else {
        return link_expired().await;
    };
    if who == auth::OWNER {
        // The first start's owner link is used or stale now (D-144).
        let _ = tokio::fs::remove_file(crate::secrets::owner_link_path(&state.data_dir)).await;
    } else {
        let _ = state.meta.touch_sign_in(&who);
    }
    let c = auth::set_cookie(
        &auth::new_session(&state, &who),
        &headers,
        auth::SESSION_SECS,
    );
    // #860: an invited person's first sign-in (no password, no OIDC
    // identity yet) creates their sign-in before anything else.
    let to = if who == auth::OWNER {
        after_owner_login(&state).await
    } else if super::welcome_account::needs_account(&state, &who)
        .await
        .is_some()
    {
        "/welcome/account"
    } else {
        "/"
    };
    with_cookie(Redirect::to(to).into_response(), &c)
}

/// Where the owner goes after logging in: the welcome page while nobody
/// has an account yet (the first setup), else the board.
pub(super) async fn after_owner_login(state: &AppState) -> &'static str {
    let meta = state.meta.clone();
    match tokio::task::spawn_blocking(move || meta.users()).await {
        Ok(Ok(users)) if users.is_empty() => "/welcome",
        _ => "/",
    }
}

/// The welcome page is for the owner session only (admin token or owner
/// link), and only during the first setup (#775): once anyone has an
/// account it redirects to the board, so it can never promote a member.
pub(super) async fn owner_only(state: &AppState, headers: &HeaderMap) -> Option<Response> {
    match auth::session_id(state, headers) {
        Some(id) if id == auth::OWNER => {}
        Some(_) => return Some(Redirect::to("/").into_response()),
        None => return Some(to_login()),
    }
    let meta = state.meta.clone();
    match tokio::task::spawn_blocking(move || meta.users()).await {
        Ok(Ok(users)) if users.is_empty() => None,
        _ => Some(Redirect::to("/").into_response()),
    }
}

fn welcome_view(status: StatusCode, errors: &openlens_ui::FormErrors) -> Response {
    html(
        status,
        openlens_ui::welcome(crate::oidc::enabled(), crate::password::enabled(), errors),
    )
}

pub(super) async fn welcome_page(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = owner_only(&state, &headers).await {
        return r;
    }
    welcome_view(StatusCode::OK, &openlens_ui::FormErrors::new())
}

#[derive(Deserialize)]
pub(super) struct WelcomeForm {
    email: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    again: String,
}

/// Create the owner's admin account (with its password while password
/// sign-in is on), then the coding agent's token, owned by that account
/// (#799: one click less), and continue the session as that user on
/// `/setup/agent`, which shows the token once in the block to paste.
pub(super) async fn welcome_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(f): Form<WelcomeForm>,
) -> Response {
    if let Some(r) = owner_only(&state, &headers).await {
        return r;
    }
    // A failed form keeps the email typed, never the password (#683).
    let failed = |field: &str, m: &str| {
        let errors = openlens_ui::FormErrors::field(field, m).keep("email", &f.email);
        welcome_view(StatusCode::BAD_REQUEST, &errors)
    };
    let password = crate::password::enabled();
    if password && let Err((field, m)) = crate::password::check_new(&f.password, &f.again) {
        return failed(field, m);
    }
    let pw = password.then_some(f.password.as_str());
    match crate::users::create_owner_account(&state, &f.email, pw).await {
        Ok(id) => {
            let made =
                crate::setup::create_agent_token(&state, &headers, "", Some(id.clone()), None)
                    .await;
            let page = match &made {
                Ok(token) => crate::setup::AgentView {
                    token: Some(token.as_str()),
                    ..crate::setup::AgentView::default()
                },
                // The account is made: the page says why the token is not
                // and offers its form.
                Err(m) => crate::setup::AgentView {
                    error: Some(m.as_str()),
                    new: true,
                    ..crate::setup::AgentView::default()
                },
            };
            // The account just made is the instance's first admin.
            let caller = openlens_engine::commands::Caller {
                admin: true,
                ..openlens_engine::commands::Caller::default()
            };
            let r = crate::setup::render(&state, &headers, &caller, &page).await;
            crate::users::with_session(&state, &headers, &id, r)
        }
        Err(m) => failed("email", &m),
    }
}
