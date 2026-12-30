//! Event schema, identifiers and input validation for captured events.
//!
//! Everything that arrives on `/capture` is hostile until it has passed
//! through [`normalize_batch`]: sizes, nesting depth and counts are bounded,
//! client clocks are corrected, and the result is a flat [`Event`] with the
//! dimensions OpenLens slices by (role, account, plan, feature, page)
//! promoted to their own fields.
//!
//! Layer: L0 (see `docs/architecture.md`).

use std::borrow::Cow;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub mod address;
pub mod ai;
pub mod daily_id;
pub mod display_name;
pub mod facts;
pub mod feedback;
pub mod invite;
pub mod mood;
pub mod route_label;
pub mod search;
pub mod secrets;
pub mod vital;
pub use facts::{Facts, facts};
pub use vital::{Vital, vital};

/// Limits applied to every incoming batch. They are deliberately generous for
/// real SDK traffic and small enough that one request cannot exhaust memory.
pub mod limits {
    /// Maximum events in one batch.
    pub const MAX_BATCH_EVENTS: usize = 1_000;
    /// Maximum length of an event name, in bytes.
    pub const MAX_EVENT_NAME: usize = 200;
    /// Maximum length of a distinct id, session id or uuid, in bytes.
    pub const MAX_ID: usize = 200;
    /// Maximum length of a promoted string dimension (url, role, ...), in bytes.
    pub const MAX_DIMENSION: usize = 2_048;
    /// Maximum serialized size of one event's properties, in bytes.
    pub const MAX_PROPERTIES_BYTES: usize = 64 * 1024;
    /// Maximum JSON nesting depth inside properties.
    pub const MAX_DEPTH: usize = 10;
    /// Client timestamps further than this in the future are not trusted.
    pub const MAX_FUTURE_SKEW_SECS: i64 = 3_600;
}

