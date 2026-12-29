//! MCP tools for the S3 destination (#1227, D-307, D-308): what it holds
//! that no project reads and its deletion, and the way back to the disk for
//! the days that are there only (`storage.*`). Each tool calls the route of
//! its command (D-020). [`call`] answers the names it knows.

use openlens_mcp::{Effect, ToolSpec};
use serde_json::{Value, json};

use crate::{Api, query_value};

/// The tools of this module.
pub(crate) fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "s3_storage",
            effect: Effect::ReadOnly,
            description: "What this instance's S3 destination holds, read from the bucket now (admin token). `cold_tier` (old days move to S3), `cold_days` (days of events that are on S3 only), and `leftovers`: per project id, the files that no project here reads (`objects`, `bytes`, `days`, `first_day`, `last_day`; `reused` when a project here has the same id and is newer than them). They are of a project deleted before 0.19.1, of a server that was lost, or of another server with the same bucket and prefix. `running`: the action under way; `error`: why the last one stopped before its end.",
            input_schema: json!({"type":"object","properties":{}}),
        },
        ToolSpec {
            name: "delete_s3_leftovers",
            effect: Effect::Destructive,
            description: "Delete what S3 holds under one project id that no project here reads, as listed by `s3_storage` (admin token). There is no undo: ask your user first, and never do it when this server replaces a lost one whose metadata is not restored. It runs in the background: `s3_storage` says when it is over. The files of the projects here are never touched.",
            input_schema: json!({"type":"object","properties":{
                "project": {"type": "string", "description": "The project id, as in `leftovers`"}
            },"required":["project"]}),
        },
        ToolSpec {
            name: "bring_back_cold_days",
            effect: Effect::Additive,
            description: "Bring every day of events that is on S3 only back to the server's disk (admin token), before you change or remove the S3 destination for example. Refused while the cold tier is on, and when the disk has not twice their size free. It runs in the background: `cold_days` of `s3_storage` goes down to 0.",
            input_schema: json!({"type":"object","properties":{}}),
        },
    ]
}

/// Run the tool `name`, or `None` when it is not one of [`specs`].
pub(crate) fn call(c: &dyn Api, name: &str, args: &Value) -> Option<Result<Value, String>> {
    let (method, path) = match name {
        "s3_storage" => ("GET", "/api/storage".to_owned()),
        "delete_s3_leftovers" => match args.get("project").and_then(Value::as_str) {
            Some(p) if !p.is_empty() => {
                let path = format!("/api/storage/leftovers/{}", query_value(p));
                ("DELETE", path)
            }
            _ => return Some(Err("project: the id, as in `leftovers`".into())),
        },
        "bring_back_cold_days" => ("POST", "/api/storage/bring-back".to_owned()),
        _ => return None,
    };
    Some(match c.call(method, &path, None) {
        Ok((st, v)) if (200..300).contains(&st) => Ok(v),
        Ok((st, v)) => Err(crate::api_error(st, &v)),
        Err(e) => Err(e),
    })
}
