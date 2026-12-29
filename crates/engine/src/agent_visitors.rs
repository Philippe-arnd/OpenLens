//! Agent visitors (#1094, D-233): the sessions a browsing agent made for
//! someone, counted apart from people, with the tasks they completed, and
//! the controls an agent cannot use because they have no name.
//!
//! Ingestion marks the events of such a session with [`AGENT`] and
//! [`AGENT_BY`], and files the production ones in the environment
//! [`AGENT_ENVIRONMENT`]: every number about people reads its own
//! environment, so none of them counts an agent. This module reads that
//! environment.
//!
//! What it says is only as sure as its source, which every row gives: a
//! verified signature names the agent; the browser's own automation
//! marker, or a signature that could not be verified, is a hint.

use chrono::{DateTime, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;

pub use crate::environments::AGENT_ENVIRONMENT;
use crate::maphealth::ROUTE_SQL;
use crate::{Filters, Result, Span, TaskValue, before, int, text};

/// The property naming the agent of a session: the host of a verified
/// signature, else [`UNKNOWN`]. Written by the server only.
pub const AGENT: &str = "$agent";
/// The property saying how the agent was found: [`BY_SIGNATURE`],
/// [`BY_CLAIM`] or [`BY_AUTOMATION`]. Written by the server only.
pub const AGENT_BY: &str = "$agent_by";
/// The name of an agent no verified signature names.
pub const UNKNOWN: &str = "unknown";
/// The request was signed, and its signature was verified.
pub const BY_SIGNATURE: &str = "signature";
/// The request said it was signed, but the signature was not verified.
pub const BY_CLAIM: &str = "claim";
/// The browser said it is automated (`navigator.webdriver`).
pub const BY_AUTOMATION: &str = "automation";

/// Days read when none are asked for, and at most.
pub const MAX_DAYS: i64 = 30;
/// Agents listed at most; the totals count every one read.
const MAX_AGENTS: usize = 20;
/// Groups of agents read at most.
const MAX_GROUPS: usize = 1_000;
/// Controls listed at most.
const MAX_CONTROLS: usize = 20;

/// The sessions of one agent, found one way.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AgentRow {
    /// The host whose key signed the requests, or `unknown`.
    pub agent: String,
    /// `signature` (verified), `claim` or `automation` (hints).
    pub by: String,
    /// Its sessions.
    pub sessions: i64,
    /// Its task success, defined as people's is (D-165).
    pub value: TaskValue,
    /// When its last event came (UTC).
    pub last_seen: Option<String>,
}

/// A clicked control with no accessible name: an agent, or a screen
/// reader, cannot tell what it does.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UnnamedControl {
    /// The page's route: `/orders/:id` for every order.
    pub path: String,
    /// A short CSS selector: tags, ids and classes the authors wrote.
    pub element: String,
    /// Clicks, by people and by agents.
    pub clicks: i64,
    /// Of them, clicks made in agent sessions.
    pub agent_clicks: i64,
    /// Of them, rage clicks: pressed again and again.
    pub rage_clicks: i64,
    /// Sessions with such a click.
    pub sessions: i64,
}

/// The sessions by agents over some days, and what agents cannot use.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct AgentVisitors {
    /// Agent sessions.
    pub sessions: i64,
    /// The task success of all of them together.
    pub value: TaskValue,
    /// Per agent and way it was found, most sessions first (20 at most).
    pub agents: Vec<AgentRow>,
    /// Clicked controls with no accessible name, most clicks first (20 at
    /// most).
    pub unnamed_controls: Vec<UnnamedControl>,
}

