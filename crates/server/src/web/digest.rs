//! The Digest page, and the reader's choice to get it by email (#1446).

use openlens_engine::commands::digest::{self as choice, EmailInput, Subscribe, Unsubscribe};
use openlens_engine::commands::{Caller, Command, Error};
use openlens_ui::DigestEmail;

use super::*;

/// `GET /p/{id}/digest[?week=]`.
pub(super) async fn digest_page(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<crate::digest::DigestQuery>,
) -> Response {
    let Some(p) = project(&state, id).await else {
        return html(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let cannot_show = |e: &str| {
        html(
            StatusCode::BAD_REQUEST,
            openlens_ui::message("Can't show that", e),
        )
    };
    let week = match q.week() {
        Ok(week) => week,
        Err(why) => return cannot_show(&why),
    };
    match crate::digest::compute(&state, &p, &crate::public_url(&headers), week).await {
        Ok((d, _)) => {
            // The texts are read for this page only, and only for a reader
            // who may read them: the digest itself never holds one.
            let caller = crate::commands::caller(&state, &headers);
            let quotes = openlens_engine::digest_quotes(&state, &caller, &p.id, &d.week).await;
            let quotes = quotes.inspect_err(|err| {
                tracing::warn!(project = %p.id, %err, "digest: the texts not read");
            });
            let info = openlens_ui::ProjectInfo {
                id: &p.id,
                name: &p.name,
                key: &p.api_key,
            };
            let view = openlens_ui::DigestView {
                digest: &d,
                quotes: quotes.as_deref().ok(),
                email: email(&state, &caller, &p.id),
            };
            html(StatusCode::OK, openlens_ui::digest(&info, &view))
        }
        Err(e) => cannot_show(&e.to_string()),
    }
}

/// What the page says about the email to this reader.
fn email(state: &AppState, caller: &Caller, project: &str) -> DigestEmail {
    let mail = crate::digest::readiness();
    if let Some(what) = mail.to_set() {
        return match mail {
            _ if caller.detail => DigestEmail::ToSet(what),
            choice::Mail::NoSender => DigestEmail::NoSender,
            _ => DigestEmail::Nothing,
        };
    }
    let read = choice::person(&state.meta, caller).and_then(|me| {
        let Some(me) = me else {
            return Ok(DigestEmail::Nobody);
        };
        if openlens_engine::owners::receives(&me, &crate::digest::recipients()) {
            return Ok(DigestEmail::BySettings);
        }
        let on = state.meta.reads_digest(project, &me.id)?;
        Ok(DigestEmail::Choice(on))
    });
    read.unwrap_or_else(|err| {
        tracing::warn!(project, %err, "digest: the reader's choice not read");
        DigestEmail::Unread
    })
}

/// The choice of the form.
#[derive(Deserialize)]
pub(super) struct EmailForm {
    #[serde(default)]
    email: String,
}

/// `POST /p/{id}/digest/email`: anyone who may open the project, for
/// themselves.
pub(super) async fn digest_email(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<EmailForm>,
) -> Response {
    let caller = crate::commands::caller(&state, &headers);
    let input = EmailInput {
        project: id.clone(),
    };
    let (name, done) = match f.email.as_str() {
        "on" => (
            Subscribe::NAME,
            Subscribe::run(&state, &caller, input).await,
        ),
        "off" => (
            Unsubscribe::NAME,
            Unsubscribe::run(&state, &caller, input).await,
        ),
        _ => return refused(StatusCode::BAD_REQUEST, "Say on or off."),
    };
    match done {
        Ok(_) => {
            crate::privacy::audit(&state, &headers, Some(&id), name, crate::digest::OWN);
            Redirect::to(&format!("/p/{}/digest", openlens_ui::url_enc(&id))).into_response()
        }
        Err(e @ Error::NotFound) => refused(StatusCode::NOT_FOUND, &e.to_string()),
        Err(e @ Error::Storage(_)) => refused(StatusCode::SERVICE_UNAVAILABLE, &e.to_string()),
        Err(e) => refused(StatusCode::UNPROCESSABLE_ENTITY, &e.to_string()),
    }
}

fn refused(status: StatusCode, why: &str) -> Response {
    html(status, openlens_ui::message("Nothing changed", why))
}
