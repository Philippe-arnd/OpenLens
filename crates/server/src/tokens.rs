//! Administration → API tokens and sessions (#342): list, create (the value is
//! shown once), assign an owner to and revoke scoped API tokens, each
//! through its engine command (#807, D-127), and *Sign out everywhere*,
//! which refuses every session cookie issued so far. Admins only.

use std::sync::atomic::Ordering;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use openlens_engine::commands::tokens::{
    Assign, AssignInput, Create, CreateInput, List, ListInput, Revoke, RevokeInput,
};
use openlens_engine::commands::{Command, Error};
use serde::Deserialize;

use crate::AppState;
use crate::auth;
use crate::web::html_page;

/// What the page shows besides the list.
#[derive(Default)]
struct Shown<'a> {
    created: Option<String>,
    notice: Option<&'a str>,
    error: Option<&'a str>,
    /// A refused creation, with what was typed.
    errors: openlens_ui::FormErrors,
    confirm: Option<openlens_ui::Confirm>,
    /// `?confirm=revoke&item=<id>`: that token's revoke dialog (#681).
    pending: Option<openlens_ui::Pending>,
    owner: Option<String>,
}

async fn render(
    state: &AppState,
    headers: &HeaderMap,
    created: Option<String>,
    notice: Option<&str>,
    error: Option<&str>,
) -> Response {
    let shown = Shown {
        created,
        notice,
        error,
        ..Shown::default()
    };
    render_with(state, headers, shown).await
}

/// [`render`], with the dialog of a destructive action open (#545) or the
/// list filtered by owner.
/// Every handler here took [`crate::access::Admin`], so the caller is an
/// admin of every project even once *Sign out everywhere* has made the
/// request's own cookie stale.
async fn render_with(state: &AppState, headers: &HeaderMap, shown: Shown<'_>) -> Response {
    let caller = openlens_engine::commands::Caller {
        admin: true,
        ..crate::commands::caller(state, headers)
    };
    let mut error = shown.error.map(str::to_owned);
    let mut owner = shown.owner;
    let input = ListInput {
        owner: owner.clone(),
    };
    let listed = match List::run(state, &caller, input).await {
        // An unknown owner in the filter: say so over the whole list.
        Err(Error::Invalid(m)) if owner.is_some() => {
            error = Some(m);
            owner = None;
            List::run(state, &caller, ListInput::default()).await
        }
        other => other,
    };
    let meta = state.meta.clone();
    let loaded = tokio::task::spawn_blocking(move || {
        Ok::<_, openlens_meta::MetaError>((meta.projects()?, meta.users()?))
    })
    .await;
    let (list, (projects, users)) = match (listed, loaded) {
        (Ok(list), Ok(Ok(rest))) => (list, rest),
        _ => {
            return html_page(
                StatusCode::INTERNAL_SERVER_ERROR,
                openlens_ui::message("Unavailable", "The metadata store is unavailable."),
            );
        }
    };
    // The instance owner first, then every enabled member.
    let mut members = vec![(
        openlens_meta::OWNER.to_owned(),
        "Instance owner (admin token)".to_owned(),
    )];
    members.extend(users.into_iter().filter(|u| !u.disabled).map(|u| {
        let who = u.name.unwrap_or_else(|| u.email.clone());
        (u.id, format!("{who} · {}", u.role))
    }));
    let admin_token_agent = crate::setup::status(state, &caller)
        .await
        .and_then(|s| s.admin_token_agent);
    let view = openlens_ui::TokensView {
        tokens: list
            .tokens
            .into_iter()
            .map(|t| openlens_ui::TokenRow {
                id: t.token.id,
                label: t.token.label,
                scope: t.token.scope,
                projects: t.token.projects,
                created_at: t.token.created_at,
                last_used: t.token.last_used,
                last_client: t
                    .token
                    .last_client
                    .as_deref()
                    .map(openlens_engine::commands::setup::client_name),
                owner: t.owner_name,
                unused: t.unused,
                reads_only: t.reads_only,
            })
            .collect(),
        members,
        me: caller.user,
        owner_filter: owner,
        without_owner: list.without_owner,
        projects: projects.into_iter().map(|p| (p.id, p.name)).collect(),
        created: shown.created,
        notice: shown.notice.map(str::to_owned),
        error,
        errors: shown.errors,
        tz: auth::tz_for(state, headers),
        confirm: shown.confirm,
        pending: shown.pending,
        admin_token_agent,
    };
    let status = if view.errors.is_empty() {
        StatusCode::OK
    } else {
        StatusCode::BAD_REQUEST
    };
    let mut r = html_page(status, openlens_ui::tokens(&view));
    // The page can carry a fresh token: never cache it.
    r.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    r
}

/// The page's query: `?confirm=sign-out` opens the dialog of *Sign out
/// everywhere* (whose POST is unchanged), `?confirm=revoke&item=<id>` the
/// one revoking that token (#681); `?owner=` filters the list by owner (a
/// member's id, `owner`, or `none`).
#[derive(Deserialize, Default)]
pub(crate) struct PageQuery {
    #[serde(default)]
    confirm: Option<String>,
    #[serde(default)]
    item: Option<String>,
    #[serde(default)]
    owner: Option<String>,
}

/// `GET /settings/tokens`.
pub(crate) async fn page(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PageQuery>,
) -> Response {
    let shown = Shown {
        confirm: openlens_ui::Confirm::parse(q.confirm.as_deref()),
        pending: openlens_ui::Pending::parse(q.confirm.as_deref(), q.item.as_deref()),
        owner: q.owner.filter(|o| !o.trim().is_empty()),
        ..Shown::default()
    };
    render_with(&state, &headers, shown).await
}

