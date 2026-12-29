//! What a call that is not what the tool asked for does, through
//! [`openlens_mcp::handle`] as an agent sends it: refused before any
//! request when it cannot be read, and told what was done when a later
//! change of the same call is refused.

use std::sync::Mutex;

use serde_json::{Value, json};

use crate::{Api, Body, OpenLensTools, Profile};

/// Keeps every request; the one whose line starts with `refuses` gets a
/// 400, the others an answer with an id.
struct Server {
    refuses: &'static str,
    asked: Mutex<Vec<String>>,
}

impl Api for Server {
    fn call(&self, method: &str, path: &str, body: Option<Body>) -> Result<(u16, Value), String> {
        let line = match body {
            Some(Body::Json(v)) => format!("{method} {path} {v}"),
            _ => format!("{method} {path}"),
        };
        let refused = !self.refuses.is_empty() && line.starts_with(self.refuses);
        self.asked.lock().unwrap().push(line);
        if refused {
            return Ok((400, json!({ "error": "not today" })));
        }
        Ok((200, json!({ "id": 7 })))
    }
}

/// The requests of a call to `tool`, and its error when it has one.
fn call_with(refuses: &'static str, tool: &str, args: &Value) -> (Vec<String>, Option<String>) {
    let server = Server {
        refuses,
        asked: Mutex::default(),
    };
    let tools = OpenLensTools::without_files(server, Profile::All);
    let req = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": tool, "arguments": args}});
    let reply = openlens_mcp::handle(&tools, "openlens", "0", &req).unwrap();
    let result = &reply["result"];
    let text = result["content"][0]["text"].as_str().unwrap();
    let answer: Value = serde_json::from_str(openlens_mcp::unwrap_envelope(text).unwrap()).unwrap();
    let error = (result["isError"] == true).then(|| answer["error"].as_str().unwrap().to_owned());
    let asked = std::mem::take(&mut *tools.client.asked.lock().unwrap());
    (asked, error)
}

fn call(tool: &str, args: &Value) -> (Vec<String>, Option<String>) {
    call_with("", tool, args)
}

/// Each of these ran on a default before, and said that it had worked.
#[test]
fn an_argument_of_the_wrong_type_is_refused_before_any_request() {
    for (tool, args, named) in [
        (
            "set_flag",
            json!({"key": "new-nav", "rollout": 100,
                "rules": [{"property": "plan", "op": "in", "values": ["pro"]}]}),
            "`rules[0]`",
        ),
        (
            "set_flag",
            json!({"key": "new-nav", "rules": "plan in pro"}),
            "`rules`",
        ),
        (
            "set_flag",
            json!({"key": "new-nav", "enabled": "off"}),
            "`enabled`",
        ),
        (
            "update_flag",
            json!({"key": "new-nav", "enabled": true, "rollout": "half"}),
            "`rollout`",
        ),
        (
            "set_availability_target",
            json!({"target": "99.9%"}),
            "`target`",
        ),
        ("check_in", json!({"slug": "nightly", "ms": "2 s"}), "`ms`"),
        ("incidents", json!({"before": [12]}), "`before`"),
        ("errors", json!({"release": 1.1}), "`release`"),
        (
            "create_token",
            json!({"scope": "write", "label": "ci", "projects": "acme"}),
            "`projects`",
        ),
        (
            "create_login_link",
            json!({"email": ["ann"], "role": "viewer"}),
            "`email`",
        ),
    ] {
        let (asked, error) = call(tool, &args);
        let error = error.unwrap_or_default();
        assert!(error.contains(named), "{tool} {args}: {error}");
        assert!(asked.is_empty(), "{tool} {args}: {asked:?}");
    }
}

/// A value that says the same thing in another type is read as it is
/// declared, and what was taken before still is.
#[test]
fn an_argument_that_can_be_read_is_read() {
    for (tool, args, asked_for) in [
        (
            "set_flag",
            json!({"key": "k", "enabled": "false"}),
            r#""enabled":false"#,
        ),
        (
            "update_flag",
            json!({"key": "k", "rollout": "20"}),
            r#""rollout":20"#,
        ),
        (
            "set_availability_target",
            json!({"target": "0.999"}),
            r#""target":0.999"#,
        ),
        (
            "set_availability_target",
            json!({"target": null}),
            r#""target":null"#,
        ),
        (
            "check_in",
            json!({"slug": "nightly", "ms": 1500.0}),
            r#""ms":1500"#,
        ),
        ("incidents", json!({"before": "12"}), "before=12"),
        // Texts and numbers alike, as before.
        (
            "evidence_compare",
            json!({"measure": "errors", "release": 14, "effect": "0.05"}),
            "release=14&effect=0.05",
        ),
        // A null is an argument not given, one the tool does not know is
        // left alone.
        (
            "create_token",
            json!({"scope": "read", "label": "ci", "projects": null, "why": ["x"]}),
            r#""projects":null"#,
        ),
        (
            "create_token",
            json!({"scope": "read", "label": "ci", "projects": ["acme"]}),
            r#""projects":["acme"]"#,
        ),
    ] {
        let (asked, error) = call(tool, &args);
        assert_eq!(error, None, "{tool} {args}");
        assert!(asked[0].contains(asked_for), "{tool} {args}: {asked:?}");
    }
}

