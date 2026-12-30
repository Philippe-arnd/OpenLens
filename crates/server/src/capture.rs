//! `POST /capture`: batched event ingestion.
//!
//! Accepts JSON, optionally gzip-compressed (by `Content-Encoding: gzip` or
//! the gzip magic bytes, since `navigator.sendBeacon` cannot set headers).
//! The project key comes from the `X-OpenLens-Key` header, the `key` query
//! parameter or the body, in that order.

use std::collections::HashMap;
use std::io::Read;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use openlens_event::{CaptureBatch, normalize_batch};
use serde_json::json;

use crate::{AppState, MAX_INFLATED};

pub(crate) mod releases;

pub(crate) fn error(status: StatusCode, msg: &str) -> Response {
    (status, Json(json!({ "error": msg }))).into_response()
}

/// The request body, gunzipped when needed (by header or magic bytes) and
/// bounded by [`MAX_INFLATED`].
pub(crate) fn inflate(headers: &HeaderMap, body: &Bytes) -> Result<Vec<u8>, Box<Response>> {
    inflate_body(gzip_encoded(headers), body).map(std::borrow::Cow::into_owned)
}

/// Whether the request says its body is gzipped.
fn gzip_encoded(headers: &HeaderMap) -> bool {
    headers
        .get("content-encoding")
        .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"gzip"))
}

/// Like [`inflate`], given whether the headers say gzip: a plain body is
/// borrowed, not copied.
fn inflate_body(
    gzip_header: bool,
    body: &Bytes,
) -> Result<std::borrow::Cow<'_, [u8]>, Box<Response>> {
    if !(gzip_header || body.starts_with(&[0x1f, 0x8b])) {
        return Ok(std::borrow::Cow::Borrowed(&body[..]));
    }
    let mut out = Vec::new();
    let mut dec = flate2::read::GzDecoder::new(&body[..]).take(MAX_INFLATED + 1);
    if dec.read_to_end(&mut out).is_err() {
        return Err(Box::new(error(
            StatusCode::BAD_REQUEST,
            "invalid gzip body",
        )));
    }
    if out.len() as u64 > MAX_INFLATED {
        return Err(Box::new(error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "body too large once decompressed",
        )));
    }
    Ok(std::borrow::Cow::Owned(out))
}

/// The project a capture key names, or the error response to send.
pub(crate) async fn project_for_key(
    state: &AppState,
    key: Option<String>,
) -> Result<openlens_meta::Project, Box<Response>> {
    if key.is_none() {
        return Err(missing_key());
    }
    let meta = state.meta.clone();
    match tokio::task::spawn_blocking(move || project_by_key(&meta, key.as_deref())).await {
        Ok(r) => r,
        Err(_) => Err(meta_unavailable()),
    }
}

/// [`project_for_key`], on the calling thread (a metadata read: call it
/// off the async workers).
fn project_by_key(
    meta: &openlens_meta::Meta,
    key: Option<&str>,
) -> Result<openlens_meta::Project, Box<Response>> {
    let Some(key) = key else {
        return Err(missing_key());
    };
    match meta.project_by_key(key) {
        Ok(Some(p)) => Ok(p),
        Ok(None) => Err(Box::new(error(
            StatusCode::UNAUTHORIZED,
            "unknown project key",
        ))),
        Err(_) => Err(meta_unavailable()),
    }
}

fn missing_key() -> Box<Response> {
    Box::new(error(StatusCode::UNAUTHORIZED, "missing project key"))
}

fn meta_unavailable() -> Box<Response> {
    Box::new(error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "metadata store unavailable",
    ))
}

/// Token buckets: `rate` tokens a second, up to `burst`.
#[derive(Default)]
pub(crate) struct Buckets {
    map: HashMap<String, (f64, std::time::Instant)>,
    /// A fixed "now" set by tests: the buckets stop refilling, so the
    /// outcome does not depend on how fast the machine is (#595).
    frozen: Option<std::time::Instant>,
}

