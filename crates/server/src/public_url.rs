//! The public address of this server, and the forwarded headers it trusts.

use super::*;

/// The fixed public base URL of this server (`OPENLENS_PUBLIC_URL`, or
/// `SERVICE_URL_OPENLENS`), without a trailing slash, when one is set:
/// what background passes put in the links they write (#575).
#[must_use]
pub fn fixed_public_url() -> Option<String> {
    first_url([
        std::env::var("OPENLENS_PUBLIC_URL").ok(),
        std::env::var("SERVICE_URL_OPENLENS").ok(),
    ])
}

/// The first address given, without a trailing slash.
pub(crate) fn first_url(from: [Option<String>; 2]) -> Option<String> {
    let url = from.into_iter().find_map(given)?;
    given(Some(url.trim_end_matches('/').to_owned()))
}

/// Public base URL of this server as the client sees it: the fixed
/// `OPENLENS_PUBLIC_URL` (or `SERVICE_URL_OPENLENS`) when one is set,
/// otherwise the request's `Host`, with `X-Forwarded-Host` and
/// `X-Forwarded-Proto` honoured only because [`trusted_headers_layer`] has
/// already stripped both from any connection that is not a trusted proxy
/// (SEC-06).
pub(crate) fn public_url(headers: &axum::http::HeaderMap) -> String {
    if let Some(fixed) = fixed_public_url() {
        return fixed;
    }
    let host = headers
        .get("x-forwarded-host")
        .or_else(|| headers.get("host"))
        .and_then(|v| v.to_str().ok())
        .filter(|h| {
            h.len() < 256
                && h.chars()
                    .all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c))
        })
        .unwrap_or("localhost:8686");
    let proto = match headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
    {
        Some("https") => "https",
        _ => "http",
    };
    format!("{proto}://{host}")
}

/// SEC-06: strip `X-Forwarded-Host` and `X-Forwarded-Proto` from any
/// connection that is not [`capture::trusted_proxy`], before anything else
/// in the app (the CSRF same-origin check, [`public_url`], the session
/// cookie, the OIDC redirect) can read them. A request with no
/// `ConnectInfo` (a direct local call, as in most tests) is treated as
/// trusted, the same as everywhere else this server decides who to trust.
///
/// Also sets the response headers that follow from the same public URL:
/// HSTS when it is HTTPS, `nosniff` on every response (D-136), and, on
/// `/api`, `no-store` since those responses carry session-authenticated
/// JSON.
pub(crate) async fn trusted_headers_layer(
    mut req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::http::{HeaderValue, header};

    let trusted = req
        .extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .is_none_or(|c| capture::trusted_proxy(c.0.ip()));
    if !trusted {
        req.headers_mut().remove("x-forwarded-host");
        req.headers_mut().remove("x-forwarded-proto");
    }
    let https = public_url(req.headers()).starts_with("https://");
    let api = req.uri().path().starts_with("/api");
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    if https {
        h.insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000"),
        );
    }
    // Every response (D-136): under `script-src 'self'`, a same-origin
    // response that is not JavaScript (JSON, CSV, text) must never run as a
    // script.
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if api {
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    res
}
