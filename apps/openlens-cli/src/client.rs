//! The CLI's HTTP client: one call to the server's API, with the token.
//! Moved out of `main.rs` (file length, #307).

use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use openlens_agentkit::{Api, Body, SqlRows, query_value};
use serde_json::Value;

/// How long a server may take to be there.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a call may take, its answer included. The server gives up after
/// two minutes and says why: a little longer, so that its answer is read.
const TIMEOUT: Duration = Duration::from_secs(130);
/// The same for a call that sends a file: a source map, a chunk of an
/// import.
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(150);

/// Plain HTTP is accepted only where the token never crosses the internet:
/// this machine, and addresses that only resolve inside a private network
/// or a cluster (a Kubernetes Service name, `*.svc`, `*.cluster.local`,
/// `*.internal`, private IPv4 ranges, unique local IPv6 addresses).
pub(crate) fn plain_http_ok(server: &str) -> bool {
    let Some(rest) = server.strip_prefix("http://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    if let Some(v6) = host.strip_prefix('[') {
        return v6
            .split_once(']')
            .filter(|(_, port)| port.is_empty() || port.starts_with(':'))
            .and_then(|(ip, _)| ip.parse::<Ipv6Addr>().ok())
            .is_some_and(|ip| ip.is_loopback() || ip.is_unique_local());
    }
    let host = match host.rsplit_once(':') {
        Some((h, port)) if port.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => host,
    }
    .to_ascii_lowercase();
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        return ip.is_loopback() || ip.is_private();
    }
    // One number is another way to write an IPv4 address: 134744072 is
    // 8.8.8.8.
    let number = match host.strip_prefix("0x") {
        Some(hex) => hex.bytes().all(|b| b.is_ascii_hexdigit()),
        None => host.bytes().all(|b| b.is_ascii_digit()),
    };
    let name = |b: u8| b.is_ascii_alphanumeric() || b"-_.".contains(&b);
    if number || !host.bytes().all(name) {
        return false;
    }
    !host.contains('.')
        || [".svc", ".cluster.local", ".internal", ".localhost"]
            .iter()
            .any(|s| host.ends_with(s))
}

pub(crate) struct Client {
    pub(crate) server: String,
    pub(crate) token: String,
    pub(crate) agent: ureq::Agent,
    /// Zone added as `tz=` to project reads (`--tz`).
    pub(crate) tz: Option<String>,
    /// The MCP client this CLI serves, once it said who it is (#778).
    mcp_client: std::sync::Mutex<Option<String>>,
}

impl Client {
    pub(crate) fn new(server: Option<String>, token: Option<String>) -> Result<Self, String> {
        let server = server
            .ok_or("missing --server (or OPENLENS_SERVER)")?
            .trim_end_matches('/')
            .to_owned();
        if !(server.starts_with("https://") || plain_http_ok(&server)) {
            return Err(
                "the server must use https (plain http is only allowed for localhost and cluster-internal addresses)".into(),
            );
        }
        let token = token.ok_or("missing --token (or OPENLENS_TOKEN)")?;
        let agent = ureq::Agent::config_builder()
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .build()
            .new_agent();
        Ok(Self {
            server,
            token,
            agent,
            tz: None,
            mcp_client: std::sync::Mutex::new(None),
        })
    }

    /// Under `openlens-cli mcp`, the MCP client that connected (`Claude
    /// Code/2.1`), sent with every call so OpenLens shows which agent is
    /// connected (#778).
    pub(crate) fn set_mcp_client(&self, name: &str, version: &str) {
        let clean = |s: &str| -> String {
            s.chars()
                .filter(|c| c.is_ascii() && !c.is_ascii_control() && *c != '(' && *c != ')')
                .take(30)
                .collect::<String>()
                .trim()
                .to_owned()
        };
        let (name, version) = (clean(name), clean(version));
        if name.is_empty() {
            return;
        }
        let who = if version.is_empty() {
            name
        } else {
            format!("{name}/{version}")
        };
        if let Ok(mut c) = self.mcp_client.lock() {
            *c = Some(who);
        }
    }

    /// The `x-openlens-client` header: this CLI, and the MCP client it
    /// serves when there is one.
    pub(crate) fn client_header(&self) -> String {
        let me = concat!("openlens-cli/", env!("CARGO_PKG_VERSION"));
        match self.mcp_client.lock().ok().and_then(|c| c.clone()) {
            Some(c) => format!("{c} ({me})"),
            None => me.to_owned(),
        }
    }

