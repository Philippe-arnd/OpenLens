//! Tests of the CLI's HTTP client in `main.rs`, kept apart for the file length limit (#307).
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use super::api_error;
use super::client::plain_http_ok;

/// A client, and the server it calls: one scripted answer (status, body)
/// per request, in order. `None` closes the connection without an answer,
/// and so does the server after the last one. Also the first line of each
/// request received, and its body.
pub(crate) fn scripted(
    answers: Vec<Option<(u16, String)>>,
) -> (super::Client, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let client = super::Client::new(Some(server), Some("t".into())).unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let requests = seen.clone();
    std::thread::spawn(move || {
        for answer in answers {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let (mut first, mut length) = (String::new(), 0usize);
            reader.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                let line = line.to_ascii_lowercase();
                if let Some(n) = line.strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body).unwrap();
            let body = String::from_utf8_lossy(&body);
            let request = format!("{} {body}", first.trim());
            requests.lock().unwrap().push(request);
            if let Some((status, text)) = answer {
                let head = format!(
                    "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    text.len()
                );
                let mut stream = reader.into_inner();
                stream.write_all((head + &text).as_bytes()).unwrap();
            }
        }
    });
    (client, seen)
}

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

/// An id or a key typed with a `/` or a `?` cannot change the address: no
/// path segment of `main.rs` or `flags.rs` is a name put in as it is, they
/// go through `query_value`.
#[test]
fn no_path_segment_is_put_in_unencoded() {
    let sources = [include_str!("main.rs"), include_str!("flags.rs")];
    for lit in sources
        .iter()
        .flat_map(|s| s.split('"'))
        .filter(|l| l.starts_with("/api/"))
    {
        let path = lit.split('?').next().unwrap_or("");
        assert!(
            path.split('/')
                .all(|seg| !seg.starts_with('{') || seg == "{}"),
            "{lit}"
        );
    }
}

#[test]
fn sql_and_verify_encode_the_project_id() {
    let refused = || Some((404, "{}".to_owned()));
    let (c, seen) = scripted(vec![refused(), refused()]);
    assert!(c.sql("a/b?c", "SELECT 1").is_err());
    assert!(super::verify(&c, "a/b?c").is_err());
    for first in seen.lock().unwrap().iter() {
        assert!(
            first.starts_with("POST /api/projects/a%2Fb%3Fc/sql "),
            "{first}"
        );
    }
}

/// A feature is asked by its whole name, whatever it holds.
#[test]
fn flows_send_the_feature_as_it_was_typed() {
    let (c, seen) = scripted(vec![Some((200, "{}".to_owned()))]);
    let line = [
        "openlens-cli",
        "--server",
        c.server.as_str(),
        "--token",
        "t",
        "flows",
    ];
    let line = line
        .into_iter()
        .chain(["--from", "R&D #1+é", "--to-success"]);
    let cli = <super::Cli as clap::Parser>::try_parse_from(line).unwrap();
    assert!(super::run(cli).unwrap());
    let seen = seen.lock().unwrap();
    let query = "?from=R%26D%20%231%2B%C3%A9&to=success ";
    assert!(seen[0].contains(query), "{}", seen[0]);
}

/// The command line unlinks a member as the page does, and changes nothing
/// else of them.
#[test]
fn users_unlink_forgets_the_single_sign_on_account_alone() {
    let (c, seen) = scripted(vec![Some((200, "{}".to_owned()))]);
    let line = [
        "openlens-cli",
        "--server",
        c.server.as_str(),
        "--token",
        "t",
        "users",
        "unlink",
        "a/b",
    ];
    let cli = <super::Cli as clap::Parser>::try_parse_from(line).unwrap();
    assert!(super::run(cli).unwrap());
    let seen = seen.lock().unwrap();
    assert!(
        seen[0].starts_with("PATCH /api/users/a%2Fb "),
        "{}",
        seen[0]
    );
    let sent = &seen[0][seen[0].find('{').unwrap()..];
    let sent: serde_json::Value = serde_json::from_str(sent).unwrap();
    assert_eq!(sent, serde_json::json!({"unlink_sign_in": true}));
}

