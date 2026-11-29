//! My profile → API tokens (#807, D-127): a signed-in person's own tokens
//! through `tokens.list`, and revoking one through `tokens.revoke` once
//! `revoke` is typed in its dialog (#681). Only one's own: the commands run
//! as a member, never as an admin, whoever reads the page.

use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use openlens_engine::commands::tokens::{List, ListInput, Revoke, RevokeInput};
use openlens_engine::commands::{Caller, Command, Error};
use serde::Deserialize;

use crate::AppState;
use crate::web::html_page;

/// The reader as the caller of the token commands: themselves, never an
/// admin, so the page lists and revokes their own tokens only.
fn own(state: &AppState, headers: &HeaderMap) -> Caller {
    Caller {
        admin: false,
        ..crate::commands::caller(state, headers)
    }
}

async fn render(
    state: &AppState,
    headers: &HeaderMap,
    status: StatusCode,
    view: openlens_ui::MyTokensView,
) -> Response {
    let caller = own(state, headers);
    let input = ListInput {
        owner: caller.user.clone(),
    };
    let Ok(list) = List::run(state, &caller, input).await else {
        return html_page(
            StatusCode::INTERNAL_SERVER_ERROR,
            openlens_ui::message("Unavailable", "The metadata store is unavailable."),
        );
    };
    let tokens = list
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
        .collect();
    let mut r = html_page(
        status,
        openlens_ui::my_tokens(&openlens_ui::MyTokensView { tokens, ..view }),
    );
    r.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    r
}

/// `?revoke=<id>` opens the dialog revoking that token; `?done=revoked`
/// says it is gone.
#[derive(Deserialize, Default)]
pub(crate) struct PageQuery {
    #[serde(default)]
    revoke: Option<String>,
    #[serde(default)]
    done: Option<String>,
}

/// `GET /me/tokens`.
pub(crate) async fn page(
    _: crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PageQuery>,
) -> Response {
    let view = openlens_ui::MyTokensView {
        tokens: Vec::new(),
        revoke: q.revoke.filter(|id| !id.is_empty() && id.len() <= 200),
        notice: (q.done.as_deref() == Some("revoked")).then(|| "Token revoked.".to_owned()),
        error: None,
    };
    render(&state, &headers, StatusCode::OK, view).await
}

#[derive(Deserialize, Default)]
pub(crate) struct ConfirmForm {
    #[serde(default)]
    confirm: String,
}

/// `POST /me/tokens/{id}/revoke`, once `revoke` is typed in its dialog:
/// 403 for a token that is not the reader's.
pub(crate) async fn revoke(
    _: crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<ConfirmForm>,
) -> Response {
    if !f.confirm.trim().eq_ignore_ascii_case("revoke") {
        let view = openlens_ui::MyTokensView {
            tokens: Vec::new(),
            revoke: Some(id),
            notice: None,
            error: Some("Type revoke in the confirmation to revoke the token.".to_owned()),
        };
        return render(&state, &headers, StatusCode::BAD_REQUEST, view).await;
    }
    match Revoke::run(&state, &own(&state, &headers), RevokeInput { id }).await {
        Ok(done) => {
            crate::privacy::audit(&state, &headers, None, "token.revoke", &done.revoked);
            Redirect::to("/me/tokens?done=revoked").into_response()
        }
        Err(Error::NotFound) => html_page(
            StatusCode::FORBIDDEN,
            openlens_ui::message(
                "Not your token",
                "You can revoke only your own tokens, listed on My profile → API tokens.",
            ),
        ),
        Err(_) => html_page(
            StatusCode::INTERNAL_SERVER_ERROR,
            openlens_ui::message("Unavailable", "The token could not be revoked. Try again."),
        ),
    }
}
