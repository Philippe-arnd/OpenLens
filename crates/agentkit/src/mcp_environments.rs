//! The `manage_environments` tool's optional changes, as the body of
//! `PATCH /api/projects/{id}`. Moved out of `mcp.rs` as is, for its
//! 1000-line limit.

use serde_json::{Value, json};

fn s(args: &Value, k: &str) -> Option<String> {
    args.get(k).and_then(Value::as_str).map(str::to_owned)
}

/// The `PATCH /api/projects/{id}` body of the `manage_environments` tool's
/// optional changes, or `None` when it only reads. Each change needs its
/// companion argument (`host`+`env`, `alias`+`to`, `monitor`+`url`).
pub(crate) fn environment_change(args: &Value) -> Result<Option<Value>, String> {
    let mut body = serde_json::Map::new();
    match (s(args, "host"), s(args, "env")) {
        (Some(host), Some(env)) => {
            body.insert(
                "environment_rule".into(),
                json!({ "host": host, "env": env }),
            );
            // A new rule re-labels the host's past events unless the agent
            // says no_relabel (#802, D-126).
            let skip = args
                .get("no_relabel")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            body.insert("relabel".into(), json!(!skip));
        }
        (None, None) => {}
        _ => return Err("send host and env together to set a rule".into()),
    }
    match (s(args, "alias"), s(args, "to")) {
        (Some(from), Some(to)) => {
            body.insert(
                "environment_alias".into(),
                json!({ "from": from, "to": to }),
            );
        }
        (None, None) => {}
        _ => return Err("send alias and to together to set an alias".into()),
    }
    match (s(args, "monitor"), s(args, "url")) {
        (Some(env), Some(url)) => {
            let level = s(args, "level").unwrap_or_default();
            body.insert(
                "environment_monitor".into(),
                json!({ "env": env, "url": url, "level": level }),
            );
        }
        (None, None) => {}
        _ => return Err("send monitor and url together to check an environment".into()),
    }
    for (arg, field) in [
        ("remove", "remove_environment_rule"),
        ("unalias", "remove_environment_alias"),
        ("hide", "hide_environment"),
        ("show", "show_environment"),
        ("unmonitor", "remove_environment_monitor"),
    ] {
        if let Some(v) = s(args, arg) {
            body.insert(field.into(), json!(v));
        }
    }
    Ok((!body.is_empty()).then_some(Value::Object(body)))
}