/// Event names with a meaning to OpenLens. Apps may send any other name.
pub mod names {
    /// A page view (also emitted on client-side route changes).
    pub const PAGEVIEW: &str = "$pageview";
    /// A click on an interactive element.
    pub const CLICK: &str = "$click";
    /// The user was identified; `$set` carries role/account/plan.
    pub const IDENTIFY: &str = "$identify";
    /// A feature was used (task start).
    pub const FEATURE: &str = "$feature";
    /// An uncaught error or unhandled rejection.
    pub const ERROR: &str = "$error";
    /// A Web Vitals measurement (`$name`, `$value`, `$rating`).
    pub const VITAL: &str = "$vital";
    /// A failed network request (`$path`, `$status`).
    pub const REQUEST_FAILED: &str = "$request_failed";
    /// Server request stats of one route in one 10-minute window, sent by
    /// the server SDKs (#593): one data point of OpenTelemetry's
    /// `http.server.request.duration` histogram (#601): `http.request.method`,
    /// `http.route`, `http.response.status_code`, `count`, `sum`, `min`,
    /// `max` (seconds) and `bucket_counts`. Not user
    /// activity: the `events` view leaves them out.
    pub const REQUEST_STATS: &str = "$request_stats";
    /// Runtime health of one server process, sent by the Node SDK (#610,
    /// D-087): one at the process start (`process.start`) and one per
    /// 10-minute window, with `nodejs.eventloop.delay.p50` and `.p99`
    /// (seconds), the largest `process.memory.usage` (RSS) and
    /// `v8js.memory.heap.used` (bytes). Not user activity: the `events`
    /// view leaves them out.
    pub const RUNTIME_STATS: &str = "$runtime_stats";
    /// Outgoing calls to one external host in one 10-minute window, sent
    /// by the Node SDK (`captureOutgoing()`) and OTLP (#608, D-090): one
    /// data point of OpenTelemetry's `http.client.request.duration`
    /// histogram: `http.request.method`, `server.address` (the host only),
    /// `http.response.status_code` (0 without a response, then
    /// `error.type`), `count`, `sum`, `min`, `max` (seconds) and
    /// `bucket_counts`. Not user activity: the `events` view leaves them
    /// out.
    pub const CLIENT_STATS: &str = "$client_stats";
    /// The trace ids one server process received in one 10-minute window,
    /// as a Bloom filter (#959, D-157): `$filter` (the algorithm,
    /// `ol-bloom-1`), `bits` (base64), `n` (ids added) and `saturated`.
    /// Sent by the Node SDK with its route stats; checked and made
    /// canonical at ingestion. Not user activity: the `events` view
    /// leaves them out.
    pub const TRACE_FILTER: &str = "$trace_filter";
    /// What a user says (#718, D-116): `$text`, and optionally `$about`
    /// (a feature key) and `$rating` (1 to 5). See [`crate::feedback`].
    pub const FEEDBACK: &str = "$feedback";
    /// The answer to the mood check (#1083, D-177): `$level` (1 to 3), and
    /// optionally `$text`, `$after` and `$about`. See [`crate::mood`].
    pub const MOOD: &str = "$mood";
    /// The mood check was shown (#1083, D-177): what the share who answer
    /// is measured against.
    pub const MOOD_SHOWN: &str = "$mood_shown";
    /// A feedback someone heard and an agent recorded (#1130, D-183):
    /// `$text`, `$source` (`conversation`, `email` or `support`), and
    /// optionally `$about` and `$rating`. Written by `feedback.record`
    /// only: capture refuses it. Second-hand, so no user activity: the
    /// `events` view leaves it out. See [`crate::feedback::recorded`].
    pub const FEEDBACK_RECORDED: &str = "$feedback_recorded";
    /// What became of an AI feature's answer (#1101, D-221), never its
    /// content. See [`crate::ai`].
    pub const AI_OUTCOME: &str = "$ai_outcome";
    /// A search in the app (#1104, D-220): `$results`, and `$text` only
    /// when it is 0. See [`crate::search`].
    pub const SEARCH: &str = "$search";
    /// Reserved (#1102, D-251): a subscription is recorded by the app's
    /// server with an API token (`subscriptions.record`), never as an
    /// event, since the capture key is public. Capture refuses the name.
    pub const SUBSCRIPTION: &str = "$subscription";
    /// Distinct id of server events tied to no user (#593): left out of
    /// release shares.
    pub const SERVER_ID: &str = "$server";
    /// The account's creation date on an `$identify` (#707, D-111), RFC
    /// 3339: the person's signup when it is known.
    pub const CREATED_AT: &str = "$created_at";
}

/// The earliest signup date accepted (#707, D-111): an older one is a
/// placeholder (`1970-01-01`), not an account's creation.
const SIGNUP_FLOOR: &str = "1990-01-01T00:00:00Z";

/// An account's creation date as sent (`created_at`, RFC 3339), when it is
/// one (#707, D-111): at most 64 bytes, parseable, not before 1990 and not
/// after `now`. Anything else is ignored, never an error: the signup then
/// falls back to the first `$identify`.
#[must_use]
pub fn signup_date(s: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    if s.len() > 64 {
        return None;
    }
    let t = parse_ts(s.trim())?;
    let floor = parse_ts(SIGNUP_FLOOR)?;
    (t >= floor && t <= now).then_some(t)
}

/// The signup date an `$identify`'s stored properties carry
/// (`$created_at`, see [`signup_date`]).
#[must_use]
pub fn signup_of(properties: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    if !properties.contains(names::CREATED_AT) {
        return None;
    }
    let Ok(Value::Object(p)) = serde_json::from_str::<Value>(properties) else {
        return None;
    };
    p.get(names::CREATED_AT)
        .and_then(Value::as_str)
        .and_then(|s| signup_date(s, now))
}

