//! What the `alerts` and `set_alerts` tools read and change (#800): the
//! settings of a project's alerts and the channels they go to.

use serde_json::{Value, json};

use crate::Api;
use crate::mcp_commands::{at, get, send};

/// The alert settings an agent may change, as `PUT /alerts` takes them.
const ALERT_FIELDS: &[&str] = &[
    "down",
    "down_wait",
    "cert",
    "budget_spent",
    "quiet",
    "health_path",
    "email",
];

/// The arguments of `set_alerts` that change alert channels (#800).
const CHANNEL_OPS: &[&str] = &[
    "add_channel",
    "update_channel",
    "remove_channel",
    "test_channel",
    "inherit",
];

/// The fields of a channel that hold a secret (the engine's
/// `alert_channels::SECRET_FIELDS`): never sent by an agent.
const CHANNEL_SECRETS: &[&str] = &["headers", "key"];

/// `alerts`: what is watched, the settings and the channels.
pub(crate) fn alerts(c: &dyn Api, args: &Value) -> Result<Value, String> {
    if args.get("instance").and_then(Value::as_bool) == Some(true) {
        return Ok(json!({ "channels": get(c, "/api/alert-channels")? }));
    }
    let uptime = get(c, &at(args, "/uptime"))?;
    let settings = get(c, &at(args, "/alerts"))?;
    let channels = get(c, &at(args, "/alert-channels"))?;
    Ok(json!({ "uptime": uptime, "settings": settings, "channels": channels }))
}

/// The alert channel changes of `set_alerts` (#800), in a fixed order:
/// add, update, remove, test, then inheritance.
fn channel_changes(c: &dyn Api, args: &Value, instance: bool) -> Result<Value, String> {
    let base = if instance {
        "/api/alert-channels".to_owned()
    } else {
        at(args, "/alert-channels")
    };
    let given = |k: &str| args.get(k).filter(|v| !v.is_null());
    let id_of = |k: &str| -> Result<Option<i64>, String> {
        given(k)
            .map(|v| {
                v.as_i64()
                    .ok_or_else(|| format!("{k}: a channel id from `alerts`"))
            })
            .transpose()
    };
    // Header values and keys are secrets: only a person sets them (#800,
    // D-128), in the dashboard or with the API, never an agent.
    for op in ["add_channel", "update_channel"] {
        if let Some(v) = given(op)
            && let Some(f) = CHANNEL_SECRETS.iter().find(|f| v.get(**f).is_some())
        {
            return Err(format!(
                "{op}.{f} is a secret: a person sets it in Settings → Alerts or the project's Alerts tab, not an agent. Add the channel without it and tell your user."
            ));
        }
    }
    let mut out = serde_json::Map::new();
    if let Some(a) = given("add_channel") {
        out.insert("added".into(), send(c, "POST", &base, Some(a.clone()))?);
    }
    if let Some(u) = given("update_channel") {
        let id = u
            .get("id")
            .and_then(Value::as_i64)
            .ok_or("update_channel.id is required")?;
        let mut body = u.clone();
        if let Some(o) = body.as_object_mut() {
            o.remove("id");
        }
        let path = format!("{base}/{id}");
        out.insert("updated".into(), send(c, "PATCH", &path, Some(body))?);
    }
    if let Some(id) = id_of("remove_channel")? {
        let path = format!("{base}/{id}");
        out.insert("removed".into(), send(c, "DELETE", &path, None)?);
    }
    if let Some(id) = id_of("test_channel")? {
        let path = format!("{base}/{id}/test");
        out.insert("tested".into(), send(c, "POST", &path, None)?);
    }
    if let Some(on) = given("inherit") {
        let on = on.as_bool().ok_or("inherit: true or false")?;
        let path = at(args, "/alert-channels/inherit");
        let body = json!({ "inherit": on });
        out.insert("inherit".into(), send(c, "PUT", &path, Some(body))?);
    }
    Ok(Value::Object(out))
}

/// `set_alerts`: settings, channels, a test message.
pub(crate) fn set_alerts(c: &dyn Api, args: &Value) -> Result<Value, String> {
    for k in ["webhook", "ntfy"] {
        if args.get(k).is_some() {
            return Err(format!(
                "{k} is an alert channel now (#800): give add_channel {{ target }}"
            ));
        }
    }
    for k in ["traffic", "regressions", "failing", "budget_burn"] {
        if args.get(k).is_some() {
            return Err(format!(
                "{k} is no longer a setting (#1143): alert rules replace it, see set_alert_rule"
            ));
        }
    }
    let change: serde_json::Map<String, Value> = ALERT_FIELDS
        .iter()
        .filter_map(|k| args.get(*k).map(|v| ((*k).to_owned(), v.clone())))
        .collect();
    let test = args.get("test").and_then(Value::as_bool).unwrap_or(false);
    let channels = CHANNEL_OPS
        .iter()
        .any(|k| args.get(*k).is_some_and(|v| !v.is_null()));
    if change.is_empty() && !test && !channels {
        return Err("give a setting to change, a channel change (add_channel, update_channel, remove_channel, test_channel, inherit), or test: true".into());
    }
    let instance = args
        .get("instance")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if instance && (!change.is_empty() || test || args.get("inherit").is_some()) {
        return Err("instance: true changes only the instance's channels (add_channel, update_channel, remove_channel, test_channel)".into());
    }
    let channel_result = if channels {
        channel_changes(c, args, instance)?
    } else {
        Value::Null
    };
    let changed = if change.is_empty() {
        Value::Null
    } else {
        send(c, "PUT", &at(args, "/alerts"), Some(Value::Object(change)))?
    };
    let tested = if test {
        send(c, "POST", &at(args, "/alerts/test"), None)?
    } else {
        Value::Null
    };
    Ok(json!({ "changed": changed, "channels": channel_result, "test": tested }))
}
