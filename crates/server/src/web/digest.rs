//! The Digest page.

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
    let mailed = std::env::var("OPENLENS_SMTP_URL").is_ok_and(|s| !s.is_empty())
        && std::env::var("OPENLENS_DIGEST_TO").is_ok_and(|s| s.contains('@'));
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
                mailed,
            };
            html(StatusCode::OK, openlens_ui::digest(&info, &view))
        }
        Err(e) => cannot_show(&e.to_string()),
    }
}
