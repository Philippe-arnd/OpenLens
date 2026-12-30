//! MCP tools for API tokens (#807, D-127), in the operations profile:
//! list them with their owners and last use (`tokens.list`), create one
//! for a team member (`tokens.create`), give one to a member
//! (`tokens.assign`) and revoke one (`tokens.revoke`). Each tool calls the
//! route of its command (D-020) and needs the admin token or an `admin`
//! API token. [`call`] answers the names it knows.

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

fn required(args: &Value, k: &str) -> Result<String, String> {
    s(args, k).ok_or_else(|| format!("{k} is required"))
}

fn send(c: &dyn Api, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    let (st, v) = c.call(method, path, body.map(Body::Json))?;
    if (200..300).contains(&st) {
        Ok(v)
    } else {
        Err(crate::api_error(st, &v))
    }
}

const OWNER: &str = "A team member's id or email, or `owner` (the instance owner)";

/// The tools of this module.
pub(crate) fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "tokens",
            effect: Effect::ReadOnly,
            description: "The instance's API tokens (never their values), the same list as Administration → API tokens: per token its id, label, scope (read, write, admin, or erase: only erases people, in its one project), projects (null: every project), owner (a member's id, `owner`, or null for a token made before tokens had owners) and owner_name, created_at, last_used and last_client (null: never used), and `unused` (not used for 90 days: worth revoking; tokens never expire on their own). `without_owner` counts the tokens with no owner. Every token stays within its owner's rights: a disabled member's tokens are refused until they are enabled, a removed member's are revoked. Needs the admin token.",
            input_schema: json!({"type":"object","properties":{
                "owner": {"description": "Only this owner's tokens: a team member's id or email, `owner`, or `none` for the tokens without owner", "type": "string"}
            }}),
        },
        ToolSpec {
            name: "create_token",
            effect: Effect::Additive,
            description: "Create an API token for a team member, within their rights: its projects must be among the member's (a token for every project needs a member who sees every project) and only an admin may own an `admin` token, and only an admin or an App maintainer a `write` token (a viewer, `read` only). `erase` is for the server of an app that erases people by itself (#1235): it makes one call, `DELETE /api/projects/{project}/people/{id}/forget`, in exactly one project, reads nothing, and its owner is an admin (`owner` lasts longest: a member's tokens go with them). The value is returned once and never shown again: hand it to its owner through a private channel, never in a ticket or a log. Needs the admin token.",
            input_schema: json!({"type":"object","properties":{
                "scope": {"description": "read (enough for an MCP client), write (also changes projects: wiring, map, releases, flags), admin, or erase (only erases people, in one project)", "type": "string", "enum": ["read", "write", "admin", "erase"]},
                "projects": {"description": "The projects it may reach. Left out: every project; an empty list is refused. `erase`: exactly one", "type": "array", "items": {"type": "string"}, "maxItems": 100},
                "label": {"description": "What it is for, shown in the list (at most 100 characters)", "type": "string", "maxLength": 100},
                "owner": {"description": "Who it belongs to (default: the owner of the token this server runs with). A team member's id or email, or `owner`", "type": "string"}
            },"required":["scope","label"]}),
        },
        ToolSpec {
            name: "set_token_owner",
            effect: Effect::Destructive,
            description: "Give an API token to a team member (one made before tokens had owners, or one changing hands), within their rights, as when it is created. Needs the admin token.",
            input_schema: json!({"type":"object","properties":{
                "id": {"description": "The token's id (tok_…), from `tokens`", "type": "string"},
                "owner": {"description": OWNER, "type": "string"}
            },"required":["id","owner"]}),
        },
        ToolSpec {
            name: "revoke_token",
            effect: Effect::Destructive,
            description: "Revoke an API token: it stops working at once. Needs the admin token.",
            input_schema: json!({"type":"object","properties":{
                "id": {"description": "The token's id (tok_…), from `tokens`", "type": "string"}
            },"required":["id"]}),
        },
    ]
}

/// Run the tool `name`, or `None` when it is not one of [`specs`].
pub(crate) fn call(c: &dyn Api, name: &str, args: &Value) -> Option<Result<Value, String>> {
    Some(match name {
        "tokens" => {
            let path = match s(args, "owner") {
                Some(o) => format!("/api/tokens?owner={}", query_value(&o)),
                None => "/api/tokens".to_owned(),
            };
            send(c, "GET", &path, None)
        }
        "create_token" => required(args, "scope").and_then(|scope| {
            // No list means every project: a list that cannot be read is
            // refused, never left out.
            let projects = args.get("projects").filter(|p| !p.is_null());
            if projects.is_some_and(|p| {
                p.as_array()
                    .is_none_or(|a| a.iter().any(|x| !x.is_string()))
            }) {
                return Err("projects must be an array of project ids. No token was made".into());
            }
            let body = json!({
                "scope": scope,
                "projects": projects,
                "label": s(args, "label").unwrap_or_default(),
                "owner": s(args, "owner"),
            });
            send(c, "POST", "/api/tokens", Some(body))
        }),
        "set_token_owner" => required(args, "id").and_then(|id| {
            let owner = required(args, "owner")?;
            let path = format!("/api/tokens/{}/owner", query_value(&id));
            send(c, "PUT", &path, Some(json!({ "owner": owner })))
        }),
        "revoke_token" => required(args, "id").and_then(|id| {
            send(
                c,
                "DELETE",
                &format!("/api/tokens/{}", query_value(&id)),
                None,
            )
        }),
        _ => return None,
    })
}
