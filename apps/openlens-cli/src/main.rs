//! `openlens-cli`: the agent toolkit (docs/agents/wire.md).
//!
//! Every command prints one JSON document on stdout, so an agent can parse
//! it, and exits non-zero when something needs fixing. The server and the
//! admin token come from `--server`/`--token` or `OPENLENS_SERVER` /
//! `OPENLENS_TOKEN` (no config file, D-014).

mod announce;
use announce::AnnounceCmd;
mod convert;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use openlens_agentkit::{Api, Body, api_error, query_value, verify_report};
use serde_json::{Value, json};

mod brief;
mod commands;
mod frictions;
mod handbook;
mod maintenance;
mod pages;
mod release;
mod session_digest;
mod status_page;
mod subtraction;
mod usage;
mod verify;
mod views;
mod voice;
use commands::*;
pub(crate) use verify::*;

#[derive(Parser)]
#[command(
    name = "openlens-cli",
    version,
    about = "OpenLens agent toolkit (prints JSON)"
)]
struct Cli {
    /// OpenLens server URL.
    #[arg(long, env = "OPENLENS_SERVER", global = true)]
    server: Option<String>,
    /// Admin token.
    #[arg(long, env = "OPENLENS_TOKEN", global = true, hide_env_values = true)]
    token: Option<String>,
    /// Read times and days in this IANA zone (default: each project's).
    #[arg(long, env = "OPENLENS_TZ", global = true)]
    tz: Option<String>,
    #[command(subcommand)]
    command: Command,
}

/// Plain HTTP is accepted only where the token never crosses the internet:
/// this machine, and addresses that only resolve inside a private network
/// or a cluster (a Kubernetes Service name, `*.svc`, `*.cluster.local`,
/// `*.internal`, private IPv4 ranges).
fn plain_http_ok(server: &str) -> bool {
    let Some(rest) = server.strip_prefix("http://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = match host.rsplit_once(':') {
        Some((h, port)) if port.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => host,
    }
    .to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        return ip.is_loopback() || ip.is_private();
    }
    host == "localhost"
        || !host.contains('.')
        || [".svc", ".cluster.local", ".internal", ".localhost"]
            .iter()
            .any(|s| host.ends_with(s))
}

pub(crate) struct Client {
    server: String,
    token: String,
    agent: ureq::Agent,
    /// Zone added as `tz=` to project reads (`--tz`).
    tz: Option<String>,
    /// The MCP client this CLI serves, once it said who it is (#778).
    mcp_client: std::sync::Mutex<Option<String>>,
}

impl Client {
    fn new(server: Option<String>, token: Option<String>) -> Result<Self, String> {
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
            .timeout_global(Some(std::time::Duration::from_secs(30)))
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

    pub(crate) fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<Body>,
    ) -> Result<(u16, Value), String> {
        let mut url = format!("{}{path}", self.server);
        if let Some(tz) = &self.tz
            && method == "GET"
            && path.starts_with("/api/projects/")
        {
            url.push(if path.contains('?') { '&' } else { '?' });
            url.push_str("tz=");
            url.push_str(&tz.replace('+', "%2B"));
        }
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
                .send(t.as_bytes()),
            (_, Some(Body::Raw(t))) => self
                .agent
                .post(&url)
                .header("authorization", &auth)
                .header("x-openlens-client", &who)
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
        let value = serde_json::from_str(&text).unwrap_or(Value::String(text));
        Ok((status, value))
    }

    pub(crate) fn sql(&self, project: &str, query: &str) -> Result<Vec<Value>, String> {
        Api::sql(self, project, query)
    }
}

impl Api for Client {
    fn call(&self, method: &str, path: &str, body: Option<Body>) -> Result<(u16, Value), String> {
        Client::call(self, method, path, body)
    }

    fn set_client(&self, name: &str, version: &str) {
        self.set_mcp_client(name, version);
    }
}