/// One event as sent by an SDK.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawEvent {
    /// Event name.
    pub event: String,
    /// Stable id of the user (or anonymous visitor).
    #[serde(default)]
    pub distinct_id: Option<String>,
    /// Client timestamp, RFC 3339.
    #[serde(default)]
    pub timestamp: Option<String>,
    /// Session id assigned by the SDK.
    #[serde(default)]
    pub session_id: Option<String>,
    /// Client-generated id, used for de-duplication.
    #[serde(default)]
    pub uuid: Option<String>,
    /// Free-form properties.
    #[serde(default)]
    pub properties: Option<Map<String, Value>>,
}

/// A batch as posted to `/capture`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct CaptureBatch {
    /// Project API key (may also come from a header or the query string).
    #[serde(default)]
    pub key: Option<String>,
    /// Client time when the batch was sent, RFC 3339; used to correct skew.
    #[serde(default)]
    pub sent_at: Option<String>,
    /// The events.
    #[serde(default)]
    pub batch: Vec<RawEvent>,
}

/// A validated, normalized event, ready for storage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// Unique id (client-supplied when valid, otherwise a v7 UUID).
    pub uuid: String,
    /// Project the event belongs to.
    pub project: String,
    /// Event name.
    pub event: String,
    /// User or visitor id.
    pub distinct_id: String,
    /// Session id, when the SDK sent one.
    pub session_id: Option<String>,
    /// When the event happened (skew-corrected).
    pub timestamp: DateTime<Utc>,
    /// When the server received it.
    pub received_at: DateTime<Utc>,
    /// Full page URL (`$current_url`).
    pub url: Option<String>,
    /// Page path (`$pathname`).
    pub path: Option<String>,
    /// Feature key (`$feature`).
    pub feature: Option<String>,
    /// Raw role value as the app sent it (`$role`); mapped to a canonical
    /// role at query time using the feature map.
    pub role: Option<String>,
    /// Account / organisation id (`$account`).
    pub account: Option<String>,
    /// Plan (`$plan`).
    pub plan: Option<String>,
    /// Deployment environment (`$environment`): `production` when unset.
    #[serde(default = "default_environment")]
    pub environment: String,
    /// Release (`$release`): version or commit of the app that sent it.
    #[serde(default)]
    pub release: Option<String>,
    /// Feature flags on for the user, comma-separated and sorted (`$flags`).
    #[serde(default)]
    pub flags: Option<String>,
    /// Remaining properties, serialized JSON object.
    pub properties: String,
}

/// Environment assumed when the SDK sends none.
pub const DEFAULT_ENVIRONMENT: &str = "production";

fn default_environment() -> String {
    DEFAULT_ENVIRONMENT.to_owned()
}

/// Normalize an environment name: lowercase, common aliases folded
/// (`prod` → `production`, `dev`/`local` → `development`, `stage` →
/// `staging`), anything else kept as sent.
pub fn normalize_environment(raw: &str) -> String {
    let e = raw.trim().to_ascii_lowercase();
    match e.as_str() {
        "" | "prod" | "live" => DEFAULT_ENVIRONMENT.to_owned(),
        "dev" | "local" | "localhost" => "development".to_owned(),
        "stage" | "stg" => "staging".to_owned(),
        "preview" | "review" => "preview".to_owned(),
        _ => e,
    }
}

/// Environment of an event whose host no rule and no hostname pattern
/// classifies (D-034): kept apart, counted in no production number.
pub const UNKNOWN_ENVIRONMENT: &str = "unknown";

/// The host of a page URL, lowercase, without port: `https://App.x:8080/a`
/// gives `app.x`. `None` when the URL has no `scheme://host`.
#[must_use]
pub fn host_of(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = if authority.starts_with('[') {
        // IPv6 literal: keep the brackets, drop the port.
        authority.split_once(']').map(|(h, _)| format!("{h}]"))?
    } else {
        authority.split(':').next().unwrap_or_default().to_owned()
    };
    let host = host.trim().to_ascii_lowercase();
    (!host.is_empty() && host.len() <= 253).then_some(host)
}

