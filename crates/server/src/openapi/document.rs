//! The OpenAPI document built from the table of routes.

use axum::Json;
use serde_json::{Map, Value, json};

use super::{ROUTES, agents, rules};

fn params(path: &str) -> Vec<Value> {
    path.split('/')
        .filter_map(|s| s.strip_prefix('{').and_then(|s| s.strip_suffix('}')))
        .map(|name| json!({"name": name, "in": "path", "required": true, "schema": {"type": "string"}}))
        .collect()
}

/// What every answer with numbers of people may have (D-322): said once.
const POPULATION: &str = "An answer with numbers of people has `population` when the app measures some users anonymously: `people` (how many shared detailed usage over the last 30 days), `share_of_daily_users` (their share of the users of a day) and `note`, which says what each number counts. A number of people over several days is then the average of its days, rounded to whole people, but in a comparison (`evidence/compare`, `evidence/budget`, the measure of a ticket), which takes these users as other people every day. Shares and changes are made before the rounding: take the ones an answer gives (`share`, `change`, `users_change`), not one worked out from two rounded numbers.";

/// The OpenAPI 3.1 document of [`ROUTES`], relative to `/api/v1`.
pub(crate) fn document() -> Value {
    let mut paths: Map<String, Value> = Map::new();
    for (method, path, scope, summary) in ROUTES.iter().chain(agents::ROUTES).chain(rules::ROUTES) {
        let rel = path.strip_prefix("/api").unwrap_or(path);
        let mut op = json!({
            "summary": summary,
            "x-scope": scope,
            "parameters": params(path),
            "responses": {
                "200": {"description": "OK", "content": {"application/json": {}}},
                "default": {"description": "An error", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/Error"}}}},
            },
        });
        if matches!(*method, "POST" | "PUT" | "PATCH") {
            op["requestBody"] =
                json!({"content": {"application/json": {"schema": {"type": "object"}}}});
        }
        if *scope != "none" {
            op["security"] = json!([{"bearer": []}]);
        }
        let entry = paths.entry(rel.to_owned()).or_insert_with(|| json!({}));
        entry[method.to_ascii_lowercase()] = op;
    }
    json!({
        "openapi": "3.1.0",
        "info": {
            "title": "OpenLens API",
            "version": env!("CARGO_PKG_VERSION"),
            "description": POPULATION,
        },
        "servers": [{"url": "/api/v1"}, {"url": "/api", "description": "Unversioned alias"}],
        "paths": paths,
        "components": {
            "securitySchemes": {"bearer": {"type": "http", "scheme": "bearer"}},
            "schemas": {"Error": {
                "type": "object",
                "required": ["code", "message"],
                "properties": {
                    "code": {"type": "string", "enum": crate::apierr::CODES},
                    "message": {"type": "string"},
                    "error": {"type": "string", "deprecated": true},
                },
            }},
        },
    })
}

/// `GET /api/openapi.json`.
pub(crate) async fn serve() -> Json<Value> {
    Json(document())
}