/// Keys a [`Buckets`] holds at most (then idle ones go, then the oldest).
const MAX_BUCKETS: usize = 50_000;

impl Buckets {
    /// Keys held now.
    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }

    /// Stop the clock: from now on no bucket refills (tests only).
    pub(crate) fn freeze(&mut self) {
        self.frozen = Some(std::time::Instant::now());
    }

    /// Take `cost` tokens from `key`'s bucket; false when it is empty.
    pub(crate) fn take(&mut self, key: &str, cost: f64, rate: f64, burst: f64) -> bool {
        let now = self.frozen.unwrap_or_else(std::time::Instant::now);
        if self.map.len() > MAX_BUCKETS {
            // Forget idle keys (a full bucket is the same as no entry).
            self.map.retain(|_, (tokens, at)| {
                *tokens + now.duration_since(*at).as_secs_f64() * rate < burst
            });
            // Still too many busy keys (a flood from many addresses): keep
            // the most recently seen, so memory stays bounded (#309).
            if self.map.len() > MAX_BUCKETS {
                let mut seen: Vec<std::time::Instant> =
                    self.map.values().map(|(_, at)| *at).collect();
                seen.sort_unstable();
                let cut = seen[seen.len() - MAX_BUCKETS / 2];
                self.map.retain(|_, (_, at)| *at >= cut);
            }
        }
        let (tokens, at) = self.map.entry(key.to_owned()).or_insert((burst, now));
        *tokens = (*tokens + now.duration_since(*at).as_secs_f64() * rate).min(burst);
        *at = now;
        if *tokens < cost {
            return false;
        }
        *tokens -= cost;
        true
    }
}

/// Requests a second per client address, and events a second per project
/// key, for traffic that comes through a proxy: generous for real apps (a busy browser sends a batch every few
/// seconds), but a runaway client or a hostile script cannot take the node.
/// No setting (D-014). Clients get a 429 and the SDK retries later.
pub(crate) const IP_RATE: f64 = 50.0;
const IP_BURST: f64 = 500.0;
pub(crate) const KEY_RATE: f64 = 20_000.0;
const KEY_BURST: f64 = 200_000.0;

/// The connection's peer address, when the server knows it (always in
/// production; tests that call the router directly have none).
pub(crate) type Peer = Option<axum::Extension<axum::extract::ConnectInfo<std::net::SocketAddr>>>;

/// A proxy we take `X-Forwarded-For` from: loopback, and the networks
/// `OPENLENS_TRUSTED_PROXIES` lists or, without it, the ones this host is
/// attached to (SEC-A, D-125). Not every private address: on a LAN or
/// behind a userland proxy, ordinary clients have one too.
pub(crate) fn trusted_proxy(ip: std::net::IpAddr) -> bool {
    crate::proxies::trusted(ip)
}

/// The address in one entry of `X-Forwarded-For`, or in `X-Real-IP`: some
/// proxies add the port (`203.0.113.9:52100`, `[2001:db8::1]:443`).
fn forwarded_ip(entry: &str) -> Option<std::net::IpAddr> {
    let entry = entry.trim();
    let bare = entry
        .strip_prefix('[')
        .and_then(|e| e.strip_suffix(']'))
        .unwrap_or(entry);
    bare.parse::<std::net::IpAddr>()
        .ok()
        .or_else(|| {
            let with_port: std::net::SocketAddr = entry.parse().ok()?;
            Some(with_port.ip())
        })
        .map(|ip| ip.to_canonical())
}