fn out(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

fn run(cli: Cli) -> Result<bool, String> {
    let client = || {
        Client::new(cli.server.clone(), cli.token.clone()).map(|mut c| {
            c.tz = cli.tz.clone().filter(|t| !t.is_empty());
            c
        })
    };
    match &cli.command {
        Command::DeleteProject { id, confirm } => {
            let (status, v) = client()?.call(
                "DELETE",
                &format!("/api/projects/{id}?confirm={confirm}"),
                None,
            )?;
            out(&v);
            Ok(status == 200)
        }
        Command::Init { name } => {
            let body = json!({ "name": name });
            let c = client()?;
            let (status, mut v) = c.call("POST", "/api/projects", Some(Body::Json(body)))?;
            if status == 201 {
                v["keep_it_running"] = openlens_agentkit::keep_it_running(&c, &v);
            }
            out(&v);
            Ok(status == 201)
        }
        Command::Features {
            action:
                FeaturesCmd::Lint {
                    file,
                    src,
                    live,
                    project,
                    min_score,
                },
        } => {
            let text = std::fs::read_to_string(file)
                .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
            let mut report = openlens_agentkit::lint(&text, src);
            let mut ok = report["valid"] == true && report["errors"].as_u64() == Some(0);
            if *live {
                let (status, h) = client()?.call(
                    "GET",
                    &format!("/api/projects/{project}/feature-map/health"),
                    None,
                )?;
                if status != 200 {
                    ok = false;
                } else if let Some(min) = min_score {
                    ok &= h["score"].as_u64().unwrap_or(0) >= u64::from(*min);
                }
                report["live"] = h;
            }
            out(&report);
            Ok(ok)
        }
        Command::Features {
            action:
                FeaturesCmd::Push {
                    file,
                    project,
                    message,
                },
        } => {
            let text = std::fs::read_to_string(file)
                .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
            let q = message
                .as_deref()
                .map(|m| format!("?message={}", query_value(m)))
                .unwrap_or_default();
            let (status, v) = client()?.call(
                "PUT",
                &format!("/api/projects/{project}/feature-map{q}"),
                Some(Body::Text(text)),
            )?;
            out(&v);
            Ok(status == 200)
        }
        Command::Features {
            action: FeaturesCmd::Context { key, project },
        } => {
            let (status, v) = client()?.call(
                "GET",
                &format!(
                    "/api/projects/{project}/feature-map/features/{}",
                    query_value(key)
                ),
                None,
            )?;
            out(&v);
            Ok(status == 200)
        }
        Command::Features {
            action: FeaturesCmd::Overview { project },
        } => views::get(&client()?, project, "feature-map/overview", &[]),
        Command::Features {
            action: FeaturesCmd::Suggestions { project, limit },
        } => {
            let limit = limit.map(|l| l.to_string());
            let q = [("limit", limit.as_deref())];
            views::get(&client()?, project, "feature-map/suggestions", &q)
        }
        Command::Features {
            action: FeaturesCmd::Relations { project, feature },
        } => {
            let q = [("feature", feature.as_deref())];
            views::get(&client()?, project, "feature-map/relations", &q)
        }
        Command::Insights {
            project,
            env,
            role,
            release,
        } => {
            let q = [
                ("env", env.as_deref()),
                ("role", role.as_deref()),
                ("release", release.as_deref()),
            ];
            views::get(&client()?, project, "insights", &q)
        }
        Command::Pages(args) => pages::run(&client()?, args),
        Command::SessionDigest(args) => session_digest::run(&client()?, args),
        Command::Frictions(args) => frictions::run(&client()?, args),
        Command::FeatureHealth(args) => frictions::health(&client()?, args),
        Command::Handbook(args) => handbook::run(&client()?, args),
        Command::Subtraction(args) => subtraction::run(&client()?, args),
        Command::Signals(cmd) => commands::signals::run(&client()?, cmd),
        Command::Brief(args) => brief::run(&client()?, args),
        Command::Rhythm(args) => usage::rhythm(&client()?, args),
        Command::UseShape(args) => usage::shape(&client()?, args),
        Command::KpiReport {
            project,
            env,
            role,
            release,
            by,
        } => {
            let q = [
                ("env", env.as_deref()),
                ("role", role.as_deref()),
                ("release", release.as_deref()),
                ("by", by.as_deref()),
            ];
            views::get(&client()?, project, "kpi-report", &q)
        }
        Command::Verify { project } => verify(&client()?, project),
        Command::Sourcemaps {
            project,
            release,
            dir,
        } => release::sourcemaps(&client()?, project, release, dir),
        Command::Release {
            name,
            project,
            commit,
            from,
            env,
            sourcemaps,
            wait,
        } => release::release(
            &client()?,
            &release::Args {
                project,
                name,
                commit: commit.as_deref(),
                from: from.as_deref(),
                env,
                sourcemaps: sourcemaps.as_deref(),
                wait: *wait,
            },
        ),
        Command::Import {
            project,
            file,
            format,
            map,
        } => {
            let raw = std::fs::read_to_string(file)
                .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
            let (text, conversion_errors) = match format {
                Some(f) => {
                    let (lines, errors) = convert::convert(&raw, f, &convert::mapping(map)?)?;
                    (lines.join("\n"), errors)
                }
                None => (raw, Vec::new()),
            };
            let c = client()?;
            let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
            let (mut events, mut persons, mut skipped, mut rejected) =
                (0i64, 0i64, 0usize, Vec::new());
            for chunk in lines.chunks(5_000) {
                let (status, v) = c.call(
                    "POST",
                    &format!("/api/projects/{project}/import"),
                    Some(Body::Raw(chunk.join("\n"))),
                )?;
                match status {
                    200 => {
                        events += v["accepted_events"].as_i64().unwrap_or(0);
                        persons += v["persons"].as_i64().unwrap_or(0);
                        rejected.extend(
                            v["rejected"]
                                .as_array()
                                .cloned()
                                .unwrap_or_default()
                                .into_iter()
                                .take(20),
                        );
                    }
                    409 => skipped += 1,
                    _ => return Err(format!("import failed ({status}): {v}")),
                }
            }
            out(
                &json!({ "events": events, "persons": persons, "chunks_already_imported": skipped,
                "rejected_sample": rejected,
                "unreadable_rows": conversion_errors.len(),
                "unreadable_sample": conversion_errors.iter().take(20).collect::<Vec<_>>() }),
            );
            Ok(true)
        }
        Command::Export {
            project,
            from,
            to,
            out: path,
        } => {
            use std::io::Write;
            let parse = |d: &str| {
                let p: Vec<u32> = d.split('-').filter_map(|x| x.parse().ok()).collect();
                match p.as_slice() {
                    [y, m, dd] if (1..=12).contains(m) && (1..=31).contains(dd) => {
                        Ok((*y as i32, *m, *dd))
                    }
                    _ => Err(format!("{d} is not YYYY-MM-DD")),
                }
            };
            let (from, to) = (parse(from)?, parse(to)?);
            let days = days_between(from, to)?;
            let c = client()?;
            let mut file = std::fs::File::create(path).map_err(|e| e.to_string())?;
            let (mut rows, mut truncated) = (0usize, Vec::new());
            for day in days {
                let (status, v) = c.call(
                    "GET",
                    &format!("/api/projects/{project}/export?date={day}"),
                    None,
                )?;
                if status != 200 {
                    return Err(format!("export of {day} failed: {}", api_error(status, &v)));
                }
                let text = match &v {
                    Value::String(s) => s.clone(),
                    other => format!("{other}\n"),
                };
                if text.lines().count() >= 500_000 {
                    truncated.push(day.clone());
                }
                rows += text.lines().filter(|l| !l.is_empty()).count();
                file.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
            }
            out(
                &json!({ "rows": rows, "file": path.display().to_string(), "days_truncated": truncated }),
            );
            Ok(true)
        }
        Command::Annotate { project, note, day } => {
            let path = format!("/api/projects/{project}/timeline");
            let (status, v) = match note {
                Some(n) => client()?.call(
                    "POST",
                    &path,
                    Some(Body::Json(json!({ "body": n, "day": day }))),
                )?,
                None => client()?.call("GET", &path, None)?,
            };
            out(&v);
            Ok(status == 200 || status == 201)
        }
        Command::Env { action } => {
            let c = client()?;
            let (status, v) = match action {
                EnvCmd::List { project } => c.call(
                    "GET",
                    &format!("/api/projects/{project}/environments"),
                    None,
                )?,
                EnvCmd::Rule {
                    host,
                    env,
                    no_relabel,
                    project,
                } => c.call(
                    "PATCH",
                    &format!("/api/projects/{project}"),
                    Some(Body::Json(json!({
                        "environment_rule": { "host": host, "env": env },
                        "relabel": !no_relabel,
                    }))),
                )?,
                EnvCmd::Relabel {
                    host,
                    days,
                    dry_run,
                    project,
                } => c.call(
                    "POST",
                    &format!("/api/projects/{project}/environments"),
                    Some(Body::Json(
                        json!({ "host": host, "days": days, "dry_run": dry_run }),
                    )),
                )?,
                EnvCmd::Allow {
                    hosts,
                    confirm,
                    project,
                } => c.call(
                    "POST",
                    &format!("/api/projects/{project}/environments/allow"),
                    Some(Body::Json(json!({ "hosts": hosts, "confirm": confirm }))),
                )?,
                EnvCmd::Unrule { host, project } => c.call(
                    "PATCH",
                    &format!("/api/projects/{project}"),
                    Some(Body::Json(json!({ "remove_environment_rule": host }))),
                )?,
                EnvCmd::Alias { from, to, project } => c.call(
                    "PATCH",
                    &format!("/api/projects/{project}"),
                    Some(Body::Json(
                        json!({ "environment_alias": { "from": from, "to": to } }),
                    )),
                )?,
                EnvCmd::Unalias { from, project } => c.call(
                    "PATCH",
                    &format!("/api/projects/{project}"),
                    Some(Body::Json(json!({ "remove_environment_alias": from }))),
                )?,
                EnvCmd::Hide { env, project } => c.call(
                    "PATCH",
                    &format!("/api/projects/{project}"),
                    Some(Body::Json(json!({ "hide_environment": env }))),
                )?,
                EnvCmd::Show { env, project } => c.call(
                    "PATCH",
                    &format!("/api/projects/{project}"),
                    Some(Body::Json(json!({ "show_environment": env }))),
                )?,
                EnvCmd::Monitor {
                    env,
                    url,
                    level,
                    project,
                } => c.call(
                    "PATCH",
                    &format!("/api/projects/{project}"),
                    Some(Body::Json(
                        json!({ "environment_monitor": { "env": env, "url": url, "level": level } }),
                    )),
                )?,
                EnvCmd::Unmonitor { env, project } => c.call(
                    "PATCH",
                    &format!("/api/projects/{project}"),
                    Some(Body::Json(json!({ "remove_environment_monitor": env }))),
                )?,
            };
            out(&v);
            Ok(status == 200)
        }
        Command::Goals { project } => {
            let (status, v) =
                client()?.call("GET", &format!("/api/projects/{project}/goals"), None)?;
            out(&v);
            Ok(status == 200)
        }
        Command::Onboarding => {
            let (status, v) = client()?.call("GET", "/api/setup", None)?;
            out(&v);
            Ok(status == 200)
        }
        Command::NextActions { project, state } => {
            let mut path = format!("/api/projects/{project}/next-actions");
            if let Some(s) = state {
                path.push_str(&format!("?state={s}"));
            }
            let (status, v) = client()?.call("GET", &path, None)?;
            out(&v);
            Ok(status == 200)
        }
        Command::Maintenance { action } => maintenance::run(&client()?, action),
        Command::Announce { action } => announce::run(&client()?, action),
        Command::StatusPage { action } => status_page::run(&client()?, action),
        Command::Feedback {
            project,
            feature,
            days,
        } => voice::feedback(&client()?, project, feature.as_deref(), *days),
        Command::Accounts {
            project,
            state,
            limit,
        } => voice::accounts(&client()?, project, state.as_deref(), *limit),
        Command::Status { project } => {
            let (status, v) =
                client()?.call("GET", &format!("/api/projects/{project}/status"), None)?;
            out(&v);
            Ok(status == 200 && v["state"] != "down")
        }
        Command::Uptime {
            project,
            from,
            to,
            env,
        } => {
            let q: Vec<String> = [("from", from), ("to", to), ("env", env)]
                .into_iter()
                .filter_map(|(k, v)| v.as_ref().map(|v| format!("{k}={}", query_value(v))))
                .collect();
            let (status, v) = client()?.call(
                "GET",
                &format!("/api/projects/{project}/uptime/days?{}", q.join("&")),
                None,
            )?;
            out(&v);
            Ok(status == 200)
        }
        Command::Availability {
            project,
            env,
            target,
            clear,
        } => {
            let (status, v) = if target.is_some() || *clear {
                let body = serde_json::json!({ "environment": env, "target": target });
                client()?.call(
                    "PUT",
                    &format!("/api/projects/{project}/uptime/target"),
                    Some(Body::Json(body)),
                )?
            } else {
                let q = env
                    .as_ref()
                    .map(|e| format!("?env={}", query_value(e)))
                    .unwrap_or_default();
                client()?.call(
                    "GET",
                    &format!("/api/projects/{project}/uptime/report{q}"),
                    None,
                )?
            };
            out(&v);
            Ok(status == 200)
        }
        Command::Incidents {
            project,
            before,
            limit,
        } => {
            let mut path = format!("/api/projects/{project}/incidents?limit={limit}");
            if let Some(b) = before {
                path.push_str(&format!("&before={b}"));
            }
            let (status, v) = client()?.call("GET", &path, None)?;
            out(&v);
            Ok(status == 200)
        }
        Command::Lifecycle { project, by, env } => {
            let q: Vec<String> = [("by", by), ("env", env)]
                .into_iter()
                .filter_map(|(k, v)| v.as_deref().map(|v| format!("{k}={}", query_value(v))))
                .collect();
            let path = format!(
                "/api/projects/{}/lifecycle?{}",
                query_value(project),
                q.join("&")
            );
            let (status, v) = client()?.call("GET", &path, None)?;
            out(&v);
            Ok(status == 200)
        }
        Command::Flows {
            project,
            from,
            to_success,
        } => {
            let mut q = Vec::new();
            if let Some(f) = from {
                q.push(format!("from={}", f.replace(['&', '#', ' '], "")));
            }
            if *to_success {
                q.push("to=success".to_owned());
            }
            let (status, v) = client()?.call(
                "GET",
                &format!("/api/projects/{project}/flows?{}", q.join("&")),
                None,
            )?;
            out(&v);
            Ok(status == 200)
        }
        Command::Comments {
            project,
            session,
            at,
            add,
        } => {
            let c = client()?;
            let path = format!("/api/projects/{project}/replays/{session}/comments");
            let (status, v) = match add {
                Some(body) => c.call(
                    "POST",
                    &path,
                    Some(Body::Json(json!({ "at": at, "body": body }))),
                )?,
                None => c.call("GET", &path, None)?,
            };
            out(&v);
            Ok(status == 200 || status == 201)
        }
        Command::Users { action } => {
            let c = client()?;
            let (status, v) = match action {
                UsersCmd::List => c.call("GET", "/api/users", None)?,
                UsersCmd::Update {
                    id,
                    name,
                    email,
                    role,
                    projects,
                    timezone,
                } => {
                    let mut b = serde_json::Map::new();
                    for (k, v) in [
                        ("name", name),
                        ("email", email),
                        ("role", role),
                        ("timezone", timezone),
                    ] {
                        if let Some(v) = v {
                            b.insert(k.into(), json!(v));
                        }
                    }
                    match projects.as_deref() {
                        Some("all") => {
                            b.insert("all_projects".into(), json!(true));
                        }
                        Some(p) => {
                            b.insert(
                                "projects".into(),
                                json!(
                                    p.split(',')
                                        .map(str::trim)
                                        .filter(|s| !s.is_empty())
                                        .collect::<Vec<_>>()
                                ),
                            );
                        }
                        None => {}
                    }
                    c.call(
                        "PATCH",
                        &format!("/api/users/{id}"),
                        Some(Body::Json(Value::Object(b))),
                    )?
                }
                UsersCmd::Disable { id } | UsersCmd::Enable { id } => {
                    let off = matches!(action, UsersCmd::Disable { .. });
                    c.call(
                        "PATCH",
                        &format!("/api/users/{id}"),
                        Some(Body::Json(json!({ "disabled": off }))),
                    )?
                }
                UsersCmd::Delete { id } => c.call("DELETE", &format!("/api/users/{id}"), None)?,
            };
            out(&v);
            Ok(status == 200)
        }
        Command::Tokens { action } => {
            let c = client()?;
            let (status, v) = match action {
                TokensCmd::List { owner } => {
                    let path = match owner {
                        Some(o) => format!("/api/tokens?owner={}", query_value(o)),
                        None => "/api/tokens".to_owned(),
                    };
                    c.call("GET", &path, None)?
                }
                TokensCmd::Create {
                    owner,
                    scope,
                    projects,
                    label,
                } => c.call(
                    "POST",
                    "/api/tokens",
                    Some(Body::Json(
                        json!({ "scope": scope, "projects": projects, "label": label, "owner": owner }),
                    )),
                )?,
                TokensCmd::Assign { id, owner } => c.call(
                    "PUT",
                    &format!("/api/tokens/{}/owner", query_value(id)),
                    Some(Body::Json(json!({ "owner": owner }))),
                )?,
                TokensCmd::Revoke { id } => c.call(
                    "DELETE",
                    &format!("/api/tokens/{}", query_value(id)),
                    None,
                )?,
            };
            out(&v);
            Ok(status == 200)
        }
        Command::Flags { action } => {
            let c = client()?;
            let (status, v) = match action {
                FlagsCmd::List { project } => {
                    c.call("GET", &format!("/api/projects/{project}/flags"), None)?
                }
                FlagsCmd::Set {
                    key,
                    project,
                    rollout,
                    off,
                    roles,
                    accounts,
                    description,
                    rules,
                } => {
                    let rules = rules
                        .iter()
                        .map(|r| openlens_flags::Rule::parse(r))
                        .collect::<Result<Vec<_>, String>>()?;
                    c.call(
                        "PUT",
                        &format!("/api/projects/{project}/flags/{key}"),
                        Some(Body::Json(json!({
                            "key": key, "enabled": !off, "rollout": rollout, "roles": roles,
                            "accounts": accounts, "description": description, "rules": rules,
                        }))),
                    )?
                }
                FlagsCmd::Delete { key, project } => c.call(
                    "DELETE",
                    &format!("/api/projects/{project}/flags/{key}"),
                    None,
                )?,
            };
            out(&v);
            Ok(status == 200)
        }
        Command::Surveys { action } => {
            let c = client()?;
            let (status, v) = match action {
                SurveysCmd::List { project } => {
                    c.call("GET", &format!("/api/projects/{project}/surveys"), None)?
                }
                SurveysCmd::Set {
                    key,
                    project,
                    question,
                    kind,
                    choices,
                    trigger,
                    sample,
                    roles,
                    off,
                } => c.call(
                    "PUT",
                    &format!("/api/projects/{project}/surveys/{key}"),
                    Some(Body::Json(json!({
                        "key": key, "question": question, "kind": kind, "choices": choices,
                        "trigger": trigger, "sample": sample, "roles": roles, "enabled": !off,
                    }))),
                )?,
                SurveysCmd::Delete { key, project } => c.call(
                    "DELETE",
                    &format!("/api/projects/{project}/surveys/{key}"),
                    None,
                )?,
            };
            out(&v);
            Ok(status == 200)
        }
        Command::Rules => {
            println!("{}", RULES_SNIPPET.trim_end());
            Ok(true)
        }
        Command::LoginLink {
            email,
            role,
            projects,
        } => {
            let body = email.as_ref().map(|e| {
                Body::Json(json!({
                    "email": e,
                    "role": role,
                    "projects": projects.as_ref().map(|p| p.split(',').map(str::trim).collect::<Vec<_>>()),
                }))
            });
            let (status, v) = client()?.call("POST", "/api/login-links", body)?;
            out(&v);
            Ok(status == 200)
        }
        Command::Sql { project, query } => {
            let rows = client()?.sql(project, query)?;
            out(&json!({ "rows": rows }));
            Ok(true)
        }
        Command::Guide => {
            let c = client().or_else(|_| Client::new(cli.server.clone(), Some(String::new())))?;
            let (status, v) = c.call("GET", "/agents.md", None)?;
            println!("{}", v.as_str().unwrap_or_default());
            Ok(status == 200)
        }
        Command::Mcp {
            automation_read_root,
            automation_write_root,
            profile,
        } => {
            let tools = openlens_agentkit::OpenLensTools::new(
                client()?,
                automation_read_root,
                automation_write_root,
                *profile,
            )?;
            openlens_mcp::serve(&tools, "openlens", env!("CARGO_PKG_VERSION"))
                .map_err(|e| e.to_string())?;
            Ok(true)
        }
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            out(&json!({ "error": e }));
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod http_tests;
