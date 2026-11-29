//! Tests of the CLI's HTTP client in `main.rs`, kept apart for the file length limit (#307).
use super::{api_error, plain_http_ok};

/// `/api/projects/{project}/flows?{}` as `/api/projects/{}/flows`.
fn template(path: &str) -> String {
    path.split('/')
        .map(|seg| {
            if seg.starts_with('{') {
                "{}".to_owned()
            } else {
                seg.split(['?', '{']).next().unwrap_or("").to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Every API path the CLI and its MCP tools call is in the server's
/// OpenAPI document (#312), so a renamed route fails here, not in use.
#[test]
fn every_path_the_cli_calls_is_in_the_contract() {
    let doc = openlens_server::openapi_document();
    let known: std::collections::BTreeSet<String> = doc["paths"]
        .as_object()
        .unwrap()
        .keys()
        .map(|p| template(&format!("/api{p}")))
        .collect();
    let mut checked = 0;
    for src in [
        include_str!("main.rs"),
        include_str!("mcp.rs"),
        include_str!("agent_kit.rs"),
    ] {
        for lit in src
            .split('"')
            .filter(|l| l.starts_with("/api/") && !l.ends_with('/'))
        {
            assert!(
                known.contains(&template(lit)),
                "{lit} is not in /api/openapi.json"
            );
            checked += 1;
        }
    }
    assert!(checked > 40, "found only {checked} paths");
}

#[test]
fn errors_are_read_from_their_code_not_their_text() {
    let v = serde_json::json!({"code": "not_found", "message": "unknown project", "error": "x"});
    assert_eq!(api_error(404, &v), "not found (HTTP 404): unknown project");
    let old = serde_json::json!({"error": "boom"});
    assert_eq!(api_error(400, &old), "HTTP 400: boom");
    let busy = serde_json::json!({"code": "busy", "message": "m"});
    assert!(api_error(503, &busy).starts_with("the server is busy"));
}

#[test]
fn plain_http_only_stays_inside() {
    for ok in [
        "http://localhost:8686",
        "http://127.0.0.1:8686",
        "http://lens-openlens:8686",
        "http://lens-openlens.default.svc:8686",
        "http://lens-openlens.default.svc.cluster.local:8686/",
        "http://10.0.3.7:8686",
        "http://192.168.1.20",
    ] {
        assert!(plain_http_ok(ok), "{ok}");
    }
    for no in [
        "http://lens.example.com",
        "http://8.8.8.8:8686",
        "http://evil.com@lens-openlens:8686.example.com",
        "http://svc.example.com",
        "https://lens.example.com",
        "http://",
    ] {
        assert!(!plain_http_ok(no), "{no}");
    }
}

/// Every call names the CLI, and the MCP client once `initialize` said
/// who it is (#778); a client name cannot break the header's format.
#[test]
fn calls_name_the_cli_and_the_mcp_client() {
    let c = super::Client::new(Some("https://ol.example.com".into()), Some("t".into())).unwrap();
    let me = concat!("openlens-cli/", env!("CARGO_PKG_VERSION"));
    assert_eq!(c.client_header(), me);
    let tools = crate::mcp::OpenLensTools::new(
        c,
        std::path::Path::new("."),
        std::path::Path::new("."),
        crate::mcp_profile::Profile::All,
    )
    .unwrap();
    let req = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"clientInfo": {"name": "Claude Code (beta)\n", "version": "2.1"}}});
    assert!(openlens_mcp::handle(&tools, "openlens", "0", &req).is_some());
    assert_eq!(
        tools.client.client_header(),
        format!("Claude Code beta/2.1 ({me})")
    );
}