/// Who to rate-limit: the connection's address, or, behind a trusted
/// proxy, the client it names (the last entry of the last `X-Forwarded-For`
/// line is the one our proxy added, on the client's line or on its own;
/// the others come from the client). A name that is not an address counts
/// as the proxy's own address. `None` for direct local traffic (server SDKs
/// on the host, benchmarks, health checks).
pub(crate) fn client_ip(peer: &Peer, headers: &HeaderMap) -> Option<String> {
    let peer = peer
        .as_ref()
        .map(|axum::Extension(c)| c.0.ip().to_canonical());
    if let Some(ip) = peer
        && !trusted_proxy(ip)
    {
        return Some(ip.to_string());
    }
    let last = |name: &str| {
        headers
            .get_all(name)
            .iter()
            .next_back()
            .map(|v| v.to_str().unwrap_or("not text"))
            .and_then(|v| v.rsplit(',').next())
            .filter(|v| !v.trim().is_empty())
    };
    match (last("x-forwarded-for").or_else(|| last("x-real-ip")), peer) {
        (Some(f), _) => forwarded_ip(f).or(peer).map(|ip| ip.to_string()),
        (None, Some(ip)) if !ip.is_loopback() => Some(ip.to_string()),
        _ => None,
    }
}

/// Take the events of forgotten people out of `events` (#230): `forgotten`
/// says it of a project, a person and the time of an event (microseconds
/// since the Unix epoch, UTC). An error when it cannot say: the batch is
/// refused then, and sent again later, rather than stored.
fn drop_forgotten(
    events: &mut Vec<openlens_event::Event>,
    forgotten: impl Fn(&str, &str, i64) -> Result<bool, openlens_meta::MetaError>,
) -> Result<(), String> {
    let mut failed = None;
    events.retain(|e| {
        match forgotten(&e.project, &e.distinct_id, e.timestamp.timestamp_micros()) {
            Ok(yes) => !yes,
            Err(err) => {
                failed = Some(err.to_string());
                false
            }
        }
    });
    failed.map_or(Ok(()), Err)
}

/// Whether this client sent too many requests (checked before any parsing).
pub(crate) fn ip_limited(state: &AppState, peer: &Peer, headers: &HeaderMap) -> bool {
    let Some(ip) = client_ip(peer, headers) else {
        return false;
    };
    !state
        .caches
        .ip_buckets
        .lock()
        .is_ok_and(|mut b| b.take(&ip, 1.0, IP_RATE, IP_BURST))
}

/// Whether the project key spent its event budget (`events` more).
pub(crate) fn key_limited(state: &AppState, key: &str, events: usize) -> bool {
    !state
        .caches
        .key_buckets
        .lock()
        .is_ok_and(|mut b| b.take(key, events as f64, KEY_RATE, KEY_BURST))
}

/// 429 with a hint for the SDK.
pub(crate) fn too_many() -> Response {
    let mut r = error(
        StatusCode::TOO_MANY_REQUESTS,
        "too many events; retry in a few seconds",
    );
    r.headers_mut().insert(
        axum::http::header::RETRY_AFTER,
        axum::http::HeaderValue::from_static("5"),
    );
    r
}

/// Writes stop below this share of free space on the data volume, so the
/// WAL, compaction and backups still have room. Fixed (D-014); the disk
/// budget never reaches into it (D-088).
const MIN_FREE_SHARE: f64 = openlens_engine::capacity::MIN_FREE_SHARE;

/// Whether `available` of `total` bytes is too little to accept writes.
pub(crate) fn space_low(available: u64, total: u64) -> bool {
    total > 0 && (available as f64) < (total as f64) * MIN_FREE_SHARE
}

/// Free and total bytes of the volume holding `dir`.
#[cfg(unix)]
pub fn disk_space(dir: &std::path::Path) -> Option<(u64, u64)> {
    let s = rustix::fs::statvfs(dir).ok()?;
    Some((
        s.f_bavail.saturating_mul(s.f_frsize),
        s.f_blocks.saturating_mul(s.f_frsize),
    ))
}

/// Free and total bytes of the volume holding `dir` (unknown here).
#[cfg(not(unix))]
pub fn disk_space(_dir: &std::path::Path) -> Option<(u64, u64)> {
    None
}