/// The environment a hostname pattern gives `host`, as the browser SDK
/// detects it (`sdk/js/src/env.ts`, D-012), or `None` when no pattern
/// matches (the SDK then says `production`).
#[must_use]
pub fn detected_environment(host: &str) -> Option<&'static str> {
    let h = host.to_ascii_lowercase();
    if h == "localhost"
        || h == "0.0.0.0"
        || h == "[::1]"
        || h.starts_with("127.")
        || h.ends_with(".local")
        || h.ends_with(".localhost")
        || h.ends_with(".test")
    {
        return Some("development");
    }
    // Labels split on `.` and `-`, as the SDK's `(^|[.-])word([.-]|$)`.
    let labels: Vec<&str> = h.split(['.', '-']).collect();
    if labels
        .iter()
        .any(|l| matches!(*l, "staging" | "stage" | "stg"))
    {
        return Some("staging");
    }
    if labels.iter().any(|l| matches!(*l, "preview" | "review"))
        || pull_request_label(&h)
        || h.ends_with(".vercel.app")
        || h.ends_with(".netlify.app")
    {
        return Some("preview");
    }
    None
}

/// `pr-<digits>` between separators (`.`, `-`) or the ends, as the SDK's
/// `(^|[.-])pr-\d+([.-]|$)`.
fn pull_request_label(h: &str) -> bool {
    let b = h.as_bytes();
    h.match_indices("pr-").any(|(i, _)| {
        let starts = i == 0 || matches!(b[i - 1], b'.' | b'-');
        let digits = b[i + 3..].iter().take_while(|c| c.is_ascii_digit()).count();
        let end = i + 3 + digits;
        starts && digits > 0 && (end == b.len() || matches!(b[end], b'.' | b'-'))
    })
}

/// What the browser SDK sends for `host` when the app sets no environment:
/// the pattern's environment, or `production` (D-012).
#[must_use]
pub fn sdk_guess(host: &str) -> &'static str {
    detected_environment(host).unwrap_or(DEFAULT_ENVIRONMENT)
}