/// `login-link` alone is the owner's link: a role or projects with no
/// email would end in one, open to everything.
#[test]
fn a_role_or_projects_need_the_email_they_are_for() {
    let parses = |args: &[&str]| {
        let line = ["openlens-cli", "login-link"].iter().chain(args);
        <super::Cli as clap::Parser>::try_parse_from(line).is_ok()
    };
    assert!(!parses(&["--role", "viewer", "--projects", "acme"]));
    assert!(!parses(&["--role", "viewer"]));
    assert!(!parses(&["--projects", "acme"]));
    assert!(parses(&[]), "the owner's link, asked for");
    assert!(parses(&["--email", "ann"]));
    assert!(parses(&["--email", "ann", "--projects", "acme"]));
    assert!(parses(&["--email", "ann", "--role", "admin"]));
}

/// A new link for an admin with no `--role` must not say `viewer`: the
/// server would change the access they have.
#[test]
fn a_role_left_out_is_not_sent_as_viewer() {
    let line = ["openlens-cli", "login-link", "--email", "ann"];
    let cli = <super::Cli as clap::Parser>::try_parse_from(line).unwrap();
    let super::Command::LoginLink { role, projects, .. } = cli.command else {
        panic!("another command");
    };
    assert_eq!((role, projects), (None, None));
}

/// An answer the server cut is printed as such.
#[test]
fn sql_reads_whether_the_server_cut_the_answer() {
    let answer = |cut: bool| {
        let body = serde_json::json!({"columns": ["n"], "rows": [{"n": 1}], "truncated": cut});
        Some((200, body.to_string()))
    };
    let (c, _) = scripted(vec![answer(true), answer(false)]);
    let cut = c.sql("a", "SELECT 1").unwrap().to_json();
    assert_eq!(cut["truncated"], true, "{cut}");
    assert_eq!(cut["rows"][0]["n"], 1);
    let whole = c.sql("a", "SELECT 1").unwrap().to_json();
    assert_eq!(whole, serde_json::json!({"rows": [{"n": 1}]}));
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
        include_str!("export.rs"),
        include_str!("flags.rs"),
        include_str!("../../../crates/agentkit/src/mcp.rs"),
        include_str!("../../../crates/agentkit/src/agent_kit.rs"),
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

/// The server refuses a parameter given twice, and `alert-rules drafts
/// --tz` puts the zone in its own path.
#[test]
fn the_zone_is_sent_once() {
    let mut c = super::Client::new(Some("http://localhost:1".into()), Some("t".into())).unwrap();
    c.tz = Some("Europe/Paris".into());
    for (path, zone) in [
        ("/api/projects/p/board", "?tz=Europe%2FParis"),
        ("/api/projects/p/board?env=x", "&tz=Europe%2FParis"),
        ("/api/projects/p/alert-rules/drafts?all=true&tz=UTC", ""),
        ("/api/projects", ""),
    ] {
        assert_eq!(
            c.url("GET", path),
            format!("http://localhost:1{path}{zone}")
        );
    }
    let set = "/api/projects/p/alerts";
    assert_eq!(c.url("PUT", set), format!("http://localhost:1{set}"));
}

/// A time without a zone is given in that of `--tz`: the call that plans it
/// says so.
#[test]
fn a_planned_time_goes_with_its_zone() {
    let done = || Some((200, "{}".to_owned()));
    let (mut c, seen) = scripted(vec![done(), done(), done(), done()]);
    c.tz = Some("Europe/Paris".into());
    let run = |line: &str| {
        let line = line.split(' ').chain(["--start", "2026-12-30 22:00"]);
        let cli = <super::Cli as clap::Parser>::parse_from(line);
        match &cli.command {
            super::Command::Maintenance { action } => super::maintenance::run(&c, action),
            super::Command::Announce { action } => super::announce::run(&c, action),
            _ => Err("another command".into()),
        }
    };
    assert!(run("openlens-cli maintenance schedule --text deploy --minutes 60").unwrap());
    assert!(run("openlens-cli announce post Deploying").unwrap());
    assert!(run("openlens-cli announce edit 1").unwrap());
    let action = super::maintenance::MaintenanceCmd::Extend {
        id: 1,
        minutes: None,
        end: Some("2026-12-30 23:00".into()),
        project: "p".into(),
    };
    assert!(super::maintenance::run(&c, &action).unwrap());
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 4);
    for first in seen.iter() {
        assert!(first.contains("?tz=Europe%2FParis "), "{first}");
    }
}