/// 503 when the data volume is nearly full; logged once a minute at most.
pub(crate) fn disk_full(state: &AppState) -> Option<Response> {
    let (available, total) = (state.disk_space)(&state.data_dir)?;
    if !space_low(available, total) {
        return None;
    }
    if let Ok(mut last) = state.caches.disk_logged.lock()
        && last.is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(60))
    {
        *last = Some(std::time::Instant::now());
        tracing::error!(available, total, "data volume almost full: writes refused");
    }
    let mut r = error(
        StatusCode::SERVICE_UNAVAILABLE,
        "the server is out of disk space; retry later",
    );
    r.headers_mut().insert(
        axum::http::header::RETRY_AFTER,
        axum::http::HeaderValue::from_static("60"),
    );
    Some(r)
}

/// Environment given to events sent by robots.
pub(crate) const BOT_ENVIRONMENT: &str = "bot";

/// A user agent that names itself a crawler, a link previewer, a page
/// renderer or an uptime monitor: a word ending in `bot` (Googlebot,
/// Slackbot, Twitterbot, LinkedInBot, Discordbot, TelegramBot…) or one of
/// a fixed, small list of well-known markers (#950, D-150). Server SDKs,
/// curl and headless browsers used for tests are not, nor is a phone of the
/// brand Cubot.
pub(crate) fn is_bot(ua: &str) -> bool {
    let ua = ua.to_ascii_lowercase();
    ua.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w.ends_with("bot") && w != "cubot")
        || [
            "crawler",
            "spider",
            "slurp",
            "facebookexternalhit",
            "bingpreview",
            "lighthouse",
            "pingdom",
            "uptimerobot",
            "statuscake",
            // Link previewers and page renderers (#950).
            "whatsapp/",
            "embedly",
            "iframely",
            "skypeuripreview",
            "vkshare",
            "google-inspectiontool",
            "google-pagerenderer",
            "googleother",
            "mediapartners-google",
            "feedfetcher",
            "prerender",
            "ia_archiver",
        ]
        .iter()
        .any(|k| ua.contains(k))
}

/// Health checks are not route stats (#726, D-110): drop the
/// `$request_stats` of the fixed health routes and of the project's uptime
/// health path, from `/capture` and `/v1/metrics` alike. The project's
/// settings are read only for a batch that holds route stats.
pub(crate) fn drop_health_checks(
    state: &AppState,
    project: &str,
    events: &mut Vec<openlens_event::Event>,
) {
    use openlens_engine::routes::health;
    if !health::has_route_stats(events) {
        return;
    }
    let settings = openlens_engine::commands::alerts::Settings::load(&state.meta, project);
    health::drop_health_checks(events, Some(&settings.health_path));
}

/// Waiting for the event log and writing to it, together, is said in the log
/// from this long on.
const SLOW_WRITE: std::time::Duration = std::time::Duration::from_millis(500);

/// Write `events` and wait until they are durable (blocking). Written
/// under the lock, waited for outside it, so one fsync serves every
/// request that arrives meanwhile (#333). `/v1/metrics` writes here too.
pub(crate) fn store(state: &AppState, events: &[openlens_event::Event]) -> Result<(), String> {
    let started = std::time::Instant::now();
    let (ticket, durable, waited) = {
        let mut w = state
            .writer
            .lock()
            .map_err(|_| "writer lock poisoned".to_owned())?;
        let waited = started.elapsed();
        let ticket = w.write(events).map_err(|e| e.to_string())?;
        (ticket, w.durable(), waited)
    };
    // The log says a slow sync itself: what comes before it is said here.
    let took = started.elapsed();
    if took >= SLOW_WRITE {
        let ms = |d: std::time::Duration| u64::try_from(d.as_millis()).unwrap_or(u64::MAX);
        let (lock_ms, write_ms) = (ms(waited), ms(took.saturating_sub(waited)));
        tracing::warn!(lock_ms, write_ms, "capture: event log write slow");
    }
    durable.wait(ticket).map_err(|e| e.to_string())?;
    // A release in the events wires the app (#834): noted once per project.
    releases::note_seen(state, events);
    // So does somebody signed in and anonymous (D-295).
    crate::cookieless::note_seen(state, events);
    Ok(())
}