/// Every project is what a token gets without a list: a list that cannot
/// be read is refused by the tool too, whoever calls it.
#[test]
fn a_token_is_never_made_wider_than_asked() {
    for projects in [json!("acme"), json!({"id": "acme"}), json!(["acme", null])] {
        let args = json!({"scope": "write", "label": "ci", "projects": projects});
        let error = crate::mcp_tokens::call(&crate::Offline, "create_token", &args)
            .unwrap()
            .unwrap_err();
        assert!(error.contains("projects must be"), "{args}: {error}");
    }
}

/// Without an email the link is the owner's, so a call that says whom it
/// is for makes none.
#[test]
fn a_limited_invitation_never_becomes_an_owner_link() {
    for args in [
        json!({"role": "viewer"}),
        json!({"projects": ["acme"]}),
        json!({"role": "viewer", "projects": ["acme"], "email": null}),
        json!({"role": "viewer", "email": " "}),
        json!({"email": ""}),
    ] {
        let (asked, error) = call("create_login_link", &args);
        assert!(error.is_some_and(|e| e.contains("`email`")), "{args}");
        assert!(asked.is_empty(), "{args}: {asked:?}");
    }
    let (asked, error) = call("create_login_link", &json!({}));
    assert_eq!(
        (asked.len(), error),
        (1, None),
        "the owner's link, asked for"
    );
    let invite = json!({"email": "ann", "role": "viewer", "projects": ["acme"]});
    let (asked, error) = call("create_login_link", &invite);
    assert_eq!(error, None);
    assert!(asked[0].contains(r#""projects":["acme"]"#), "{asked:?}");
}

/// Every argument is read before the first change: a corrected call sent
/// again does not add the channel twice.
#[test]
fn set_alerts_changes_nothing_when_one_argument_is_missing() {
    let add = json!({"target": "ops-alerts"});
    for wrong in [
        json!({"add_channel": add, "update_channel": {}}),
        json!({"add_channel": add, "update_channel": {"label": "x"}, "down": true}),
        json!({"add_channel": add, "remove_channel": "the first"}),
        json!({"add_channel": add, "test_channel": {}}),
        json!({"add_channel": add, "inherit": "maybe"}),
    ] {
        let (asked, error) = call("set_alerts", &wrong);
        assert!(error.is_some(), "{wrong}");
        assert!(asked.is_empty(), "{wrong}: {asked:?}");
    }
}

/// The error of a later change says which ones were made.
#[test]
fn a_call_that_stops_half_way_says_what_it_did() {
    let done = |refuses: &'static str, tool: &str, args: &Value| {
        let (asked, error) = call_with(refuses, tool, args);
        let error = error.unwrap();
        assert!(error.contains("not today"), "{error}");
        assert!(asked.len() > 1, "{asked:?}");
        error.split_once("Already done").map(|(_, d)| d.to_owned())
    };
    let said = done(
        "PUT /api/projects/app/alerts",
        "set_alerts",
        &json!({"project": "app", "add_channel": {"target": "ops-alerts"}, "down_wait": 5}),
    );
    assert!(said.is_some_and(|d| d.contains("add_channel (id 7)")));
    let said = done(
        "DELETE /api/projects/app/jobs/nightly",
        "set_jobs",
        &json!({"project": "app", "in_availability": true, "remove": "nightly"}),
    );
    assert!(said.is_some_and(|d| d.contains("in_availability")));
    let moved = json!({"project": "app", "host": "app.example.com", "env": "production",
        "relabel": "old.example.com", "dry_run": false});
    let said = done(
        "POST /api/projects/app/environments",
        "manage_environments",
        &moved,
    );
    assert!(said.is_some_and(|d| d.contains("rules")));
    // A preview is no change: nothing to say but the error.
    let (_, error) = call_with(
        "POST /api/projects/app/environments/allow",
        "manage_environments",
        &json!({"project": "app", "relabel": "old.example.com", "allow": ["app.example.com"]}),
    );
    let error = error.unwrap();
    assert!(!error.contains("Already done"), "{error}");
}
