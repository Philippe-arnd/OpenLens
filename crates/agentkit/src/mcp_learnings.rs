//! The MCP tool over `learnings.list` (#1092, D-235), and the prediction
//! `propose_action` and `record_ticket` take.

use openlens_mcp::{Effect, ToolSpec};
use serde_json::{Value, json};

use crate::{Api, query_value};

/// The schema of a prediction.
pub(crate) fn prediction() -> Value {
    json!({
        "description": "What you expect of the change, before it ships. Kept once, never replaced; needs a write token",
        "type": "object",
        "properties": {
            "direction": {"description": "What its metric will do", "type": "string", "enum": ["improve", "worsen", "no_change"]},
            "size": {"description": "By how much, in the metric's own unit (0.05 for 5 points of a share)", "type": "number", "minimum": 0},
            "confidence": {"description": "How sure you are, 0 to 1", "type": "number", "minimum": 0, "maximum": 1}
        },
        "required": ["direction", "confidence"],
        "additionalProperties": false
    })
}

/// The tools of this module.
pub(crate) fn specs() -> Vec<ToolSpec> {
    let with = crate::mcp_schema::with;
    vec![ToolSpec {
        name: "learnings",
        effect: Effect::ReadOnly,
        description: "What this project already learned: the changes tried with their conclusion and predictions, the ideas dismissed with why, the decisions taken and the features retired, newest first. Read it before `propose_action`, so you do not propose a failed or refused idea again without a new reason.",
        input_schema: json!({"type":"object","properties":with(json!({
            "feature":{"description":"Only what is about this feature key","type":"string"},
            "outcome":{"description":"Only what is about the features serving this app outcome","type":"string"},
            "search":{"description":"Only what holds this text in its title, subject or reasons","type":"string","maxLength":100},
        }))}),
    }]
}

/// Run the tool `name`, or `None` when it is not one of [`specs`].
pub(crate) fn call(c: &dyn Api, name: &str, args: &Value) -> Option<Result<Value, String>> {
    if name != "learnings" {
        return None;
    }
    let given = |k: &str| {
        args.get(k)
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
    };
    let q: Vec<String> = ["feature", "outcome", "search"]
        .into_iter()
        .filter_map(|k| given(k).map(|v| format!("{k}={}", query_value(v))))
        .collect();
    let mut path = format!(
        "/api/projects/{}/learnings",
        query_value(given("project").unwrap_or("default"))
    );
    if !q.is_empty() {
        path.push('?');
        path.push_str(&q.join("&"));
    }
    Some(match c.call("GET", &path, None) {
        Ok((200, v)) => Ok(v),
        Ok((st, v)) => Err(crate::api_error(st, &v)),
        Err(e) => Err(e),
    })
}