pub(crate) async fn capture(
    State(state): State<AppState>,
    peer: Peer,
    Query(query): Query<HashMap<String, String>>,
    uri: axum::http::Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    use crate::metrics::Metrics;
    let m = state.metrics.clone();
    Metrics::add(&m.capture_requests, 1);
    if ip_limited(&state, &peer, &headers) {
        Metrics::add(&m.rate_limited, 1);
        return too_many();
    }
    if let Some(r) = disk_full(&state) {
        Metrics::add(&m.disk_refused, 1);
        return r;
    }
    // Up to 8 MB to gunzip and parse, the key's project to read and the
    // batch to normalise: one hop off the async threads (#295, #677). Only
    // what it needs from the headers goes along, not a copy of them.
    let gzip = gzip_encoded(&headers);
    let key = headers
        .get("x-openlens-key")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
        .or_else(|| query.get("key").cloned());
    let meta = state.meta.clone();
    let prepared = tokio::task::spawn_blocking(move || {
        let mut batch: CaptureBatch =
            serde_json::from_slice(&inflate_body(gzip, &body)?).map_err(|_| {
                Box::new(error(
                    StatusCode::BAD_REQUEST,
                    "body is not a valid capture batch",
                ))
            })?;
        drop(body);
        let key = key.or_else(|| batch.key.take());
        let project = project_by_key(&meta, key.as_deref())?;
        let normalized = normalize_batch(&project.id, batch, Utc::now())
            .map_err(|e| Box::new(error(StatusCode::PAYLOAD_TOO_LARGE, &e.to_string())))?;
        Ok::<_, Box<Response>>((project, normalized))
    })
    .await;
    let (project, mut normalized) = match prepared {
        Ok(Ok(p)) => p,
        Ok(Err(resp)) => return *resp,
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "capture task failed"),
    };
    // Direct local traffic (server SDKs on the host, benchmarks) has no
    // per-key budget either.
    if client_ip(&peer, &headers).is_some()
        && key_limited(&state, &project.api_key, normalized.events.len())
    {
        tracing::warn!(project = %project.id, "capture rate limited");
        Metrics::add(&m.rate_limited, 1);
        return too_many();
    }
    // Host rules of the project (#410, D-034): an ignored host's events go,
    // an unclassified host is `unknown`, not production.
    crate::environments::apply(&state, &project.id, &mut normalized.events);
    drop_health_checks(&state, &project.id, &mut normalized.events);
    // Trace filters (#959, D-157): only well-formed ones of `$server`,
    // bounded per batch, with nothing but the filter kept.
    openlens_engine::reach::sanitize(&mut normalized.events);
    // Crawlers and monitors posting directly (the SDK already skips them in
    // browsers): kept, but in their own environment, out of every number.
    let ua = headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if is_bot(ua) {
        for ev in &mut normalized.events {
            ev.environment = BOT_ENVIRONMENT.to_owned();
        }
    } else {
        // Browsing agents (#1094, D-233), after the host rules: only what
        // would have been production moves.
        let signed =
            crate::signed_agent::read(&state, &headers, &uri, client_ip(&peer, &headers)).await;
        crate::agent_visitors::mark(&mut normalized.events, signed.as_ref());
    }
    crate::cookieless::resolve(&state, &mut normalized.events, &peer, &headers);
    crate::audience::init(&state.data_dir);
    let env = crate::environments::current(&state, &project.id);
    crate::audience::enrich(&mut normalized.events, &peer, &headers, &env.rules);
    Metrics::add(&m.events_rejected, normalized.rejected.len() as u64);
    let rejected: Vec<_> = normalized
        .rejected
        .iter()
        .map(|(i, e)| json!({ "index": i, "reason": e.to_string() }))
        .collect();

    crate::identity::ensure(&state, &project.id);
    let st = state.clone();
    let pid = project.id.clone();
    let mut events = normalized.events;
    let names = normalized.names;
    let tz = "UTC".to_owned();
    let stored = tokio::task::spawn_blocking(move || -> Result<usize, String> {
        // Forgotten people stay forgotten (#230): a metadata read, so off
        // the async workers (#676).
        drop_forgotten(&mut events, |p, id, at| st.meta.is_forgotten_at(p, id, at))?;
        let accepted = events.len();
        Metrics::add(&m.events_accepted, accepted as u64);
        // Automatic release names from the build fingerprint (#495).
        releases::assign(&st, &pid, &tz, &mut events, Utc::now());
        // People, aliases and person ids (D-009, #450), before the events
        // are durable: one metadata write for the batch, none without an
        // `$identify` (#510).
        let started = std::time::Instant::now();
        let seen = crate::identity::seen_of(&pid, &events, &names);
        crate::identity::record(&st, &pid, &events, &seen)?;
        // The metadata part of a batch should cost well under a
        // millisecond; say when it does not (#510).
        let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        if ms >= 100 {
            tracing::warn!(project = %pid, ms, identifies = seen.len(), "capture: metadata write slow");
        }
        store(&st, &events).map(|()| accepted)
    })
    .await;
    match stored {
        Ok(Ok(accepted)) => {
            let mut resp = (
                StatusCode::OK,
                Json(json!({ "accepted": accepted, "rejected": rejected })),
            )
                .into_response();
            // The route-stats window (#628, D-091), for the server SDKs:
            // they send the key in the header, browsers in the query.
            if headers.contains_key("x-openlens-key") {
                crate::capacity::advertise_window(&state, resp.headers_mut());
            }
            resp
        }
        Ok(Err(err)) => {
            tracing::error!(%err, "cannot store events");
            error(
                StatusCode::SERVICE_UNAVAILABLE,
                "cannot store events right now",
            )
        }
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "storage task failed"),
    }
}