    /// The address of a call: a project read gets the zone of `--tz`.
    pub(crate) fn url(&self, method: &str, path: &str) -> String {
        if method == "GET" && path.starts_with("/api/projects/") {
            format!("{}{}", self.server, self.in_zone(path))
        } else {
            format!("{}{path}", self.server)
        }
    }

    /// `path` with the zone of `--tz`, unless it names one already (the
    /// server refuses two). For a write whose times are given in that zone;
    /// [`Self::url`] does it for the reads.
    pub(crate) fn in_zone(&self, path: &str) -> String {
        let query = path.split_once('?').map(|(_, q)| q);
        match &self.tz {
            Some(tz) if !query.is_some_and(|q| q.split('&').any(|p| p.starts_with("tz="))) => {
                let and = if query.is_some() { '&' } else { '?' };
                format!("{path}{and}tz={}", query_value(tz))
            }
            _ => path.to_owned(),
        }
    }

    pub(crate) fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<Body>,
    ) -> Result<(u16, Value), String> {
        let url = self.url(method, path);
        let auth = format!("Bearer {}", self.token);
        let who = self.client_header();
        let resp = match (method, body) {
            ("GET", _) => self
                .agent
                .get(&url)
                .header("authorization", &auth)
                .header("x-openlens-client", &who)
                .call(),
            ("DELETE", _) => self
                .agent
                .delete(&url)
                .header("authorization", &auth)
                .header("x-openlens-client", &who)
                .call(),
            ("PATCH", Some(Body::Json(v))) => self
                .agent
                .patch(&url)
                .header("authorization", &auth)
                .header("x-openlens-client", &who)
                .send_json(&v),
            ("PUT", Some(Body::Json(v))) => self
                .agent
                .put(&url)
                .header("authorization", &auth)
                .header("x-openlens-client", &who)
                .send_json(&v),
            (_, Some(Body::Json(v))) => self
                .agent
                .post(&url)
                .header("authorization", &auth)
                .header("x-openlens-client", &who)
                .send_json(&v),
            ("PUT", Some(Body::Text(t))) => self
                .agent
                .put(&url)
                .header("authorization", &auth)
                .header("x-openlens-client", &who)
                .config()
                .timeout_global(Some(UPLOAD_TIMEOUT))
                .build()
                .send(t.as_bytes()),
            (_, Some(Body::Raw(t))) => self
                .agent
                .post(&url)
                .header("authorization", &auth)
                .header("x-openlens-client", &who)
                .config()
                .timeout_global(Some(UPLOAD_TIMEOUT))
                .build()
                .send(t.as_bytes()),
            _ => self
                .agent
                .post(&url)
                .header("authorization", &auth)
                .header("x-openlens-client", &who)
                .send_empty(),
        }
        .map_err(|e| format!("cannot reach {url}: {e}"))?;
        let status = resp.status().as_u16();
        let text = resp
            .into_body()
            .with_config()
            .limit(16 * 1024 * 1024)
            .read_to_string()
            .map_err(|e| e.to_string())?;
        match serde_json::from_str(&text) {
            Ok(v) => Ok((status, v)),
            Err(_) if (200..300).contains(&status) && !is_guide(path, &text) => Err(format!(
                "{url} answered (HTTP {status}) with something that is not JSON: is there a login \
                 page or a proxy in front of the server?"
            )),
            Err(_) => Ok((status, Value::String(text))),
        }
    }

    pub(crate) fn sql(&self, project: &str, query: &str) -> Result<SqlRows, String> {
        Api::sql(self, &query_value(project), query)
    }
}

/// Whether `text`, the answer to `path`, is the agent guide: the only one in
/// Markdown.
fn is_guide(path: &str, text: &str) -> bool {
    path == "/agents.md" && !text.trim_start().starts_with('<')
}

impl Api for Client {
    fn call(&self, method: &str, path: &str, body: Option<Body>) -> Result<(u16, Value), String> {
        Client::call(self, method, path, body)
    }

    fn set_client(&self, name: &str, version: &str) {
        self.set_mcp_client(name, version);
    }
}
