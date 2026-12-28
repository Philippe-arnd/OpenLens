//! The MCP tool over `orders.list` (#1090, D-234). Reading is all an
//! agent does: switching an order on, stopping it and undoing a run are a
//! signed-in admin's, and a new one is proposed with `request_approval`.

use openlens_mcp::{Effect, ToolSpec};
use serde_json::{Value, json};

use crate::{Api, query_value};

/// The tools of this module.
pub(crate) fn specs() -> Vec<ToolSpec> {
    let with = crate::mcp_schema::with;
    vec![ToolSpec {
        name: "standing_orders",
        effect: Effect::ReadOnly,
        description: "The standing orders of a project: what an admin allowed OpenLens to switch off by itself (a flag, a survey, the mood check) when an alert rule fires, and each time it did. You cannot switch one on: propose it with `request_approval`, command `orders.set`.",
        input_schema: json!({"type":"object","properties":with(json!({}))}),
    }]
}

/// Run the tool `name`, or `None` when it is not one of [`specs`].
pub(crate) fn call(c: &dyn Api, name: &str, args: &Value) -> Option<Result<Value, String>> {
    if name != "standing_orders" {
        return None;
    }
    let project = args
        .get("project")
        .and_then(Value::as_str)
        .filter(|p| !p.is_empty())
        .unwrap_or("default");
    let path = format!("/api/projects/{}/orders", query_value(project));
    Some(match c.call("GET", &path, None) {
        Ok((200, v)) => Ok(v),
        Ok((st, v)) => Err(crate::api_error(st, &v)),
        Err(e) => Err(e),
    })
}
