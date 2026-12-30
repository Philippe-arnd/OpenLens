//! The agent kit (#524, #780): OpenLens's MCP tools and the checks they
//! share with `openlens-cli`, over any [`Api`]. The CLI serves them over
//! stdio with its HTTP client; nothing here opens a connection itself.
//!
//! Moved out of the CLI binary as is (#780), so another front end can
//! serve the same tools.

mod agent_kit;
mod lint;
mod mcp;
mod mcp_alert_rules;
mod mcp_alerts;
mod mcp_announcements;
mod mcp_approvals;
mod mcp_arrivals;
mod mcp_audit;
mod mcp_change;
mod mcp_commands;
mod mcp_digest_email;
mod mcp_environments;
mod mcp_evidence;
mod mcp_files;
mod mcp_findings;
mod mcp_goals;
mod mcp_handbook;
mod mcp_history;
mod mcp_learnings;
mod mcp_lists;
mod mcp_maintenance;
mod mcp_map;
mod mcp_orders;
mod mcp_people;
mod mcp_profile;
mod mcp_reading;
mod mcp_schema;
mod mcp_status_page;
mod mcp_steps;
mod mcp_storage;
mod mcp_tokens;
mod verify;

#[cfg(test)]
mod agent_kit_tests;
#[cfg(test)]
mod mcp_declared;
#[cfg(test)]
mod mcp_parity;
#[cfg(test)]
mod mcp_typed;

pub use agent_kit::keep_it_running;
pub use lint::lint;
pub use mcp::OpenLensTools;
pub use mcp_profile::Profile;
pub use verify::verify_report;

use serde_json::{Value, json};

/// The calls the agent kit makes (#524): the HTTP client, or a fake in
/// tests, so the verify checklist and the MCP tools are tested without a
/// server.
pub trait Api {
    /// One API call: its status and JSON body.
    ///
    /// # Errors
    /// The server could not be reached.
    fn call(&self, method: &str, path: &str, body: Option<Body>) -> Result<(u16, Value), String>;

    /// Read-only SQL on a project.
    ///
    /// # Errors
    /// The call failed or the query was refused.
    fn sql(&self, project: &str, query: &str) -> Result<SqlRows, String> {
        let (status, v) = self.call(
            "POST",
            &format!("/api/projects/{project}/sql"),
            Some(Body::Json(json!({ "sql": query }))),
        )?;
        if status != 200 {
            return Err(format!("sql failed: {}", api_error(status, &v)));
        }
        Ok(SqlRows {
            rows: v["rows"].as_array().cloned().unwrap_or_default(),
            truncated: v["truncated"] == true,
        })
    }

    /// The MCP client that connected said who it is (#778), so the calls
    /// can name it to the server. Nothing by default.
    fn set_client(&self, _name: &str, _version: &str) {}
}

/// What a query returned.
#[derive(Debug, Clone, Default)]
pub struct SqlRows {
    /// The rows, as JSON objects.
    pub rows: Vec<Value>,
    /// The server stopped at its most rows and the query has more.
    pub truncated: bool,
}

impl SqlRows {
    /// Why the rows are not all of them, when they are not.
    #[must_use]
    pub fn cut(&self) -> Option<String> {
        self.truncated.then(|| {
            format!(
                "the server stopped at {} rows and the query has more: do not count the rows, count in the query (count(*), count(DISTINCT …)), or narrow it",
                self.rows.len()
            )
        })
    }

    /// The rows as JSON (`rows`), with `truncated` and a `hint` when they
    /// are not all of them.
    #[must_use]
    pub fn to_json(&self) -> Value {
        match self.cut() {
            Some(hint) => json!({ "truncated": true, "hint": hint, "rows": self.rows }),
            None => json!({ "rows": self.rows }),
        }
    }
}

/// A request body.
pub enum Body {
    /// JSON.
    Json(Value),
    /// Plain text (`PUT`).
    Text(String),
    /// Raw bytes as text (`POST`).
    Raw(String),
}

/// An API error as one line, from its stable `code` (#312): texts may
/// change between releases, codes do not.
#[must_use]
pub fn api_error(status: u16, v: &Value) -> String {
    let message = v["message"]
        .as_str()
        .or_else(|| v["error"].as_str())
        .map_or_else(|| v.to_string(), str::to_owned);
    match v["code"].as_str() {
        Some("unauthorized") => format!("the token was refused (HTTP {status}): {message}"),
        Some("forbidden") => format!("this token may not do that (HTTP {status}): {message}"),
        Some("not_found") => format!("not found (HTTP {status}): {message}"),
        Some("busy" | "rate_limited" | "unavailable") => {
            format!("the server is busy, try again shortly (HTTP {status}): {message}")
        }
        Some(code) => format!("{message} ({code}, HTTP {status})"),
        None => format!("HTTP {status}: {message}"),
    }
}

/// Percent-encode a query value.
#[must_use]
pub fn query_value(v: &str) -> String {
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

/// A status page slug as a path: only the characters a slug may hold.
///
/// # Errors
/// The slug is empty, too long or holds another character.
pub fn slug_path(slug: &str) -> Result<String, String> {
    if !slug.is_empty()
        && slug.len() <= 40
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        Ok(format!("/status/{slug}.json"))
    } else {
        Err("a slug is 3 to 40 of a-z, 0-9 and -".into())
    }
}

/// A server that is not there: every call fails, as the CLI's client does
/// against `http://localhost:1` (the tests that only check dispatch).
#[cfg(test)]
pub(crate) struct Offline;

#[cfg(test)]
impl Api for Offline {
    fn call(&self, _: &str, path: &str, _: Option<Body>) -> Result<(u16, Value), String> {
        Err(format!("cannot reach http://localhost:1{path}"))
    }
}
