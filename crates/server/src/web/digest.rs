//! The Digest page.

use super::*;

pub(super) async fn digest_page(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let Some(p) = project(&state, id).await else {
        return html(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let mailed = std::env::var("OPENLENS_SMTP_URL").is_ok_and(|s| !s.is_empty())
        && std::env::var("OPENLENS_DIGEST_TO").is_ok_and(|s| s.contains('@'));
    match crate::digest::compute(&state, &p, &crate::public_url(&headers), None).await {
        Ok((d, _)) => {
            let info = openlens_ui::ProjectInfo {
                id: &p.id,
                name: &p.name,
                key: &p.api_key,
            };
            html(StatusCode::OK, openlens_ui::digest(&info, &d, mailed))
        }
        Err(e) => html(
            StatusCode::BAD_REQUEST,
            openlens_ui::message("Can't show that", &e.to_string()),
        ),
    }
}
