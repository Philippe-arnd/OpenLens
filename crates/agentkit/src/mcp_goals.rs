//! The MCP tool that changes a goal (D-380). It calls the route of its
//! command (D-020). [`call`] answers the names it knows.

use openlens_mcp::{Effect, ToolSpec};
use serde_json::{Value, json};

use crate::Api;
use crate::mcp_commands::{at, send};
use crate::mcp_schema::with;

/// What a call can change of a goal.
const FIELDS: &[&str] = &["target", "deadline", "releases", "owner", "guardrails"];

/// The tools of this module.
pub(crate) fn specs() -> Vec<ToolSpec> {
    vec![ToolSpec {
        name: "change_goal",
        effect: Effect::Destructive,
        description: "Change a goal that still runs, by its id from `goals`: its target, its deadline or number of releases, its owner, its guardrails. What you leave out keeps its value. The goal stays the same one: its objectives, its baseline and the day it was set do not change, and the audit log keeps the old values. Its KPI cannot change: set another goal for that. A goal whose time is over stays as it ended. A target is your user's choice: ask before you move one.",
        input_schema: json!({"type":"object","properties":with(json!({
            "goal":{"description":"The goal id, from `goals`","type":"string"},
            "target":{"description":"The new value to reach, in the KPI's units (a share as 0 to 1)","type":"number"},
            "deadline":{"description":"The new day to reach it by, YYYY-MM-DD (or give releases)","type":"string"},
            "releases":{"description":"Reach it within this many releases from today instead of by a day, 1 to 50","type":"integer","minimum":1,"maximum":50},
            "owner":{"description":"Who answers for the goal (free text; empty for nobody)","type":"string"},
            "guardrails":{"description":"The KPIs that must not get worse meanwhile, in place of those it has, each with its limit (default: 5% worse than now); [] for none","type":"array","items":{"type":"object","properties":{"kpi":{"type":"string"},"limit":{"type":"number"}},"required":["kpi"]}}
        })),"required":["goal"]}),
    }]
}

/// Run the tool `name`, or `None` when it is not one of [`specs`].
pub(crate) fn call(c: &dyn Api, name: &str, args: &Value) -> Option<Result<Value, String>> {
    if name != "change_goal" {
        return None;
    }
    let Some(goal) = args.get("goal").and_then(Value::as_str) else {
        return Some(Err("goal: the id, from `goals`".into()));
    };
    let mut change = json!({});
    for k in FIELDS {
        if let Some(v) = args.get(*k).filter(|v| !v.is_null()) {
            change[*k] = v.clone();
        }
    }
    let path = at(args, &format!("/goals/{}", crate::query_value(goal)));
    Some(send(c, "PATCH", &path, Some(change)))
}
