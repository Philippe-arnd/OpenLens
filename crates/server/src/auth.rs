//! Dashboard and API authentication.
//!
//! - API: `Authorization: Bearer <admin token>`.
//! - Dashboard: a session cookie `<expiry>.<user>.<hmac>` signed with the
//!   session key (HMAC-SHA256). `user` is `owner` (admin token, owner links)
//!   or a user id (D-016); a removed user's sessions stop working at once.
//!   The signature covers the session generation: *Sign out everywhere*
//!   (#342) bumps it, and every cookie issued before stops working.
//!   Signing out ends every session of that person (SEC-G): the time is
//!   stored (`users.signed_out_at`, the setting `owner_signed_out_at` for
//!   the owner) and cookies issued until then are refused.
//!   Stateless otherwise, and survives restarts.
//! - One-time login links (`/l/<token>`) for handing the board to a PM.

use axum::http::HeaderMap;
use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::{AppState, token_matches};

/// Cookie name over plain HTTP (local or behind an untrusted proxy).
pub(crate) const COOKIE: &str = "ol_session";
/// Cookie name over HTTPS (SEC-06): the `__Host-` prefix makes the browser
/// refuse the cookie without `Secure`, `Path=/` and no `Domain`, which is
/// exactly what [`set_cookie`] already sends.
pub(crate) const HOST_COOKIE: &str = "__Host-ol_session";
/// Session lifetime: 30 days.
pub(crate) const SESSION_SECS: i64 = 30 * 24 * 3600;

pub(crate) fn sign(key: &str, msg: &str) -> String {
    // HMAC accepts keys of any length, so this cannot fail.
    match Hmac::<Sha256>::new_from_slice(key.as_bytes()) {
        Ok(mut mac) => {
            mac.update(msg.as_bytes());
            hex::encode(mac.finalize().into_bytes())
        }
        Err(_) => String::new(),
    }
}

/// The owner: whoever holds the admin token.
pub(crate) const OWNER: &str = openlens_meta::OWNER;

/// Who is looking at the dashboard.
#[derive(Debug, Clone)]
pub(crate) struct Viewer {
    /// Can change things (flags, users).
    pub admin: bool,
    /// An App maintainer (#844): wires their projects (app address, host
    /// rules, feature map, releases, flags, surveys), nothing else.
    pub maintainer: bool,
    /// Projects they may see (`None`: all).
    pub projects: Option<Vec<String>>,
    /// `OWNER` or the user's id.
    pub id: String,
    /// The time zone they read times in, if they chose one (#215).
    pub tz: Option<String>,
}

impl Viewer {
    /// May this viewer wire their projects (#844): an admin or an App
    /// maintainer.
    pub(crate) fn can_wire(&self) -> bool {
        self.admin || self.maintainer
    }

    /// May this viewer see `project`?
    pub(crate) fn can_see(&self, project: &str) -> bool {
        self.projects
            .as_ref()
            .is_none_or(|p| p.iter().any(|x| x == project))
    }
}

/// The setting holding when the owner last signed out (SEC-G).
const OWNER_SIGNED_OUT: &str = "owner_signed_out_at";

/// When `user` (`OWNER` or a user id) last signed out, if ever. An error
/// is no answer: the caller must not take it for "never".
fn signed_out_at(state: &AppState, user: &str) -> openlens_meta::Result<Option<i64>> {
    if user == OWNER {
        let at = state.meta.setting(OWNER_SIGNED_OUT)?;
        Ok(at.and_then(|v| v.parse().ok()))
    } else {
        state.meta.signed_out_at(user)
    }
}

/// Sign `user` out of every session issued until now (SEC-G; blocking).
pub(crate) fn sign_out(state: &AppState, user: &str) -> bool {
    let now = chrono::Utc::now().timestamp();
    if user == OWNER {
        state
            .meta
            .set_setting(OWNER_SIGNED_OUT, &now.to_string())
            .is_ok()
    } else {
        state.meta.set_signed_out_at(user, now).unwrap_or(false)
    }
}

/// A fresh session cookie value for `user` (`OWNER` or a user id). A
/// session started in the second its user signed out is dated one second
/// later, so the sign-out does not refuse it.
pub(crate) fn new_session(state: &AppState, user: &str) -> String {
    let now = chrono::Utc::now().timestamp();
    let issued = signed_out_at(state, user)
        .ok()
        .flatten()
        .map_or(now, |at| now.max(at + 1));
    let exp = issued + SESSION_SECS;
    format!(
        "{exp}.{user}.{}",
        sign(&state.session_key, &session_msg(state, exp, user))
    )
}

/// What a session cookie signs. Generation 0 (no sign-out yet) keeps the
/// message format of earlier releases; the key is `.session.key`, so the
/// upgrade from v0.2 (signed with the admin token) signs everyone out once.
fn session_msg(state: &AppState, exp: i64, user: &str) -> String {
    match state.session_gen.load(std::sync::atomic::Ordering::Relaxed) {
        0 => format!("session:{exp}:{user}"),
        g => format!("session:{g}:{exp}:{user}"),
    }
}