/// The agent sessions over `span` before `now`, with the role and release
/// of `f`. `src` is the board's event source, `map` the feature map.
pub(crate) async fn sessions(
    q: &QueryEngine,
    project: &str,
    src: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    span: Span,
    now: DateTime<Utc>,
) -> Result<AgentVisitors> {
    let f = Filters {
        environment: AGENT_ENVIRONMENT.to_owned(),
        ..f.clone()
    };
    let q = &q.with_params(&f.params()?);
    let w = f.clause_span(span, now)?;
    let success = crate::board_sessions::success_features(map, None)?;
    // One task per session and feature with a success event, as people's:
    // a session still open counts for none (D-252).
    let still = crate::session_over::still("timestamp", now);
    let tasks = match &success {
        Some((keys, done)) => format!(
            "(SELECT session_id, count(*) AS started, sum(CASE WHEN ok > 0 THEN 1 ELSE 0 END) AS completed \
              FROM (SELECT session_id, feature, sum(CASE WHEN {done} THEN 1 ELSE 0 END) AS ok FROM {src} \
                    WHERE {w} AND session_id IS NOT NULL AND feature IN ({keys}) \
                    GROUP BY session_id, feature HAVING {still} = 0) x GROUP BY session_id)"
        ),
        None => format!(
            "(SELECT session_id, 1 AS started, \
              max(CASE WHEN feature IS NOT NULL THEN 1 ELSE 0 END) AS completed FROM {src} \
              WHERE {w} AND session_id IS NOT NULL GROUP BY session_id HAVING {still} = 0)"
        ),
    };
    let sql = format!(
        "SELECT s.agent AS agent, s.how AS how, count(*) AS sessions, \
         coalesce(sum(t.started), 0) AS started, coalesce(sum(t.completed), 0) AS completed, \
         CAST(max(s.last_ts) AS VARCHAR) AS last_seen FROM \
         (SELECT session_id, coalesce(max(signed), '{UNKNOWN}') AS agent, \
                 CASE WHEN max(signed) IS NOT NULL THEN '{BY_SIGNATURE}' \
                      WHEN max(claimed) = 1 THEN '{BY_CLAIM}' ELSE '{BY_AUTOMATION}' END AS how, \
                 max(timestamp) AS last_ts FROM \
            (SELECT session_id, timestamp, \
                    CASE WHEN properties LIKE '%\"{AGENT_BY}\":\"{BY_SIGNATURE}\"%' \
                         THEN regexp_match(properties, '\"\\{AGENT}\":\"([a-z0-9.-]{{1,253}})\"')[1] END AS signed, \
                    CASE WHEN properties LIKE '%\"{AGENT_BY}\":\"{BY_CLAIM}\"%' THEN 1 ELSE 0 END AS claimed \
             FROM {src} WHERE {w} AND session_id IS NOT NULL) e GROUP BY session_id) s \
         LEFT JOIN {tasks} t ON t.session_id = s.session_id \
         GROUP BY s.agent, s.how ORDER BY sessions DESC, agent, how LIMIT {MAX_GROUPS}"
    );
    let rows = q.sql(project, &sql).await?.rows;
    let completion = success.is_some();
    let mut agents: Vec<AgentRow> = rows
        .iter()
        .map(|r| AgentRow {
            agent: text(r, "agent").unwrap_or_default(),
            by: text(r, "how").unwrap_or_default(),
            sessions: int(r, "sessions"),
            value: TaskValue::new(int(r, "started"), int(r, "completed"), completion),
            last_seen: text(r, "last_seen"),
        })
        .collect();
    let sum = |n: fn(&AgentRow) -> i64| agents.iter().map(n).sum::<i64>();
    let (total, started, completed) = (
        sum(|a| a.sessions),
        sum(|a| a.value.started),
        sum(|a| a.value.completed),
    );
    agents.truncate(MAX_AGENTS);
    Ok(AgentVisitors {
        sessions: total,
        value: TaskValue::new(started, completed, completion),
        agents,
        unnamed_controls: Vec::new(),
    })
}

/// The clicked controls with no accessible name over the last `days`
/// days, in production and in the agents' sessions.
async fn unnamed_controls(
    q: &QueryEngine,
    project: &str,
    days: i64,
    now: DateTime<Utc>,
) -> Result<Vec<UnnamedControl>> {
    let since = (now - chrono::Duration::days(days)).format("%Y-%m-%d");
    let production = openlens_event::DEFAULT_ENVIRONMENT;
    let sql = format!(
        "SELECT page, element, count(*) AS clicks, count(DISTINCT session_id) AS sessions, \
         sum(CASE WHEN environment = '{AGENT_ENVIRONMENT}' THEN 1 ELSE 0 END) AS agent_clicks, \
         sum(CASE WHEN click_rage THEN 1 ELSE 0 END) AS rage_clicks FROM \
         (SELECT coalesce({ROUTE_SQL}, '') AS page, session_id, environment, click_rage, \
                 regexp_match(properties, '\"\\$unnamed\":\"([^\"\\\\]{{1,120}})\"')[1] AS element \
          FROM events WHERE date >= '{since}' AND timestamp >= {from} \
          AND environment IN ('{production}', '{AGENT_ENVIRONMENT}') AND event = '$click' \
          AND NOT is_internal(distinct_id) AND properties LIKE '%\"$unnamed\"%') c \
         WHERE element IS NOT NULL GROUP BY page, element \
         ORDER BY clicks DESC, page, element LIMIT {MAX_CONTROLS}",
        from = before(now, days * 86_400),
    );
    let r = q.sql(project, &sql).await?;
    Ok(r.rows
        .iter()
        .map(|r| UnnamedControl {
            path: text(r, "page").unwrap_or_default(),
            element: text(r, "element").unwrap_or_default(),
            clicks: int(r, "clicks"),
            agent_clicks: int(r, "agent_clicks"),
            rage_clicks: int(r, "rage_clicks"),
            sessions: int(r, "sessions"),
        })
        .collect())
}

/// The sessions by agents over the last `days` days (1 to
/// [`MAX_DAYS`]), and the controls no agent can name.
pub async fn read(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    days: i64,
    now: DateTime<Utc>,
) -> Result<AgentVisitors> {
    let days = days.clamp(1, MAX_DAYS);
    let (src, f) = (crate::source(map), Filters::default());
    let (visits, controls) = futures::join!(
        sessions(q, project, &src, map, &f, Span::days(days), now),
        unnamed_controls(q, project, days, now),
    );
    Ok(AgentVisitors {
        unnamed_controls: controls?,
        ..visits?
    })
}
