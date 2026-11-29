//! MCP tools for approval requests (#804, D-130), in the product profile:
//! file a fully prepared command for a person to approve
//! (`approvals.request`) and list the pending ones (`approvals.list`).
//! Each tool calls the route of its command (D-020). Approving and
//! declining are a person's, on the project's *Setup progress* page: no
//! tool does it. [`call`] answers the names it knows.

use openlens_mcp::{Effect, ToolSpec};
use serde_json::{Value, json};

use crate::{Api, Body, query_value};

fn s(args: &Value, k: &str) -> Option<String> {
    args.get(k)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
}

fn send(c: &dyn Api, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    let (st, v) = c.call(method, path, body.map(Body::Json))?;
    if (200..300).contains(&st) {
        Ok(v)
    } else {
        Err(crate::api_error(st, &v))
    }
}

/// `/api/projects/{project}/approvals`.
fn path(args: &Value) -> String {
    let p = s(args, "project").unwrap_or_else(|| "default".into());
    format!("/api/projects/{}/approvals", query_value(&p))
}

/// The tools of this module.
pub(crate) fn specs() -> Vec<ToolSpec> {
    let with = crate::mcp_schema::with;
    vec![
        ToolSpec {
            name: "approval_request",
            effect: Effect::Additive,
            description: "Ask your user to approve one change you prepared, instead of asking them to type it into Settings (#804). Use it for an `onboarding` suggestion with `needs_operator: true`, and for a host rule (a `write` token cannot set one). `command` is one of: `environments.rule` (input `{\"host\", \"env\", \"relabel\"}`: classify a host, `relabel` (default true) moves its events of the last 30 days; never `ignore`), `environments.allow` (`{\"hosts\": [...]}`: the host allow-list, empty turns it off), `alerts.set` (the `alert_set` settings: down, down_wait, traffic, regressions, cert, failing, budget_spent, budget_burn, quiet, health_path, email), `alert_channels.add` (`{\"target\", \"kind\", \"label\", \"format\", \"chat_id\"}`: a channel such as an ntfy topic or a webhook URL, never its key or headers), `status_page.set` (`{\"enabled\", \"slug\", \"components\"}`), `instance_status_page.set` (`{\"enabled\", \"title\", \"projects\"}`), `announcements.send` (`{\"send\": true}`) or `maintenance.schedule` (`{\"start\", \"end\" or \"minutes\", \"components\", \"text\", \"announce\"}`). The input is checked now by the command's own checks, so an invalid one is refused here, never shown to your user; one holding a secret (key, headers, token, password) is refused: secrets stay a person's to set. The project is the request's. Your user sees a sentence OpenLens writes from the command, and your `why` below it as quoted text. Then tell them to approve it at `approve_at` (the project's Setup progress page). At most 20 wait per project; a new request for the same command and target replaces the older one; a request is gone after 7 days. Nothing runs until a person approves.",
            input_schema: json!({"type":"object","properties":with(json!({
                "command": {"description": "The command to run once approved", "type": "string", "enum": ["environments.rule", "environments.allow", "alerts.set", "alert_channels.add", "status_page.set", "instance_status_page.set", "announcements.send", "maintenance.schedule"]},
                "input": {"description": "The command's input, as the command takes it (no `project`: the request's is used)", "type": "object"},
                "why": {"description": "Why you propose it, in one plain sentence for your user (at most 300 characters)", "type": "string", "maxLength": 300}
            })),"required":["command","input"]}),
        },
        ToolSpec {
            name: "approval_list",
            effect: Effect::ReadOnly,
            description: "The approval requests of a project that wait for a person, oldest first (#804): per request its id, command, target, input, the sentence your user sees (`description`), your `why`, who filed it, `requested_at` and `expires_at` (Unix seconds), and `approve_at`, the page where your user approves. A request leaves the list once approved, declined, replaced or expired; `onboarding` lists them across projects under `waiting_on_human`.",
            input_schema: json!({"type":"object","properties":with(json!({}))}),
        },
    ]
}

/// Run the tool `name`, or `None` when it is not one of [`specs`].
pub(crate) fn call(c: &dyn Api, name: &str, args: &Value) -> Option<Result<Value, String>> {
    Some(match name {
        "approval_request" => match s(args, "command") {
            None => Err("command is required".into()),
            Some(command) => {
                let body = json!({
                    "command": command,
                    "input": args.get("input").cloned().unwrap_or_else(|| json!({})),
                    "why": s(args, "why").unwrap_or_default(),
                });
                send(c, "POST", &path(args), Some(body))
            }
        },
        "approval_list" => send(c, "GET", &path(args), None),
        _ => return None,
    })
}
