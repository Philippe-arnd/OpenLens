//! MCP tools over the `evidence.*` commands (#1095): what the data allow
//! to say, for an agent that concludes itself (D-200). Like every tool,
//! they call the REST API (D-020).

use openlens_mcp::{Effect, ToolSpec};
use serde_json::{Value, json};

use crate::mcp_schema::with;
use crate::{Api, query_value};

const MEASURES: [&str; 6] = [
    "errors",
    "task_completion",
    "not_great",
    "lcp",
    "inp",
    "cls",
];

/// The tools of this module.
pub(crate) fn specs() -> Vec<ToolSpec> {
    vec![ToolSpec {
        name: "evidence_compare",
        effect: Effect::ReadOnly,
        description: "Compare a share before and after a change, as often as you like: the range of the true difference holds at every look, so checking each hour does not raise the false alarm rate. Give `release` (its sessions against the days before it), `flag` with `from` (sessions with it on against the others), or `from` alone (a period against the days before; name `base_from` and `base_to` to choose them, for example to see whether a gain faded). It gives numbers, never a verdict: you conclude.",
        input_schema: json!({"type":"object","properties":with(json!({
            "measure":{"description":"What is counted: sessions with an error, tasks completed (needs a success event in the map), Not great answers, or measurements over the good limit of a Web Vital","type":"string","enum":MEASURES},
            "feature":{"description":"A feature's key: only what happens on it (default: the whole app)","type":"string"},
            "release":{"description":"A release name, as `releases` lists them, compared with the days before it","type":"string"},
            "flag":{"description":"A flag key: sessions with it on against the others, since `from`","type":"string"},
            "from":{"description":"First day of the later side, YYYY-MM-DD. Keep it the same at every look (default for a release: its first day)","type":"string"},
            "to":{"description":"Last day of the later side (default: today, 90 days at most)","type":"string"},
            "base_from":{"description":"First day compared with (default: 28 days before `base_to`)","type":"string"},
            "base_to":{"description":"Last day compared with (default: the day before the change)","type":"string"},
            "effect":{"description":"The size of change that matters to you, as a share: 0.05 is 5 points. Choose it before you look (default: 0.05)","type":"number","minimum":0.001,"maximum":1},
            "false_alarm":{"description":"The share of comparisons without any real difference you accept to see flagged (default: 0.05)","type":"number","minimum":0.001,"maximum":0.5},
            "env":{"type":"string"}
        })),"required":["measure"]}),
    }]
}

/// `GET /api/projects/{project}/evidence/{read}` with the arguments
/// `keys`, texts and numbers alike.
fn get(c: &dyn Api, args: &Value, read: &str, keys: &[&str]) -> Result<Value, String> {
    let project = args
        .get("project")
        .and_then(Value::as_str)
        .unwrap_or("default");
    let q: Vec<String> = keys
        .iter()
        .filter_map(|k| {
            let v = match args.get(*k)? {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                _ => return None,
            };
            Some(format!("{k}={}", query_value(&v)))
        })
        .collect();
    let path = format!(
        "/api/projects/{}/evidence/{read}?{}",
        query_value(project),
        q.join("&")
    );
    let (status, v) = c.call("GET", &path, None)?;
    if (200..300).contains(&status) {
        Ok(v)
    } else {
        Err(crate::api_error(status, &v))
    }
}

/// Run the tool `name`, or `None` when it is not one of [`specs`].
pub(crate) fn call(c: &dyn Api, name: &str, args: &Value) -> Option<Result<Value, String>> {
    Some(match name {
        "evidence_compare" => get(
            c,
            args,
            "compare",
            &[
                "measure",
                "feature",
                "release",
                "flag",
                "from",
                "to",
                "base_from",
                "base_to",
                "effect",
                "false_alarm",
                "env",
            ],
        ),
        _ => return None,
    })
}
