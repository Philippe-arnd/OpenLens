//! What the app answers when no route matches or a request runs out of
//! time (#679): a page inside the shell for a person, a JSON error for an
//! `/api` client. Never an empty body. And what an `/api` client gets when
//! the framework refuses its request before the handler runs (#1188).

use std::time::Duration;

use axum::extract::Request;
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;

/// How long pages, the API and Ask (a few model rounds) may run.
pub(crate) const PAGE_DEADLINE: Duration = Duration::from_secs(120);

/// An `/api` path (the `/api/v1` prefix is rewritten to `/api` first).
fn is_api(path: &str) -> bool {
    path == "/api" || path.starts_with("/api/")
}

/// The router's fallback: no route has this URL.
pub(crate) async fn not_found(req: Request) -> Response {
    if is_api(req.uri().path()) {
        return crate::apierr::json(StatusCode::NOT_FOUND, "No such endpoint.");
    }
    crate::web::html_page(
        StatusCode::NOT_FOUND,
        openlens_ui::message(
            "Not found",
            "There is no page at this address. It may have moved, or the link has a typo.",
        ),
    )
}

/// The longest refusal read, in bytes: the framework quotes the value it
/// refused. A longer one is answered without its detail.
const MAX_REFUSAL: usize = 16 * 1024;

/// How the framework's text starts when the body is not JSON.
const NOT_JSON: &str = "Failed to parse the request body as JSON: ";

/// Under `/api`, turns the framework's refusal of a body, a query or a
/// path (plain text) into the API's error body, with the same status and
/// the other headers kept. Handlers answer JSON, so any other text there
/// is a refusal.
pub(crate) async fn refusals(req: Request, next: Next) -> Response {
    let api = is_api(req.uri().path());
    let r = next.run(req).await;
    let text = r
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/plain"));
    if !api || !text || !matches!(r.status().as_u16(), 400 | 413 | 415 | 422) {
        return r;
    }
    let (mut parts, body) = r.into_parts();
    let said = axum::body::to_bytes(body, MAX_REFUSAL)
        .await
        .unwrap_or_default();
    let message = refusal(parts.status, &String::from_utf8_lossy(&said));
    let (json, body) = crate::apierr::json(parts.status, message).into_parts();
    parts.headers.remove(header::CONTENT_LENGTH);
    parts.headers.extend(json.headers);
    Response::from_parts(parts, body)
}

/// What to fix, from the framework's text `said`. That text quotes the
/// value refused, which may be a secret: only the names our own types
/// declare and the position in the body are taken from it.
fn refusal(status: StatusCode, said: &str) -> String {
    match status.as_u16() {
        413 => return "The request body is larger than this endpoint accepts.".into(),
        415 => {
            return "Send the body as JSON, with the header `content-type: application/json`."
                .into();
        }
        _ => {}
    }
    let (what, detail) = [
        (NOT_JSON, "The body is not valid JSON"),
        (
            "Failed to deserialize the JSON body into the target type: ",
            "The JSON body has a missing field or a value of the wrong type",
        ),
        (
            "Failed to deserialize query string: ",
            "The query has a missing parameter or a value of the wrong type",
        ),
    ]
    .iter()
    .find_map(|(start, what)| said.strip_prefix(start).map(|detail| (*what, detail)))
    .unwrap_or((
        "The request could not be read: check its address and body",
        "",
    ));
    let mut about = Vec::new();
    let (detail, at) = match detail.rsplit_once(" at line ") {
        Some((d, at)) if position(at) => (d, Some(at)),
        _ => (detail, None),
    };
    // Text that is not JSON may break in a field nobody declared.
    let detail = if said.starts_with(NOT_JSON) {
        ""
    } else {
        detail
    };
    // `field.inner: why`: the first name is one the endpoint declares.
    let field = detail.split_once(": ").and_then(|(path, why)| {
        let name = path.split(['.', '[']).next().filter(|n| is_name(n))?;
        Some((name, why))
    });
    let why = field.map_or(detail, |(_, why)| why);
    if let Some((name, _)) = field
        && !why.starts_with("unknown field ")
    {
        about.push(format!("`{name}`"));
    }
    for (start, problem) in [
        ("missing field `", "is missing"),
        ("duplicate field `", "is given twice"),
    ] {
        let name = why
            .strip_prefix(start)
            .and_then(|n| n.strip_suffix('`'))
            .filter(|n| is_name(n));
        if let Some(name) = name {
            about.push(format!("`{name}` {problem}"));
        }
    }
    // After the last `, expected `: what the endpoint takes, in its words.
    let quotes = [
        "invalid type: ",
        "invalid value: ",
        "unknown variant ",
        "unknown field ",
    ];
    if quotes.iter().any(|q| why.starts_with(q))
        && let Some((_, expected)) = why.rsplit_once(", expected ")
    {
        about.push(format!("expected {expected}"));
    }
    if let Some(at) = at {
        about.push(format!("at line {at}"));
    }
    if about.is_empty() {
        format!("{what}.")
    } else {
        format!("{what}: {}.", about.join(", "))
    }
}