#[cfg(test)]
mod tests {
    use super::is_bot;

    /// IPv4 peers on a dual-stack listener (`::ffff:a.b.c.d`) are judged
    /// as the IPv4 address they are: a mapped loopback proxy is trusted,
    /// and a mapped public client is rate-limited under its own address.
    #[test]
    fn ipv4_mapped_peers_are_judged_as_ipv4() {
        use std::net::{IpAddr, Ipv4Addr, SocketAddr};
        let mapped = |v4: Ipv4Addr| IpAddr::V6(v4.to_ipv6_mapped());
        assert!(super::trusted_proxy(mapped(Ipv4Addr::LOCALHOST)));
        assert!(!super::trusted_proxy(mapped(Ipv4Addr::new(203, 0, 113, 9))));
        let peer = Some(axum::Extension(axum::extract::ConnectInfo(
            SocketAddr::new(mapped(Ipv4Addr::new(203, 0, 113, 9)), 40_000),
        )));
        let mut h = axum::http::HeaderMap::new();
        h.insert("x-forwarded-for", "198.51.100.1".parse().unwrap());
        assert_eq!(
            super::client_ip(&peer, &h).as_deref(),
            Some("203.0.113.9"),
            "a public peer's own address, not the header it sent"
        );
    }

    /// Behind a proxy, the client is the last address the proxy wrote,
    /// without its port, whether the proxy adds to the client's line or
    /// writes its own.
    #[test]
    fn the_client_is_the_last_address_the_proxy_wrote() {
        use std::net::SocketAddr;
        let peer = |a: &str| {
            let a: SocketAddr = a.parse().unwrap();
            Some(axum::Extension(axum::extract::ConnectInfo(a)))
        };
        let client = |lines: &[&str]| {
            let mut h = axum::http::HeaderMap::new();
            for l in lines {
                h.append("x-forwarded-for", l.parse().unwrap());
            }
            super::client_ip(&peer("127.0.0.1:4000"), &h)
        };
        for lines in [
            &["198.51.100.1, 203.0.113.9"][..],
            &["198.51.100.1", "203.0.113.9"],
            &["198.51.100.1", "203.0.113.9:52100"],
        ] {
            assert_eq!(client(lines).as_deref(), Some("203.0.113.9"), "{lines:?}");
        }
        for line in ["2001:db8::1", "[2001:db8::1]", "[2001:db8::1]:443"] {
            assert_eq!(client(&[line]).as_deref(), Some("2001:db8::1"), "{line}");
        }
        // Not an address: the proxy's, so its clients share one budget.
        assert_eq!(client(&["unknown"]).as_deref(), Some("127.0.0.1"));
        assert_eq!(client(&[]), None, "direct local traffic");
    }

