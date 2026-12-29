//! MCP over Streamable HTTP (#780, D-123): `POST /mcp` takes one JSON-RPC
//! message and answers one JSON response, with the same tools as
//! `openlens-cli mcp` (`openlens_agentkit`). No event stream: `GET` and
//! `DELETE` answer 405, as the protocol allows.
//!
//! - Only API tokens (`olt_…`): the admin token is refused, so an agent
//!   always holds a revocable credential. No cookie is read.
//! - Each tool calls this server's own router in-process with the
//!   caller's token: scopes, project limits, audit and errors are the REST
//!   API's, with no second copy of any rule (rule 10).
//! - No file access at all (rule 15): the map comes as `content`.
//! - An `Origin`, when sent, must be this server's (DNS rebinding).
//! - At most `MAX_CALLS` messages are answered at once; the others wait
//!   their turn.
//! - A message is at most `openlens_mcp::MAX_LINE` (4 MB), as over stdio.

use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderName, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use openlens_agentkit::{Api, Body, OpenLensTools, Profile};
use serde::Deserialize;
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::AppState;

pub(crate) fn routes() -> Router<AppState> {
    Router::new().route("/mcp", post(serve).get(no_stream).delete(no_stream))
}

/// The largest answer read from the router for one tool call.
const MAX_ANSWER: usize = 16 * 1024 * 1024;

/// How many messages are answered at once. Each holds a thread of the
/// blocking pool (512 threads) while the calls it makes need others: kept
/// well below the pool, they always find one.
pub(crate) const MAX_CALLS: usize = 32;

/// `GET` and `DELETE /mcp`: no event stream, no session to end.
async fn no_stream() -> Response {
    let mut r = refused(
        StatusCode::METHOD_NOT_ALLOWED,
        "this MCP endpoint answers POST only (one JSON-RPC message, one JSON answer)",
    );
    r.headers_mut()
        .insert(header::ALLOW, HeaderValue::from_static("POST"));
    r
}

fn refused(status: StatusCode, message: &str) -> Response {
    crate::apierr::json(status, message)
}

/// A JSON-RPC error answer (HTTP 200, as the protocol wants).
fn rpc_error(id: Value, code: i64, message: &str) -> Response {
    axum::Json(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }))
        .into_response()
}

#[derive(Deserialize)]
struct McpQuery {
    profile: Option<String>,
}

/// The client an `initialize` names, as the `x-openlens-client` header
/// says it (#778): short printable ASCII.
fn client_of(msg: &Value) -> Option<String> {
    if msg["method"] != "initialize" {
        return None;
    }
    let info = &msg["params"]["clientInfo"];
    let clean = |v: &Value| -> String {
        v.as_str()
            .unwrap_or_default()
            .chars()
            .filter(|c| c.is_ascii_graphic() || *c == ' ')
            .filter(|c| !matches!(c, '(' | ')'))
            .take(30)
            .collect::<String>()
            .trim()
            .to_owned()
    };
    let (name, version) = (clean(&info["name"]), clean(&info["version"]));
    (!name.is_empty()).then(|| {
        if version.is_empty() {
            format!("{name} (mcp http)")
        } else {
            format!("{name}/{version} (mcp http)")
        }
    })
}

