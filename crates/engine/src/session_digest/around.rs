//! What surrounds one recorded session (#1061): the browser, system,
//! device and network its events name, and the other sessions that hit
//! the same error. Read for the replay page's header and its *Other
//! sessions with the same error*, and returned with the digest so an agent
//! reads the same.

use chrono::{DateTime, Duration, Utc};
use openlens_query::QueryEngine;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::{EngineError, Result};

/// Where a session ran, as its events say: the server reads the browser,
/// system and device from the page views' user agent (#225), the SDK
/// sends the network the browser reports with web vitals. Each is absent
/// when no event names it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Context {
    /// The release of the session's last event that names one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release: Option<String>,
    /// The browser (`Safari`, `Chrome`…).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser: Option<String>,
    /// The operating system (`iOS`, `Windows`…).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
    /// `phone`, `tablet` or `desktop`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// The network as the browser says it (`4g`, `3g`…).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub network: Option<String>,
}

/// The days of other sessions read for the same error: the frictions'
/// longest window (D-155), within the 30 days recordings are kept.
pub const SAME_ERROR_DAYS: i64 = 14;
/// The most sessions with the same error read from the events.
const SAME_ERROR_LOOKUP: usize = 50;

fn opt(r: &Map<String, Value>, k: &str) -> Option<String> {
    r.get(k)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn params(session: &str) -> Result<openlens_sqlgen::Params> {
    let mut p = openlens_sqlgen::Params::new();
    p.set("session", session)
        .map_err(|_| EngineError::InvalidFilter("session"))?;
    Ok(p)
}

/// The browser, system, device and network of `session`, read from
/// `src` around `started` (as [`super::tracked`] reads). The release is
/// left to the caller, which has the session's events.
pub(crate) async fn context(
    q: &QueryEngine,
    project: &str,
    src: &str,
    session: &str,
    started: DateTime<Utc>,
) -> Result<Context> {
    let since = (started - Duration::days(1)).format("%Y-%m-%d");
    let until = (started + Duration::days(2)).format("%Y-%m-%d");
    let sql = format!(
        "SELECT max(regexp_match(properties, '\"\\$browser\":\"([A-Za-z ]{{1,40}})\"')[1]) AS browser, \
         max(regexp_match(properties, '\"\\$os\":\"([A-Za-z]{{1,20}})\"')[1]) AS os, \
         max(regexp_match(properties, '\"\\$device\":\"([a-z]{{1,10}})\"')[1]) AS device, \
         max(regexp_match(properties, '\"\\$network\":\"([a-z0-9-]{{1,12}})\"')[1]) AS network \
         FROM {src} WHERE date >= '{since}' AND date <= '{until}' \
         AND session_id = $session AND event IN ('$pageview', '$vital')"
    );
    let rows = q
        .with_params(&params(session)?)
        .sql(project, &sql)
        .await?
        .rows;
    let r = rows.first().cloned().unwrap_or_default();
    Ok(Context {
        release: None,
        browser: opt(&r, "browser"),
        os: opt(&r, "os"),
        device: opt(&r, "device"),
        network: opt(&r, "network"),
    })
}

/// The sessions of `recorded` (recording ids) with an error of the same
/// group (the Errors page's fingerprint) as one of `session`'s errors, in
/// the last [`SAME_ERROR_DAYS`] days, the latest first, at most
/// [`SAME_ERROR_LOOKUP`]. Filtered on the recordings before the limit:
/// most sessions are not recorded. `started` places the session's own
/// errors.
pub(crate) async fn same_error(
    q: &QueryEngine,
    project: &str,
    src: &str,
    session: &str,
    recorded: &[String],
    started: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<Vec<String>> {
    // Recording ids are `[A-Za-z0-9_-]{1,64}` (checked): safe as literals.
    let ids: Vec<String> = recorded
        .iter()
        .filter(|s| openlens_replay::valid_id(s) && s.as_str() != session)
        .map(|s| format!("'{s}'"))
        .collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let ids = ids.join(", ");
    let fp = crate::errors::FINGERPRINT;
    let (a, b) = (
        (started - Duration::days(1)).format("%Y-%m-%d"),
        (started + Duration::days(2)).format("%Y-%m-%d"),
    );
    let since = (now - Duration::days(SAME_ERROR_DAYS)).format("%Y-%m-%d");
    let sql = format!(
        "WITH mine AS (SELECT DISTINCT {fp} AS fp FROM (SELECT error_message AS msg, error_source AS source \
           FROM {src} WHERE date >= '{a}' AND date <= '{b}' AND event = '$error' AND session_id = $session) m), \
         other AS (SELECT session_id, timestamp, {fp} AS fp FROM (SELECT session_id, timestamp, \
           error_message AS msg, error_source AS source FROM {src} WHERE date >= '{since}' \
           AND event = '$error' AND session_id IN ({ids})) o) \
         SELECT session_id AS s FROM other WHERE fp IN (SELECT fp FROM mine) \
         GROUP BY session_id ORDER BY max(timestamp) DESC LIMIT {SAME_ERROR_LOOKUP}"
    );
    let rows = q
        .with_params(&params(session)?)
        .sql(project, &sql)
        .await?
        .rows;
    Ok(rows
        .iter()
        .filter_map(|r| opt(r, "s"))
        .filter(|s| openlens_replay::valid_id(s))
        .collect())
}
