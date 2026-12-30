//! The stylesheet and the favicon.

use super::*;

pub(super) async fn favicon() -> Response {
    (
        [
            (header::CONTENT_TYPE, "image/svg+xml"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        openlens_ui::FAVICON,
    )
        .into_response()
}

/// The stylesheet at its old, unhashed URL, for pages cached before #579:
/// a short cache, since its content changes with each release.
pub(super) async fn css() -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=3600"),
        ],
        openlens_ui::CSS.as_str(),
    )
        .into_response()
}

/// The stylesheet at its content-hashed URL (#579), cached for a year: a
/// new release links a new name. Only the current name answers.
pub(super) async fn css_hashed(Path(file): Path<String>) -> Response {
    if file != openlens_ui::css_file() {
        return StatusCode::NOT_FOUND.into_response();
    }
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        ],
        openlens_ui::CSS.as_str(),
    )
        .into_response()
}
