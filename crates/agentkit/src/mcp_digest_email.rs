//! The MCP tool over the weekly digest by email (#1446, D-436):
//! `digest.subscribe` and `digest.unsubscribe`, for the person the token
//! belongs to. It calls the route of the commands (D-020).

use openlens_mcp::{Effect, ToolSpec};
use serde_json::{Value, json};

use crate::mcp_commands::at;
use crate::{Api, api_error};

/// The tools of this module.
pub(crate) fn specs() -> Vec<ToolSpec> {
    vec![ToolSpec {
        name: "set_digest_email",
        effect: Effect::Additive,
        description: "Email this project's weekly digest every Monday to the person your token belongs to, or stop. It never subscribes anybody else, and the admin token, which is nobody, is refused. Call it only when your user asks. `subscribed` is the choice now, and `notes` say what else decides, such as a mail server that is not set.",
        input_schema: json!({"type":"object","properties":{
            "project":{"type":"string","description":"Project id (default: default)"},
            "on":{"type":"boolean","description":"true: receive it; false: stop"}
        },"required":["on"]}),
    }]
}

/// Run the tool `name`, or `None` when it is not one of [`specs`].
pub(crate) fn call(c: &dyn Api, name: &str, args: &Value) -> Option<Result<Value, String>> {
    if name != "set_digest_email" {
        return None;
    }
    let method = match args.get("on").and_then(Value::as_bool) {
        Some(true) => "PUT",
        Some(false) => "DELETE",
        None => return Some(Err("on: true to receive it, false to stop".to_owned())),
    };
    let done = c.call(method, &at(args, "/digest/email"), None);
    Some(done.and_then(|(status, v)| {
        if status == 200 {
            Ok(v)
        } else {
            Err(api_error(status, &v))
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_answers_its_own_tool_and_asks_for_on_or_off() {
        let offline = &crate::Offline;
        let missing = call(offline, "set_digest_email", &json!({})).unwrap();
        assert!(missing.unwrap_err().contains("true to receive it"));
        assert!(call(offline, "set_digest_email", &json!({"on": true})).is_some());
        assert!(call(offline, "digest", &json!({"on": true})).is_none());
    }
}
