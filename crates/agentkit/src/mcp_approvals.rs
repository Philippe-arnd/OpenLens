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
            name: "request_approval",
            effect: Effect::Additive,
            description: "Ask your user to approve one change you prepared that makes something public, sends data outside or changes what the app's users see, instead of asking them to type it into Settings (#804). Use it for an `onboarding` suggestion with `needs_operator: true` that needs no secret. `command` and its `input`: `status_page.set` (`{\"enabled\", \"slug\", \"components\"}`), `instance_status_page.set` (`{\"enabled\", \"title\", \"projects\"}`, with a token for every project), `alert_channels.add` (`{\"target\", \"kind\", \"label\", \"format\", \"chat_id\"}`: an ntfy topic or a webhook URL), `announcements.send` (`{\"send\": true}`), `mood.set` (`{\"on\": true}`), `tickets.target` (`{\"repo\": \"owner/name\"}`, the project's GitHub repository; empty unlinks it) or `orders.set`, a standing order (`{\"rule\": an active alert rule's key, \"reaction\": flag_off, survey_pause or mood_pause, \"target\": the flag's or survey's key, \"days\": 1 to 90, \"max_runs\": 1 to 5, \"note\"}`). The input is checked now: an invalid one is refused here, and so is one holding a secret (key, headers, token, password), which stays a person's to set. Then send your user to `approve_at`: nothing runs until a person approves.",
            input_schema: json!({"type":"object","properties":with(json!({
                "command": {"description": "The command to run once approved", "type": "string", "enum": ["status_page.set", "instance_status_page.set", "alert_channels.add", "announcements.send", "mood.set", "orders.set", "tickets.target"]},
                "input": {"description": "The command's input, as the command takes it (no `project`: the request's is used)", "type": "object"},
                "why": {"description": "Why you propose it, in one plain sentence for your user (at most 300 characters)", "type": "string", "maxLength": 300}
            })),"required":["command","input"]}),
        },
        ToolSpec {
            name: "list_approvals",
            effect: Effect::ReadOnly,
            description: "The approval requests of a project that wait for a person, oldest first (#804): per request its id, command, target, input, the sentence your user sees (`description`), your `why`, who filed it, `requested_at` and `expires_at` (Unix seconds), and `approve_at`, the page where your user approves. A request leaves the list once approved, declined, replaced or expired. Needs an admin token for every project (only an instance admin lists them, and a channel's `input` holds its whole address, masked in `description`); with a `write` token, read `onboarding`'s `waiting_on_human`, the same requests across projects.",
            input_schema: json!({"type":"object","properties":with(json!({}))}),
        },
    ]
}

/// Run the tool `name`, or `None` when it is not one of [`specs`].
pub(crate) fn call(c: &dyn Api, name: &str, args: &Value) -> Option<Result<Value, String>> {
    Some(match name {
        "request_approval" => match s(args, "command") {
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
        "list_approvals" => send(c, "GET", &path(args), None),
        _ => return None,
    })
}