/// `POST /mcp`.
async fn serve(
    State(state): State<AppState>,
    Query(q): Query<McpQuery>,
    req: axum::extract::Request,
) -> Response {
    let headers = req.headers().clone();
    let ip = crate::scopes::address(req.extensions(), &headers);
    if headers.get(header::ORIGIN).is_some() && !crate::flags::same_origin(&headers) {
        return refused(StatusCode::FORBIDDEN, "this Origin is not this server's");
    }
    let Some(token) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|t| t.trim().to_owned())
        .filter(|t| t.starts_with("olt_"))
    else {
        return refused(
            StatusCode::UNAUTHORIZED,
            "an API token (olt_…) is required: create one on Get started → Connect your coding agent",
        );
    };
    let profile = match q.profile.as_deref() {
        None | Some("product") => Profile::Product,
        Some("ops") => Profile::Ops,
        Some("all") => Profile::All,
        Some(_) => return refused(StatusCode::BAD_REQUEST, "profile is product, ops or all"),
    };
    let Ok(bytes) = axum::body::to_bytes(req.into_body(), openlens_mcp::MAX_LINE).await else {
        return rpc_error(Value::Null, -32600, "the message is over 4 MB");
    };
    let Ok(msg) = serde_json::from_slice::<Value>(&bytes) else {
        return rpc_error(
            Value::Null,
            -32700,
            "parse error: send one JSON-RPC message",
        );
    };
    if !msg.is_object() {
        return rpc_error(Value::Null, -32600, "send one JSON-RPC message per request");
    }
    // The token must exist; `initialize` also records the client (#778).
    // As on the API: `scopes::layer` refuses the address once its failure
    // budget is used up (D-141).
    let client = client_of(&msg);
    match crate::scopes::api_token(&state, ip.as_deref(), token.clone(), client).await {
        // Not even the list of tools (D-300).
        Ok(Some(t)) if t.scope == openlens_meta::ERASE => {
            return refused(StatusCode::FORBIDDEN, crate::scopes::ONLY_ERASES);
        }
        Ok(Some(_)) => {}
        Ok(None) => return refused(StatusCode::UNAUTHORIZED, "unknown or revoked token"),
        Err(r) => return *r,
    }
    let Ok(turn) = state.caches.mcp_calls.clone().acquire_owned().await else {
        return refused(StatusCode::SERVICE_UNAVAILABLE, "the server is stopping");
    };
    let api = InProcess {
        rt: tokio::runtime::Handle::current(),
        app: crate::router(state.clone()),
        auth: format!("Bearer {token}"),
        // As the client sees this server, for the links in the answers.
        // `trusted_headers_layer` kept the forwarded ones from a trusted
        // proxy only.
        seen_as: [
            header::HOST,
            HeaderName::from_static("x-forwarded-host"),
            HeaderName::from_static("x-forwarded-proto"),
        ]
        .into_iter()
        .filter_map(|n| headers.get(&n).cloned().map(|v| (n, v)))
        .collect(),
    };
    let answer = tokio::task::spawn_blocking(move || {
        // Held by the thread, which goes on when the client has left.
        let _turn = turn;
        let tools = OpenLensTools::without_files(api, profile);
        openlens_mcp::handle(&tools, "openlens", env!("CARGO_PKG_VERSION"), &msg)
    })
    .await;
    match answer {
        Ok(Some(v)) => axum::Json(v).into_response(),
        // A notification: nothing to answer.
        Ok(None) => StatusCode::ACCEPTED.into_response(),
        Err(_) => refused(StatusCode::INTERNAL_SERVER_ERROR, "the tool call failed"),
    }
}

/// The API the tools call: this server's router, in-process, with the
/// caller's token (run on a blocking thread). Each POST is its own
/// exchange, so the client is recorded on the token at `initialize`.
struct InProcess {
    rt: tokio::runtime::Handle,
    app: Router,
    auth: String,
    seen_as: Vec<(HeaderName, HeaderValue)>,
}

impl Api for InProcess {
    fn call(&self, method: &str, path: &str, body: Option<Body>) -> Result<(u16, Value), String> {
        let method = Method::from_bytes(method.as_bytes()).map_err(|e| e.to_string())?;
        let (kind, bytes) = match body {
            Some(Body::Json(v)) => (Some("application/json"), v.to_string().into_bytes()),
            Some(Body::Text(t)) => (Some("text/plain"), t.into_bytes()),
            Some(Body::Raw(t)) => (None, t.into_bytes()),
            None => (None, Vec::new()),
        };
        let mut req = axum::http::Request::builder()
            .method(method)
            .uri(path)
            .header(header::AUTHORIZATION, &self.auth);
        for (name, value) in &self.seen_as {
            req = req.header(name, value);
        }
        if let Some(k) = kind {
            req = req.header(header::CONTENT_TYPE, k);
        }
        let req = req
            .body(axum::body::Body::from(bytes))
            .map_err(|e| e.to_string())?;
        let app = self.app.clone();
        self.rt.block_on(async move {
            // The router never fails: its errors are responses.
            let resp = match app.oneshot(req).await {
                Ok(r) => r,
                Err(never) => match never {},
            };
            let status = resp.status().as_u16();
            let bytes = axum::body::to_bytes(resp.into_body(), MAX_ANSWER)
                .await
                .map_err(|e| e.to_string())?;
            let text = String::from_utf8_lossy(&bytes);
            let value =
                serde_json::from_str(&text).unwrap_or_else(|_| Value::String(text.into_owned()));
            Ok((status, value))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialize_names_its_client_in_short_ascii() {
        let init = |info: Value| json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"clientInfo": info}});
        assert_eq!(
            client_of(&init(json!({"name": "claude-code", "version": "2.1"}))).as_deref(),
            Some("claude-code/2.1 (mcp http)")
        );
        assert_eq!(
            client_of(&init(json!({"name": "Cür(sor)\n"}))).as_deref(),
            Some("Crsor (mcp http)")
        );
        assert!(client_of(&init(json!({"name": ""}))).is_none());
        assert!(client_of(&json!({"method": "tools/list"})).is_none());
    }
}