/// `<line> column <column>`.
fn position(at: &str) -> bool {
    let number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    at.split_once(" column ")
        .is_some_and(|(line, column)| number(line) && number(column))
}

/// A field name as our types spell them.
fn is_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 40
        && n.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Stops a request after [`PAGE_DEADLINE`] and says why (504: the server
/// gave up, not the client).
pub(crate) async fn deadline(req: Request, next: Next) -> Response {
    within(PAGE_DEADLINE, req, next).await
}

async fn within(limit: Duration, req: Request, next: Next) -> Response {
    let api = is_api(req.uri().path());
    match tokio::time::timeout(limit, next.run(req)).await {
        Ok(r) => r,
        Err(_) => timed_out(api, limit),
    }
}

fn timed_out(api: bool, limit: Duration) -> Response {
    let secs = limit.as_secs();
    if api {
        return crate::apierr::with_code(
            StatusCode::GATEWAY_TIMEOUT,
            "busy",
            format!(
                "The request took longer than {secs} s and was stopped. Ask for a shorter period, or run the board as a job (POST /api/projects/{{project}}/board/jobs)."
            ),
        );
    }
    crate::web::html_page(
        StatusCode::GATEWAY_TIMEOUT,
        openlens_ui::message(
            "This page took too long",
            &format!(
                "Building it took longer than {secs} seconds, so the server stopped. Pick a shorter period, or open the board for this period and choose Run it: a board job works in the background and keeps the result for an hour."
            ),
        ),
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use axum::Router;
    use axum::body::Body;
    use tower::ServiceExt;

    async fn slow(path: &str) -> (StatusCode, String, String) {
        let app = Router::new()
            .fallback(std::future::pending::<&'static str>)
            .layer(axum::middleware::from_fn(|req, next| {
                within(Duration::from_millis(20), req, next)
            }));
        let r = app
            .oneshot(Request::get(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = r.status();
        let ty = r
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_owned();
        let body = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
        (status, ty, String::from_utf8_lossy(&body).into_owned())
    }

    #[test]
    fn a_refusal_names_the_field_and_never_the_value() {
        let json = "Failed to deserialize the JSON body into the target type: ";
        let on = |detail: &str| refusal(StatusCode::UNPROCESSABLE_ENTITY, detail);
        let m = on(&format!(
            "{json}limits.days: invalid type: string \"s3cret, expected x\", expected i64 at line 1 column 20"
        ));
        assert!(!m.contains("s3cret"), "{m}");
        assert!(
            m.contains("`limits`, expected i64, at line 1 column 20"),
            "{m}"
        );
        let m = on(&format!("{json}missing field `url` at line 1 column 2"));
        assert!(m.contains("`url` is missing"), "{m}");
        // Nothing we can vouch for: nothing is quoted.
        for odd in [
            format!("{json}s3cret"),
            format!("{json}s3cret at line 4"),
            format!("{NOT_JSON}s3cret: expected ident at line 1 column 9"),
            format!("{json}S3cret key: invalid type: s3cret"),
            format!("{json}s3cret: unknown field `s3cret`, expected `url`"),
            "Invalid URL: Cannot parse `s3cret` to a `i64`".to_owned(),
            "s3cret".to_owned(),
        ] {
            assert!(!on(&odd).to_lowercase().contains("s3cret"), "{odd}");
        }
    }

    #[tokio::test]
    async fn a_slow_page_explains_the_timeout_in_html() {
        let (status, ty, body) = slow("/p/default/funnels").await;
        assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
        assert!(ty.starts_with("text/html"), "{ty}");
        assert!(body.contains("<h1") && body.contains("shorter period"));
    }

    #[tokio::test]
    async fn a_slow_api_call_answers_json() {
        let (status, ty, body) = slow("/api/projects/default/events").await;
        assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
        assert!(ty.starts_with("application/json"), "{ty}");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["code"], "busy");
    }
}