/// `POST /settings/tokens`: create one for a team member; its value is
/// shown once.
pub(crate) async fn create(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    // One `project` field per ticked project (none: every project), which
    // a struct cannot take from a form: read the pairs.
    let pairs: Vec<(String, String)> = serde_urlencoded::from_bytes(&body).unwrap_or_default();
    let (mut label, mut scope, mut owner, mut picked) =
        (String::new(), String::new(), None, Vec::new());
    for (k, v) in pairs {
        match k.as_str() {
            "label" => label = v.trim().to_owned(),
            "scope" => scope = v,
            "owner" => owner = Some(v),
            "project" if picked.len() < 100 => picked.push(v),
            _ => {}
        }
    }
    let typed = openlens_ui::FormErrors::new()
        .keep("token-label", &label)
        .keep("token-owner", owner.as_deref().unwrap_or_default())
        .keep("token-scope", &scope)
        .keep("token-projects", &picked.join(","));
    let refused = |errors| {
        let shown = Shown {
            errors,
            ..Shown::default()
        };
        render_with(&state, &headers, shown)
    };
    if label.is_empty() {
        let errors = typed.with_field("token-label", "Say what the token is for.");
        return refused(errors).await;
    }
    let input = CreateInput {
        scope,
        projects: (!picked.is_empty()).then_some(picked),
        label,
        owner,
    };
    let caller = crate::commands::caller(&state, &headers);
    match Create::run(&state, &caller, input).await {
        Ok(made) => {
            crate::privacy::audit(
                &state,
                &headers,
                None,
                "token.create",
                &format!(
                    "{} {} for {}",
                    made.info.id,
                    made.info.scope,
                    made.info.owner.as_deref().unwrap_or("?")
                ),
            );
            render(&state, &headers, Some(made.token), None, None).await
        }
        Err(Error::Invalid(m)) => refused(typed.with_form(&m)).await,
        Err(_) => refused(typed.with_form("The token could not be created.")).await,
    }
}

#[derive(Deserialize)]
pub(crate) struct OwnerForm {
    #[serde(default)]
    owner: String,
}

/// `POST /settings/tokens/{id}/owner`: give a token to a team member.
pub(crate) async fn assign(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::Form(f): axum::extract::Form<OwnerForm>,
) -> Response {
    let caller = crate::commands::caller(&state, &headers);
    let input = AssignInput { id, owner: f.owner };
    match Assign::run(&state, &caller, input).await {
        Ok(t) => {
            crate::privacy::audit(
                &state,
                &headers,
                None,
                "token.assign",
                &format!("{} to {}", t.id, t.owner.as_deref().unwrap_or("?")),
            );
            render(&state, &headers, None, Some("Owner assigned."), None).await
        }
        Err(Error::Invalid(m)) => render(&state, &headers, None, None, Some(&m)).await,
        Err(_) => render(&state, &headers, None, None, Some("No such token.")).await,
    }
}

/// `POST /settings/tokens/{id}/revoke`, once `revoke` is typed in its
/// dialog (#681).
pub(crate) async fn revoke(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::Form(f): axum::extract::Form<crate::explore::TypedConfirm>,
) -> Response {
    if let Some(no) = f.refused(openlens_ui::Confirm::Revoke, "revoke the token") {
        return no;
    }
    let caller = crate::commands::caller(&state, &headers);
    match Revoke::run(&state, &caller, RevokeInput { id }).await {
        Ok(done) => {
            crate::privacy::audit(&state, &headers, None, "token.revoke", &done.revoked);
            render(&state, &headers, None, Some("Token revoked."), None).await
        }
        _ => render(&state, &headers, None, None, Some("No such token.")).await,
    }
}

/// `POST /settings/sessions/revoke`: every session cookie issued so far
/// stops working; the admin's own session is issued again so they stay in.
/// API tokens and the admin token keep working.
pub(crate) async fn sign_out_everywhere(
    _: crate::access::Admin,
    crate::access::Signed(v): crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let next = state.session_gen.load(Ordering::Relaxed).saturating_add(1);
    let meta = state.meta.clone();
    let saved = tokio::task::spawn_blocking(move || {
        meta.set_setting("session_generation", &next.to_string())
    })
    .await;
    if !matches!(saved, Ok(Ok(()))) {
        return render(
            &state,
            &headers,
            None,
            None,
            Some("Could not sign out the other sessions."),
        )
        .await;
    }
    state.session_gen.store(next, Ordering::Relaxed);
    crate::privacy::audit(&state, &headers, None, "sessions.revoke", &next.to_string());
    let cookie = auth::set_cookie(
        &auth::new_session(&state, &v.id),
        &headers,
        auth::SESSION_SECS,
    );
    let mut r = render(
        &state,
        &headers,
        None,
        Some("Every other session is signed out."),
        None,
    )
    .await;
    if let Ok(c) = axum::http::HeaderValue::from_str(&cookie) {
        r.headers_mut().append(axum::http::header::SET_COOKIE, c);
    }
    r
}

/// The generation in force, read once at start (`0` before any sign-out).
/// An error stops the start: taking it for `0` would accept the sessions
/// an earlier *Sign out everywhere* ended.
pub fn session_generation(meta: &openlens_meta::Meta) -> Result<u64, String> {
    match meta.setting("session_generation") {
        Ok(None) => Ok(0),
        Ok(Some(v)) => v
            .parse()
            .map_err(|_| "the stored session generation is not a number".to_owned()),
        Err(e) => Err(format!("the session generation cannot be read: {e}")),
    }
}
