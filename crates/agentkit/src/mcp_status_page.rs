//! MCP tools for the public status page (#561): read and change its
//! settings (`status_page.get`, `status_page.set`), and read the page as
//! anyone sees it (`status_page.public`); and the same for the instance
//! status page (#803, `instance_status_page.*`). Each tool calls the route
//! of its command (D-020). [`call`] answers the names it knows.

use openlens_mcp::{Effect, ToolSpec};
use serde_json::{Map, Value, json};

use crate::{Api, Body};

fn s(args: &Value, k: &str) -> Option<String> {
    args.get(k).and_then(Value::as_str).map(str::to_owned)
}

/// A path segment, percent-encoded.
fn enc(v: &str) -> String {
    v.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn base(args: &Value) -> String {
    let p = s(args, "project").unwrap_or_else(|| "default".into());
    format!("/api/projects/{}/status-page", enc(&p))
}

fn send(c: &dyn Api, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    let (st, v) = c.call(method, path, body.map(Body::Json))?;
    if (200..300).contains(&st) {
        Ok(v)
    } else {
        Err(crate::api_error(st, &v))
    }
}

/// The tools of this module.
pub(crate) fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "status_page",
            effect: Effect::ReadOnly,
            description: "The public status page. Without `slug`: its settings (enabled, slug, components with their public names and response_time, link and the app address it would publish, path `/status/<slug>`, and the monitored environments that can be shown). With `slug`: the page as anyone reads it (`/status/<slug>.json`): state, components with 90 daily bars, availability over 24h/7d/30d/90d, `last_check`, the last 24 hours in slots of 15 minutes (`last_24h`), the last 12 months (`calendar`) and, when shown, `response_times`, announcements, planned maintenance and detected incidents.",
            input_schema: json!({"type":"object","properties":{
                "project": {"type": "string", "description": "Project id (default: default)"},
                "slug": {"type": "string", "description": "Read the public page with this slug instead"}
            }}),
        },
        ToolSpec {
            name: "set_status_page",
            effect: Effect::Destructive,
            description: "Change the public status page (only the fields given change): enabled (needs a slug), slug (3 to 40 of a-z, 0-9 and -, unique across projects), components ([{environment, name, response_time}]; production is always first, other environments must be monitored), link (`true` makes the page's icon and name open the app, which publishes its address on the page and in its JSON; off by default, so ask first). Off by default.",
            input_schema: json!({"type":"object","properties":{
                "project": {"type": "string", "description": "Project id (default: default)"},
                "enabled": {"description":"Publish the page (needs a slug)","type": "boolean"},
                "slug": {"description":"Its address /status/<slug>: 3 to 40 of a-z, 0-9 and -, unique across projects","type": "string", "pattern": "^[a-z0-9][a-z0-9-]{1,38}[a-z0-9]$"},
                "components": {"description":"What the page shows, [{environment, name, response_time}]; production always comes first","type": "array", "maxItems": 21, "items": {"type": "object", "properties": {
                    "environment": {"type": "string"},
                    "name": {"type": "string", "maxLength": 60},
                    "response_time": {"type": "boolean"}
                }, "required": ["environment"]}},
                "link": {"description":"Link the page's icon and name to the project's app address (public; off by default)","type": "boolean"}
            }}),
        },
        ToolSpec {
            name: "instance_status_page",
            effect: Effect::ReadOnly,
            description: "The instance status page (one public page for the whole instance at `/status`). Without `public`: its settings (admin token: enabled, title, projects [{project, name, link}] in order, path `/status`, the candidates that may be listed — projects whose own status page is on — and the selected projects hidden because their own page is off). With `public: true`: the page as anyone reads it (`/status.json`): overall state and `summary` (how many apps work, are degraded, down, under maintenance or not checked, and the sentence that says it; `down` only when all are), one section per project with its components, and the announcements, maintenance and incidents of all sections, each labelled with its section's public name.",
            input_schema: json!({"type":"object","properties":{
                "public": {"type": "boolean", "description": "Read the public page instead of the settings"}
            }}),
        },
        ToolSpec {
            name: "set_instance_status_page",
            effect: Effect::Destructive,
            description: "Change the instance status page (admin token; only the fields given change): enabled, title (one line, 60 characters at most; empty: Status), projects ([{project, name, link}] in the page's order, at most 20, each with its own status page on; an empty name is the project's name; `link: true` makes the section's icon and name a link to the project's app address, public on the page and in its JSON, off by default; the list replaces the current one), or `show`, one project to turn on or off, name, link or move without touching the others. Off by default.",
            input_schema: json!({"type":"object","properties":{
                "enabled": {"description": "Publish the page at /status", "type": "boolean"},
                "title": {"description": "The page's title", "type": "string", "maxLength": 60},
                "projects": {"description": "The projects shown, in order, [{project, name, link}]", "type": "array", "maxItems": 20, "items": {"type": "object", "properties": {
                    "project": {"type": "string"},
                    "name": {"type": "string", "maxLength": 60},
                    "link": {"type": "boolean", "description": "Link the section's icon and name to the project's app address (public; off by default)"}
                }, "required": ["project"]}},
                "show": {"description": "One project to change alone, instead of `projects`", "type": "object", "properties": {
                    "project": {"type": "string"},
                    "on": {"type": "boolean", "description": "Shown on the page; its own status page must be on"},
                    "name": {"type": "string", "maxLength": 60},
                    "link": {"type": "boolean"},
                    "place": {"type": "integer", "minimum": 1}
                }, "required": ["project"]}
            }}),
        },
    ]
}

/// Run the tool `name`, or `None` when it is not one of [`specs`].
pub(crate) fn call(c: &dyn Api, name: &str, args: &Value) -> Option<Result<Value, String>> {
    Some(match name {
        "status_page" => match s(args, "slug") {
            Some(slug) => crate::slug_path(&slug).and_then(|p| send(c, "GET", &p, None)),
            None => send(c, "GET", &base(args), None),
        },
        "set_status_page" => {
            let body: Map<String, Value> = ["enabled", "slug", "components", "link"]
                .iter()
                .filter_map(|k| args.get(*k).map(|v| ((*k).to_owned(), v.clone())))
                .collect();
            send(c, "PUT", &base(args), Some(Value::Object(body)))
        }
        "instance_status_page" => {
            if args.get("public").and_then(Value::as_bool) == Some(true) {
                send(c, "GET", "/status.json", None)
            } else {
                send(c, "GET", "/api/status-page", None)
            }
        }
        "set_instance_status_page" => {
            let body: Map<String, Value> = ["enabled", "title", "projects", "show"]
                .iter()
                .filter_map(|k| args.get(*k).map(|v| ((*k).to_owned(), v.clone())))
                .collect();
            send(c, "PUT", "/api/status-page", Some(Value::Object(body)))
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_slug_cannot_reach_another_route() {
        for bad in ["../api/users", "a/b", "a?x=1", "A%2F", ""] {
            assert!(crate::slug_path(bad).is_err(), "{bad:?}");
        }
        assert_eq!(crate::slug_path("acme").as_deref(), Ok("/status/acme.json"));
    }
}