/// The page of a proxy or of a sign-in is no answer of the API.
#[test]
fn a_page_instead_of_json_is_an_error() {
    let page = || Some((200, "<!doctype html><title>Sign in</title>".to_owned()));
    let guide = Some((200, "# Connecting an app".to_owned()));
    let refused = Some((502, "Bad gateway".to_owned()));
    let (c, _) = scripted(vec![page(), page(), guide, refused]);
    let e = c.sql("p", "SELECT 1").unwrap_err();
    assert!(e.contains("not JSON"), "{e}");
    assert!(c.call("GET", "/agents.md", None).is_err());
    let (_, text) = c.call("GET", "/agents.md", None).unwrap();
    assert_eq!(text, "# Connecting an app");
    let (status, text) = c.call("GET", "/api/setup", None).unwrap();
    assert_eq!((status, text.as_str()), (502, Some("Bad gateway")));
}

/// The server takes two minutes at most, then answers that it stopped. One
/// that is not there is known sooner.
#[test]
fn a_call_waits_for_the_last_answer_of_the_server() {
    let (c, _) = scripted(Vec::new());
    let limits = c.agent.config().timeouts();
    let secs = std::time::Duration::from_secs;
    assert!(limits.global.is_some_and(|t| t > secs(120)));
    assert!(limits.connect.is_some_and(|t| t <= secs(30)));
}

/// Sending a file takes longer than asking a question.
#[test]
fn an_upload_has_more_time_than_another_call() {
    let done = || Some((200, "{}".to_owned()));
    let (mut c, _) = scripted(vec![done(), done()]);
    // Too short for any call that keeps the usual limit.
    c.agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_nanos(1)))
        .build()
        .new_agent();
    let map = Some(super::Body::Text("{}".to_owned()));
    c.call("PUT", "/api/map", map).unwrap();
    let chunk = Some(super::Body::Raw("{}".to_owned()));
    c.call("POST", "/api/chunk", chunk).unwrap();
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
        "http://[::1]:8686",
        "http://[fd12:3456::7]",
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
        "http://[2001:db8::1]:8686",
        "http://[::1",
        "http://2001:db8::1",
        // 8.8.8.8 as one number.
        "http://134744072:8686",
        "http://0x08080808",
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
    let tools = openlens_agentkit::OpenLensTools::new(
        c,
        std::path::Path::new("."),
        std::path::Path::new("."),
        openlens_agentkit::Profile::All,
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

#[test]
fn the_rules_name_only_commands_and_tools_that_exist() {
    let cli = <super::Cli as clap::CommandFactory>::command();
    let words: Vec<&str> = super::RULES_SNIPPET
        .split("openlens-cli ")
        .skip(1)
        .filter_map(|rest| rest.split([' ', '`', ')']).next())
        .collect();
    assert!(words.len() >= 4, "{words:?}");
    for w in words {
        // `release` is the command of #521, built alongside.
        assert!(
            w == "release" || cli.find_subcommand(w).is_some(),
            "the rules name `openlens-cli {w}`, which is not a command"
        );
    }
    let dir = tempfile::tempdir().unwrap();
    let client = super::Client::new(Some("http://localhost:1".into()), Some("t".into())).unwrap();
    let tools = openlens_agentkit::OpenLensTools::new(
        client,
        dir.path(),
        dir.path(),
        openlens_agentkit::Profile::All,
    )
    .unwrap();
    let listed: Vec<&str> = openlens_mcp::Tools::list(&tools)
        .iter()
        .map(|t| t.name)
        .collect();
    for t in [
        "suggested_features",
        "set_feature",
        "stale_flags",
        "release_report",
        "findings",
        "record_finding",
        "alert_rules",
        "set_alert_rule",
    ] {
        assert!(super::RULES_SNIPPET.contains(&format!("`{t}`")), "{t}");
        // `release_report` is the tool of #522, built alongside.
        assert!(
            t == "release_report" || listed.contains(&t),
            "{t} is not a tool"
        );
    }
}
