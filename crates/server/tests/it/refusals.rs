//! What the API answers when a request cannot be read at all (#1188).

use super::*;

/// Sends `body` to the API with the admin token.
async fn send(
    h: &Harness,
    method: &str,
    uri: &str,
    content_type: Option<&str>,
    body: impl Into<Body>,
) -> axum::response::Response {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", "Bearer adm_test");
    if let Some(t) = content_type {
        req = req.header("content-type", t);
    }
    router(h.state.clone())
        .oneshot(req.body(body.into()).unwrap())
        .await
        .unwrap()
}

#[tokio::test]
async fn a_request_the_framework_refuses_gets_the_apis_error_body() {
    let h = harness();
    let json = Some("application/json");
    let flags = "/api/projects/default/churn/flags";
    let long = format!(r#"{{"idle_days":"{}"}}"#, "hunter2".repeat(10_000));
    let huge = format!(r#"{{"sql":"{}"}}"#, "x".repeat(3 * 1024 * 1024));
    let cases = [
        (
            "POST",
            flags,
            json,
            r#"{"idle_days":"#.to_owned(),
            400,
            "invalid_request",
            "line 1",
        ),
        (
            "POST",
            flags,
            json,
            r#"{"idle_days":"hunter2"}"#.to_owned(),
            422,
            "invalid_request",
            "expected",
        ),
        // The framework quotes the whole value: too long to be read.
        (
            "POST",
            flags,
            json,
            long,
            422,
            "invalid_request",
            "could not be read",
        ),
        (
            "POST",
            flags,
            None,
            "{}".to_owned(),
            415,
            "invalid_request",
            "content-type",
        ),
        (
            "POST",
            "/api/projects/default/sql",
            json,
            huge,
            413,
            "too_large",
            "larger",
        ),
        (
            "GET",
            "/api/projects/default/routes?days=hunter2",
            None,
            String::new(),
            400,
            "invalid_request",
            "`days`",
        ),
        (
            "GET",
            "/api/v1/projects/default/routes?days=hunter2",
            None,
            String::new(),
            400,
            "invalid_request",
            "`days`",
        ),
    ];
    for (method, uri, content_type, body, status, code, says) in cases {
        let r = send(&h, method, uri, content_type, body).await;
        assert_eq!(r.status().as_u16(), status, "{method} {uri}");
        let header = |k: &str| {
            let v = r.headers().get(k).and_then(|v| v.to_str().ok());
            v.unwrap_or_default().to_owned()
        };
        assert_eq!(header("content-type"), "application/json", "{uri}");
        assert_eq!(header("cache-control"), "no-store", "{uri}");
        let text = body_text(r).await;
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["code"], code, "{uri}: {text}");
        let message = v["message"].as_str().unwrap();
        assert!(message.contains(says), "{uri}: {message}");
        assert!(!text.contains("hunter2"), "the value sent back: {message}");
    }
}