/// The user a session cookie belongs to, if it is valid.
fn session_user(state: &AppState, value: &str) -> Option<String> {
    let (exp, rest) = value.split_once('.')?;
    let exp_n = exp.parse::<i64>().ok()?;
    if exp_n <= chrono::Utc::now().timestamp() {
        return None;
    }
    // `<expiry>.<hmac>` cookies from before users existed are refused.
    let (user, sig) = rest.split_once('.')?;
    let ok = user.len() <= 120
        && token_matches(
            sig,
            &sign(&state.session_key, &session_msg(state, exp_n, user)),
        );
    if !ok {
        return None;
    }
    // Issued at or before the person's last sign-out (SEC-G): ended. When
    // the store cannot say, the session is refused.
    match signed_out_at(state, user) {
        Ok(None) => {}
        Ok(Some(at)) if exp_n - SESSION_SECS > at => {}
        Ok(Some(_)) | Err(_) => return None,
    }
    Some(user.to_owned())
}

/// The session cookie's value, under either name (SEC-06): `__Host-…` when
/// the browser got it over HTTPS, the plain name otherwise.
fn session_cookie(headers: &HeaderMap) -> Option<String> {
    cookie(headers, HOST_COOKIE).or_else(|| cookie(headers, COOKIE))
}

/// Who the session cookie belongs to (`OWNER` or a user id), if valid.
pub(crate) fn session_id(state: &AppState, headers: &HeaderMap) -> Option<String> {
    session_user(state, &session_cookie(headers)?)
}

/// The logged-in dashboard viewer, if any.
pub(crate) fn viewer(state: &AppState, headers: &HeaderMap) -> Option<Viewer> {
    let id = session_user(state, &session_cookie(headers)?)?;
    if id == OWNER {
        return Some(Viewer {
            admin: true,
            maintainer: false,
            projects: None,
            tz: state.meta.setting("owner_timezone").ok().flatten(),
            id,
        });
    }
    let u = state.meta.user(&id).ok()??;
    if u.disabled {
        return None;
    }
    // A password change or reset signs out the sessions issued before it
    // (#428); refused too when the store cannot say.
    if let Some(changed) = state.meta.password_changed_at(&id).ok()? {
        let issued = session_cookie(headers)
            .and_then(|v| v.split('.').next()?.parse::<i64>().ok())
            .map_or(0, |exp| exp - SESSION_SECS);
        if issued < changed {
            return None;
        }
    }
    Some(Viewer {
        admin: u.role == "admin",
        maintainer: u.role == "maintainer",
        projects: u.projects,
        id,
        tz: u.timezone,
    })
}

/// The time zone this request reads times and days in (#858): the
/// browser's (the `tz` cookie its script sets), else the zone in the
/// viewer's My profile, else UTC. Storage stays UTC; this only shows.
pub(crate) fn tz_for(state: &AppState, headers: &HeaderMap) -> String {
    browser_zone(headers)
        .or_else(|| {
            viewer(state, headers)
                .and_then(|v| v.tz)
                .filter(|t| t.parse::<chrono_tz::Tz>().is_ok())
        })
        .unwrap_or_else(|| "UTC".to_owned())
}

/// The zone of the `tz` cookie when it names a zone chrono-tz knows, as
/// that zone's own name. Anything else (too long, odd characters, an
/// unknown or made-up zone) is ignored, never echoed.
pub(crate) fn browser_zone(headers: &HeaderMap) -> Option<String> {
    let raw = cookie(headers, "tz")?;
    if raw.is_empty()
        || raw.len() > 64
        || !raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/_+-".contains(&b))
    {
        return None;
    }
    raw.parse::<chrono_tz::Tz>()
        .ok()
        .map(|z| z.name().to_owned())
}

pub(crate) fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all("cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.to_owned())
}

/// Is the request from a logged-in dashboard user?
pub(crate) fn has_session(state: &AppState, headers: &HeaderMap) -> bool {
    viewer(state, headers).is_some()
}

/// Does the request carry the admin bearer token, or a scoped API token
/// that [`crate::scopes::layer`] checked for this request?
pub(crate) fn has_bearer(state: &AppState, headers: &HeaderMap) -> bool {
    let admin = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .is_some_and(|t| crate::admin_token_matches(state, t.trim()));
    admin
        || headers
            .get(crate::scopes::MARK)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| token_matches(v, &crate::scopes::mark(state)))
}

/// `Set-Cookie` header value for a session: `__Host-ol_session` (SEC-06)
/// when served over HTTPS, else the plain `ol_session`, never both.
pub(crate) fn set_cookie(value: &str, headers: &HeaderMap, max_age: i64) -> String {
    let secure = crate::public_url(headers).starts_with("https://");
    let name = if secure { HOST_COOKIE } else { COOKIE };
    format!(
        "{name}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}{}",
        if secure { "; Secure" } else { "" }
    )
}

/// Both possible session cookies, expired: used on sign-out so a cookie
/// set under one name (for instance before a scheme change) does not
/// outlive it.
pub(crate) fn clear_cookies() -> [String; 2] {
    [
        format!("{COOKIE}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0"),
        format!("{HOST_COOKIE}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0; Secure"),
    ]
}