    /// When the store cannot say who was forgotten, the batch is refused.
    #[test]
    fn a_batch_is_refused_when_the_forgotten_people_cannot_be_read() {
        let raw = |who: &str| openlens_event::RawEvent {
            event: "note_saved".into(),
            distinct_id: Some(who.into()),
            ..Default::default()
        };
        let batch = openlens_event::CaptureBatch {
            batch: vec![raw("ana"), raw("bo")],
            ..Default::default()
        };
        let mut events = openlens_event::normalize_batch("p", batch, chrono::Utc::now())
            .unwrap()
            .events;
        super::drop_forgotten(&mut events, |_, id, _| Ok(id == "ana")).unwrap();
        assert_eq!(events.len(), 1);
        let down = |_: &str, _: &str, _: i64| Err(openlens_meta::MetaError::Invalid("down"));
        assert!(super::drop_forgotten(&mut events, down).is_err());
    }

    #[test]
    fn writes_stop_when_the_volume_is_nearly_full() {
        assert!(super::space_low(1, 100));
        assert!(!super::space_low(50, 100));
        assert!(!super::space_low(0, 0), "unknown size: keep accepting");
    }

    #[test]
    fn buckets_refill_and_cap() {
        let mut b = super::Buckets::default();
        assert!(b.take("k", 10.0, 1.0, 10.0));
        assert!(!b.take("k", 1.0, 1.0, 10.0), "empty after the burst");
        assert!(b.take("other", 10.0, 1.0, 10.0), "buckets are per key");
        std::thread::sleep(std::time::Duration::from_millis(1100));
        assert!(b.take("k", 1.0, 1.0, 10.0), "refilled at the rate");
    }

    #[test]
    fn buckets_stay_bounded_under_a_flood_of_addresses() {
        let mut b = super::Buckets::default();
        // Every key spends tokens, so none is idle and the first sweep
        // alone would keep them all.
        for i in 0..(super::MAX_BUCKETS + 5_000) {
            b.take(&format!("ip-{i}"), 5.0, 1.0, 10.0);
            assert!(b.len() <= super::MAX_BUCKETS + 1);
        }
    }

    #[test]
    fn robots_are_told_apart_from_people_and_server_sdks() {
        for bot in [
            "Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)",
            "Mozilla/5.0 (compatible; bingbot/2.0)",
            "facebookexternalhit/1.1",
            "Mozilla/5.0 (compatible; AhrefsBot/7.0)",
            "UptimeRobot/2.0",
            "Mozilla/5.0 (Linux; Android 11; moto g power (2022)) AppleWebKit/537.36 Chrome-Lighthouse",
            "Slackbot-LinkExpanding 1.0 (+https://api.slack.com/robots)",
            "WhatsApp/2.23.20.0",
            "Mozilla/5.0 (compatible; Embedly/0.2; +http://support.embed.ly/)",
            "Iframely/1.3.1 (+https://iframely.com/docs/about)",
            "Mozilla/5.0 (Windows NT 6.1; WOW64) SkypeUriPreview Preview/0.5",
            "Mozilla/5.0 (Linux; Android 6.0.1; Nexus 5X Build/MMB29P) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Mobile Safari/537.36 (compatible; Google-InspectionTool/1.0)",
        ] {
            assert!(is_bot(bot), "{bot}");
        }
        for person in [
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_5) AppleWebKit/605.1.15 Version/17.5 Safari/605.1.15",
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) HeadlessChrome/131.0 Safari/537.36",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
            "Mozilla/5.0 (Linux; Android 13; CUBOT X70) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36",
            "openlens-node/0.1.0",
            "python-urllib/3.12",
            "curl/8.5.0",
            "",
        ] {
            assert!(!is_bot(person), "{person}");
        }
    }
}
