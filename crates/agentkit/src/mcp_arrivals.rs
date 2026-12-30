//! The MCP tool over `setup.arrivals` (#1334): what the app sends. It calls
//! the route of its command (D-020). [`call`] answers the names it knows.

use openlens_mcp::{Effect, ToolSpec};
use serde_json::{Value, json};

use crate::Api;
use crate::mcp_commands::{at, get};
use crate::mcp_schema::with;

/// The tools of this module.
pub(crate) fn specs() -> Vec<ToolSpec> {
    vec![ToolSpec {
        name: "arrivals",
        effect: Effect::ReadOnly,
        description: "Does the app send what it should? Over the last 24 hours and every environment: pages opened, clicks, errors in the browser, server requests, releases, logins, events with a role, and how many features of the map were used (`features.count` of `features.of`), each with its `count` and when the last one came (`last_at`, Unix seconds, null when none did). Read it after you wire something, or when a number looks too low. When `anonymous` has a count, the app measures people anonymously: no login and no role is then not a gap. These are counts of messages, not of people: read the numbers of the app in `board`.",
        input_schema: json!({"type":"object","properties":with(json!({}))}),
    }]
}

/// Run the tool `name`, or `None` when it is not one of [`specs`].
pub(crate) fn call(c: &dyn Api, name: &str, args: &Value) -> Option<Result<Value, String>> {
    (name == "arrivals").then(|| get(c, &at(args, "/setup/arrivals")))
}