/// Why an event or batch was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EventError {
    /// The batch holds more events than [`limits::MAX_BATCH_EVENTS`].
    #[error("batch has {0} events, the limit is {max}", max = limits::MAX_BATCH_EVENTS)]
    BatchTooLarge(usize),
    /// The event name is empty.
    #[error("event name is empty")]
    EmptyName,
    /// A field exceeds its size limit.
    #[error("{0} is too long")]
    TooLong(&'static str),
    /// No distinct id was given.
    #[error("distinct_id is missing")]
    MissingDistinctId,
    /// Properties nest deeper than [`limits::MAX_DEPTH`].
    #[error("properties nest too deeply")]
    TooDeep,
    /// A `$feedback` with neither a text nor a rating (#718).
    #[error("feedback has no text and no rating")]
    EmptyFeedback,
    /// A `$mood` without a level from 1 to 3 (#1083).
    #[error("mood has no level from 1 to 3")]
    NoMoodLevel,
    /// A `$ai_outcome` without one of the six outcomes (#1101).
    #[error("ai_outcome has no outcome (shown, accepted, edited, rejected, retried or abandoned)")]
    NoOutcome,
    /// An event only OpenLens writes, sent to capture (#1130).
    #[error("{0} is written by OpenLens only")]
    Reserved(&'static str),
}

/// Outcome of normalizing a batch: accepted events plus per-event rejections
/// (index in the batch and reason). One bad event never drops the batch.
#[derive(Debug, Default)]
pub struct Normalized {
    /// Events that passed validation.
    pub events: Vec<Event>,
    /// Rejected events, by index in the incoming batch.
    pub rejected: Vec<(usize, EventError)>,
    /// The name of each person whose `$identify` gave one, by id (D-451). No
    /// event holds it.
    pub names: std::collections::HashMap<String, String>,
}

/// Whether `id` is kept as an event's uuid: [`normalize_batch`] gives a new
/// one to an event whose uuid is not one.
#[must_use]
pub fn is_uuid(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok()
}

/// An event's uuid made from `bytes`, the same for the same ones: what an
/// import gives a line without a uuid, from its content (D-274).
#[must_use]
pub fn uuid_from(bytes: [u8; 16]) -> String {
    uuid::Uuid::from_bytes(bytes).to_string()
}

/// Validate and normalize a batch for `project`, received at `received_at`.
///
/// Returns `Err` only when the batch as a whole is unacceptable.
pub fn normalize_batch(
    project: &str,
    batch: CaptureBatch,
    received_at: DateTime<Utc>,
) -> Result<Normalized, EventError> {
    if batch.batch.len() > limits::MAX_BATCH_EVENTS {
        return Err(EventError::BatchTooLarge(batch.batch.len()));
    }
    let skew = batch
        .sent_at
        .as_deref()
        .and_then(parse_ts)
        .map(|sent| received_at - sent);

    let mut out = Normalized::default();
    for (i, mut raw) in batch.batch.into_iter().enumerate() {
        let name = display_name::take(&mut raw);
        match normalize_event(project, raw, received_at, skew) {
            Ok(ev) => {
                if let Some(name) = name.filter(|_| ev.distinct_id != names::SERVER_ID) {
                    out.names.insert(ev.distinct_id.clone(), name);
                }
                out.events.push(ev);
            }
            Err(e) => out.rejected.push((i, e)),
        }
    }
    Ok(out)
}

fn parse_ts(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

fn normalize_event(
    project: &str,
    raw: RawEvent,
    received_at: DateTime<Utc>,
    skew: Option<Duration>,
) -> Result<Event, EventError> {
    let name = raw.event.trim();
    if name.is_empty() {
        return Err(EventError::EmptyName);
    }
    bounded(name, limits::MAX_EVENT_NAME, "event")?;

    let distinct_id = raw
        .distinct_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(EventError::MissingDistinctId)?;
    bounded(distinct_id, limits::MAX_ID, "distinct_id")?;

    let session_id = clean_opt(raw.session_id.as_deref(), limits::MAX_ID, "session_id")?;

    let uuid = match clean_opt(raw.uuid.as_deref(), limits::MAX_ID, "uuid")? {
        Some(u) if uuid::Uuid::parse_str(&u).is_ok() => u,
        _ => uuid::Uuid::now_v7().to_string(),
    };

    let timestamp = correct_timestamp(raw.timestamp.as_deref(), received_at, skew);

    let mut props = raw.properties.unwrap_or_default();
    for v in props.values() {
        if depth(v, 1) > limits::MAX_DEPTH {
            return Err(EventError::TooDeep);
        }
    }
    // A recorded feedback comes from `feedback.record` only (#1130): no
    // one forges one with the public key.
    if name == names::FEEDBACK_RECORDED {
        return Err(EventError::Reserved(names::FEEDBACK_RECORDED));
    }
    // Revenue is never written with the public key (#1102).
    if name == names::SUBSCRIPTION {
        return Err(EventError::Reserved(names::SUBSCRIPTION));
    }
    // Before `$feature` is promoted: a feedback names its feature as a
    // property, it is no use of it (#718).
    if name == names::FEEDBACK && !feedback::clean(&mut props) {
        return Err(EventError::EmptyFeedback);
    }
    // The same for the mood check's events (#1083, D-177).
    if (name == names::MOOD || name == names::MOOD_SHOWN)
        && !mood::clean(&mut props, name == names::MOOD)
    {
        return Err(EventError::NoMoodLevel);
    }
    // An AI feature's outcome, without any content (#1101, D-221).
    if name == names::AI_OUTCOME && !ai::clean(&mut props) {
        return Err(EventError::NoOutcome);
    }
    // A search keeps its text only when it found nothing (#1104, D-220).
    if name == names::SEARCH {
        search::clean(&mut props);
    }
    // An invitation never keeps the invitee's address (#1103, D-250).
    if invite::is_invite(name) {
        invite::clean(&mut props);
    }
    // The label of a request is a word of the app, not a person (#1239).
    if name == names::REQUEST_STATS {
        route_label::clean(&mut props);
    }
    let url = take_cleaned(&mut props, "$current_url", clean_url)?;
    let path = take_cleaned(&mut props, "$pathname", clean_path)?;
    let feature = take_dim(&mut props, "$feature")?;
    let role = take_dim(&mut props, "$role")?;
    let account = take_dim(&mut props, "$account")?;
    let plan = take_dim(&mut props, "$plan")?;
    let environment = take_dim(&mut props, "$environment")?
        .map_or_else(default_environment, |e| normalize_environment(&e));
    let release = take_dim(&mut props, "$release")?;
    let flags = take_dim(&mut props, "$flags")?;

    // The path of a failed request, as the browser SDK sends it.
    if name == names::REQUEST_FAILED
        && let Some(Value::String(p)) = props.get_mut("$path")
    {
        *p = clean_path(p);
    }
    // Where a link leads: a page, without its query string.
    if name == names::CLICK {
        clean_link(&mut props);
    }
    // What an error quotes may hold a secret (#1161, D-189), and the
    // address of a page with its query string.
    if name == names::ERROR {
        address::cut_in_error(&mut props);
        secrets::mask_properties(&mut props);
    }

    let properties = Value::Object(props).to_string();
    if properties.len() > limits::MAX_PROPERTIES_BYTES {
        return Err(EventError::TooLong("properties"));
    }

    Ok(Event {
        uuid,
        project: project.to_owned(),
        event: name.to_owned(),
        distinct_id: distinct_id.to_owned(),
        session_id,
        timestamp,
        received_at,
        url,
        path,
        feature,
        role,
        account,
        plan,
        environment,
        release,
        flags,
        properties,
    })
}

/// Use the client timestamp shifted by the measured clock skew; fall back to
/// the receive time when it is missing, unparsable or in the future.
fn correct_timestamp(
    ts: Option<&str>,
    received_at: DateTime<Utc>,
    skew: Option<Duration>,
) -> DateTime<Utc> {
    let Some(client) = ts.and_then(parse_ts) else {
        return received_at;
    };
    let corrected = match skew {
        Some(s) => client.checked_add_signed(s).unwrap_or(received_at),
        None => client,
    };
    if corrected > received_at + Duration::seconds(limits::MAX_FUTURE_SKEW_SECS) {
        received_at
    } else {
        corrected
    }
}

fn bounded(s: &str, max: usize, field: &'static str) -> Result<(), EventError> {
    if s.len() > max {
        Err(EventError::TooLong(field))
    } else {
        Ok(())
    }
}

fn clean_opt(
    s: Option<&str>,
    max: usize,
    field: &'static str,
) -> Result<Option<String>, EventError> {
    match s.map(str::trim).filter(|s| !s.is_empty()) {
        Some(v) => bounded(v, max, field).map(|()| Some(v.to_owned())),
        None => Ok(None),
    }
}

/// Query parameters kept in a stored page URL: campaign tags only.
const KEPT_PARAMS: [&str; 2] = ["ref", "gclid"];

/// A page URL as stored: its host first after the scheme, no fragment, and
/// no query parameter except campaign tags (`utm_*`, `ref`, `gclid`). Query
/// strings carry reset tokens, magic links and e-mail addresses, which are
/// never stored (docs/privacy.md).
pub fn clean_url(url: &str) -> String {
    let url = from_host(url.split('#').next().unwrap_or_default());
    let Some((base, query)) = url.split_once('?') else {
        return url.into_owned();
    };
    let kept: Vec<&str> = query
        .split('&')
        .filter(|kv| {
            let key = kv
                .split('=')
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            key.starts_with("utm_") || KEPT_PARAMS.contains(&key.as_str())
        })
        .collect();
    if kept.is_empty() {
        base.to_owned()
    } else {
        format!("{base}?{}", kept.join("&"))
    }
}

/// `url` without what stands between its scheme and its host, or between the
/// two slashes of an address without a scheme and its host.
fn from_host(url: &str) -> Cow<'_, str> {
    if let Some(rest) = url.strip_prefix("//") {
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        return match host.rfind('@') {
            Some(at) => format!("//{}", rest.get(at + 1..).unwrap_or_default()).into(),
            None => url.into(),
        };
    }
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.into();
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    match authority.rfind('@') {
        // An address inside a path (`/go/https://…`) is not this one's.
        Some(at) if !scheme.contains(['/', '?']) => {
            format!("{scheme}://{}", rest.get(at + 1..).unwrap_or_default()).into()
        }
        _ => url.into(),
    }
}

/// `url`, as [`clean_url`] leaves it, with `1` for the value of its click id
/// (`gclid`): it says that an advert led there, not which click.
#[must_use]
pub fn without_click_id(url: &str) -> String {
    let Some((base, query)) = url.split_once('?') else {
        return url.to_owned();
    };
    let noted: Vec<&str> = query
        .split('&')
        .map(|kv| match kv.split_once('=') {
            Some((key, _)) if key.eq_ignore_ascii_case("gclid") => "gclid=1",
            _ => kv,
        })
        .collect();
    format!("{base}?{}", noted.join("&"))
}

/// A page's path as stored: no query string and no fragment, like
/// [`clean_url`].
pub fn clean_path(path: &str) -> String {
    path.split(['?', '#']).next().unwrap_or_default().to_owned()
}

/// The target of a clicked link (`$href`) as stored: like [`clean_path`],
/// and none for a link that leads to no page (`mailto:`, `tel:`), which names
/// a person. The browser SDK does the same since 0.19.1.
fn clean_link(props: &mut Map<String, Value>) {
    let Some(Value::String(href)) = props.get_mut("$href") else {
        return;
    };
    *href = from_host(&clean_path(href.trim())).into_owned();
    let scheme = href
        .split_once(':')
        .map(|(scheme, _)| scheme)
        .filter(|s| !s.contains('/'));
    if href.is_empty()
        || scheme
            .is_some_and(|s| !s.eq_ignore_ascii_case("http") && !s.eq_ignore_ascii_case("https"))
    {
        props.remove("$href");
    }
}

/// Remove a promoted dimension from the properties. Non-string scalars are
/// stringified; objects and arrays are not valid dimensions and stay put.
fn take_dim(
    props: &mut Map<String, Value>,
    key: &'static str,
) -> Result<Option<String>, EventError> {
    take_cleaned(props, key, str::to_owned)
}

/// [`take_dim`] of a dimension stored without a part of what was sent. The
/// length that counts is the one stored.
fn take_cleaned(
    props: &mut Map<String, Value>,
    key: &'static str,
    clean: impl Fn(&str) -> String,
) -> Result<Option<String>, EventError> {
    let value = match props.get(key) {
        Some(Value::String(s)) => clean(s.trim()),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => return Ok(None),
    };
    props.remove(key);
    if value.is_empty() {
        return Ok(None);
    }
    bounded(&value, limits::MAX_DIMENSION, key)?;
    Ok(Some(value))
}

/// Nesting depth, iterative so hostile input cannot overflow the stack.
fn depth(v: &Value, start: usize) -> usize {
    let mut max = start;
    let mut stack = vec![(v, start)];
    while let Some((v, d)) = stack.pop() {
        max = max.max(d);
        if d > limits::MAX_DEPTH {
            return d;
        }
        match v {
            Value::Array(a) => stack.extend(a.iter().map(|x| (x, d + 1))),
            Value::Object(o) => stack.extend(o.values().map(|x| (x, d + 1))),
            _ => {}
        }
    }
    max
}
