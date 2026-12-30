//! The MCP tool that changes one value of the feature map (D-420). It
//! calls the route of its command (D-020). [`call`] answers the names it
//! knows.

use openlens_mcp::{Effect, ToolSpec};
use serde_json::{Value, json};

use crate::Api;
use crate::mcp_commands::{at, send};
use crate::mcp_schema::with;

/// The tools of this module.
pub(crate) fn specs() -> Vec<ToolSpec> {
    vec![ToolSpec {
        name: "set_churn_window",
        effect: Effect::Destructive,
        description: "Change after how many days without use a person counts as gone (`churn_after_days` of the feature map), without pushing the map: a new version with that one value changed, comments kept. Churn, the lifecycle and the win-back flags count with it from then on. `rhythm` proposes a value. The definition is your user's: ask before you change it. Then write the same value in openlens.features.yaml, or its next push puts the old one back.",
        input_schema: json!({"type":"object","properties":with(json!({
            "days":{"description":"Days without use, 1 to 365","type":"integer","minimum":1,"maximum":365},
            "seen":{"description":"The version of the map you read: when somebody saved another one since, nothing is saved (default: the latest)","type":"integer","minimum":1}
        })),"required":["days"]}),
    }]
}

/// Run the tool `name`, or `None` when it is not one of [`specs`].
pub(crate) fn call(c: &dyn Api, name: &str, args: &Value) -> Option<Result<Value, String>> {
    if name != "set_churn_window" {
        return None;
    }
    let Some(days) = args.get("days").and_then(Value::as_u64) else {
        return Some(Err("days: a whole number, 1 to 365".into()));
    };
    let mut body = json!({ "days": days });
    if let Some(v) = args.get("seen").and_then(Value::as_i64) {
        body["seen"] = json!(v);
    }
    let path = at(args, "/feature-map/churn-window");
    Some(send(c, "PUT", &path, Some(body)))
}
