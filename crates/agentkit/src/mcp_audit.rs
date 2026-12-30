//! The MCP tool over `audit.list` (#1414): who did what on this instance. It
//! calls the route of its command (D-020). [`call`] answers the names it
//! knows.

use openlens_mcp::{Effect, ToolSpec};
use serde_json::{Value, json};

use crate::mcp_commands::get;
use crate::{Api, query_value};

/// The entries of an answer when the agent asks for no number.
const LIMIT: u64 = 100;

/// The tools of this module.
pub(crate) fn specs() -> Vec<ToolSpec> {
    vec![ToolSpec {
        name: "audit_log",
        effect: Effect::ReadOnly,
        description: "Who changed what on this instance, newest first (admin token): users, tokens, settings, alerts, goals, flags, storage, exports, erasures. Each entry has its code (`action`, such as `goal.set`), what was set (`detail`), when (`at`, Unix seconds), the project, and who (`by`: `name`, `kind` of person, token, server or unknown, and the `owner` of a token). When there may be more, `before` is the number to give for the next page. It names members of your user's team: do not copy the names elsewhere. Nothing can change or remove an entry.",
        input_schema: json!({"type":"object","properties":{
            "text":{"type":"string","description":"In the code, the detail, the project or who did it"},
            "project":{"type":"string","description":"One project id; none given: the whole instance"},
            "actor":{"type":"string","description":"A part of a name, an email or a token's label"},
            "before":{"type":"integer","description":"The entries older than this id: `before` of the last answer"},
            "limit":{"type":"integer","minimum":1,"maximum":1000,"description":"How many (default 100)"}
        }}),
    }]
}

/// Run the tool `name`, or `None` when it is not one of [`specs`].
pub(crate) fn call(c: &dyn Api, name: &str, args: &Value) -> Option<Result<Value, String>> {
    if name != "audit_log" {
        return None;
    }
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(LIMIT);
    let mut path = format!("/api/audit?limit={limit}");
    for key in ["text", "project", "actor"] {
        if let Some(v) = args.get(key).and_then(Value::as_str) {
            path.push_str(&format!("&{key}={}", query_value(v)));
        }
    }
    if let Some(id) = args.get("before").and_then(Value::as_i64) {
        path.push_str(&format!("&before={id}"));
    }
    Some(get(c, &path))
}
