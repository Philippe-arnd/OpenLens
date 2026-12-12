//! Server reach (#959, D-157): did the server ever see a request the
//! browser saw fail?
//!
//! The server SDKs send, with their route stats, one **trace filter** per
//! process and 10-minute window (`$trace_filter`): a Bloom filter of the
//! W3C trace ids of the requests the process received in that window.
//! A `$request_failed` carries the trace id of the app's own
//! `traceparent` (`trace_id`). Checked against the filters of the windows
//! around it, each failed request is:
//!
//! - **received** (probably): its trace id is in a filter. A Bloom filter
//!   has false positives, never false negatives, so this one is "probably"
//!   ([`FALSE_POSITIVE_RATE`] per full filter);
//! - **not received**: absent from every filter around it, none of them
//!   saturated, the request on a route the server counts, no process
//!   restart around it and every window closed: it never reached the
//!   server (the network or the device). Counted apart, never a regression
//!   and never a failing-requests alert;
//! - **unknown** otherwise ([`Why`]): never guessed.
//!
//! The algorithm (`ol-bloom-1`) is the same in every SDK: see
//! [`positions`], `sdk/SERVER.md` and `sdk/trace-filter-vector.json`.
//! Trace ids are random: a filter holds nothing personal, and is kept like
//! the route stats it comes with.

use chrono::{DateTime, Duration, Utc};
use openlens_event::{Event, names};
use serde::Serialize;

pub mod read;
mod routes;
#[cfg(test)]
mod tests;

pub use routes::{Template, matches};

/// Name of the algorithm a filter says it uses (`$filter`).
pub const ALGORITHM: &str = "ol-bloom-1";
/// Bits of one filter.
pub const BITS: usize = 1 << 17;
/// Bytes of one filter (16 KiB).
pub const BYTES: usize = BITS / 8;
/// Bit positions per trace id.
pub const HASHES: usize = 7;
/// Trace ids one filter holds at most; past it the SDK marks it
/// saturated and adds no more, so its false-positive rate stays bounded.
pub const CAPACITY: u64 = 10_000;
/// The false-positive rate of one filter holding [`CAPACITY`] ids:
/// `(1 - e^(-k·n/m))^k` with k = 7, n = 10 000, m = 131 072: about 0.21 %.
pub const FALSE_POSITIVE_RATE: f64 = 0.0021;
/// Length of one filter's window, seconds: fixed, whatever the stats
/// window (like runtime health, D-110).
pub const WINDOW_S: i64 = 600;
/// Clock difference allowed between the browser and the server, seconds.
pub const SKEW_S: i64 = 120;
/// How long after the browser gave up the request may still have reached
/// the server (a proxy that held it), seconds. The SDK notes a trace id
/// when the request arrives (`express()`), or when the app reports it
/// (`recordRequest`).
pub const LATE_S: i64 = 60;
/// How long after a window closes its filter is surely stored (the SDK
/// flushes every 5 s), seconds.
pub const SETTLE_S: i64 = 60;
/// Longest time to failure read from `$ms`, ms: a bound, not a measure.
pub const MAX_MS: f64 = 3_600_000.0;
/// Filters kept from one capture batch at most (a process sends one per
/// window): a bound on what one request can store.
pub const MAX_PER_BATCH: usize = 20;
/// Length of a filter's `bits` in base64 (16 384 bytes, padded).
const BASE64_LEN: usize = BYTES.div_ceil(3) * 4;

/// FNV-1a, 32 bits.
#[must_use]
pub fn fnv1a32(bytes: impl IntoIterator<Item = u8>) -> u32 {
    bytes.into_iter().fold(0x811c_9dc5_u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

/// A W3C trace id: 32 lowercase hex digits, not all zero.
#[must_use]
pub fn valid_trace_id(s: &str) -> bool {
    crate::routes::valid_trace_id(s)
}

/// The bit positions of a trace id (`ol-bloom-1`): `a` the top 17 bits
/// of FNV-1a over the id's 32 ASCII bytes, `b` those of FNV-1a over the
/// bytes reversed, made odd; position `i` (0 to 6) is `(a + i·b) mod 2^17`.
/// Every number stays under 2^21, so any language computes it alike.
#[must_use]
pub fn positions(trace: &str) -> [usize; HASHES] {
    let a = (fnv1a32(trace.bytes()) >> 15) as usize;
    let b = ((fnv1a32(trace.bytes().rev()) >> 15) | 1) as usize;
    let mut out = [0; HASHES];
    for (i, p) in out.iter_mut().enumerate() {
        *p = (a + i * b) % BITS;
    }
    out
}

/// Add a trace id to a filter's bytes (bit `p` is bit `p & 7` of byte
/// `p >> 3`).
pub fn add(bits: &mut [u8], trace: &str) {
    for p in positions(trace) {
        if let Some(byte) = bits.get_mut(p >> 3) {
            *byte |= 1 << (p & 7);
        }
    }
}

/// Is every bit of the trace id set in `bits`?
#[must_use]
pub fn contains(bits: &[u8], trace: &str) -> bool {
    positions(trace)
        .iter()
        .all(|p| bits.get(p >> 3).is_some_and(|b| b & (1 << (p & 7)) != 0))
}

/// Standard base64 (with padding), decoded; `None` for anything else.
#[must_use]
pub fn decode_base64(s: &str) -> Option<Vec<u8>> {
    let s = s.as_bytes();
    if !s.len().is_multiple_of(4) {
        return None;
    }
    let val = |c: u8| -> Option<u32> {
        Some(u32::from(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        }))
    };
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let chunks = s.len() / 4;
    for (i, c) in s.as_chunks::<4>().0.iter().enumerate() {
        let pad = c.iter().rev().take_while(|&&x| x == b'=').count();
        if pad > 2 || (pad > 0 && i + 1 != chunks) {
            return None;
        }
        let mut n = 0u32;
        for &x in &c[..4 - pad] {
            n = (n << 6) | val(x)?;
        }
        n <<= 6 * pad as u32;
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&bytes[..3 - pad]);
    }
    Some(out)
}

/// One window's trace filter, read back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filter {
    /// Start of its window.
    pub start: DateTime<Utc>,
    /// The filter's bytes ([`BYTES`]).
    pub bits: Vec<u8>,
    /// More ids arrived than it holds: its absence answers nothing.
    pub saturated: bool,
}

impl Filter {
    /// End of its window.
    #[must_use]
    pub fn end(&self) -> DateTime<Utc> {
        self.start + Duration::seconds(WINDOW_S)
    }

    /// Might the process have received `trace`? False means surely not.
    #[must_use]
    pub fn contains(&self, trace: &str) -> bool {
        contains(&self.bits, trace)
    }

    /// A filter from a `$trace_filter`'s properties stamped `start`; `None`
    /// when anything is off: another algorithm or window, bytes of another
    /// length, a count above the capacity.
    #[must_use]
    pub fn parse(start: DateTime<Utc>, properties: &str) -> Option<Self> {
        if properties.len() > openlens_event::limits::MAX_PROPERTIES_BYTES {
            return None;
        }
        let p: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(properties).ok()?;
        let (bits, _, saturated) = fields(&p)?;
        Some(Self {
            start,
            bits,
            saturated,
        })
    }
}

/// The checked fields of a filter's properties: its bytes, `n` and
/// `saturated`.
fn fields(p: &serde_json::Map<String, serde_json::Value>) -> Option<(Vec<u8>, u64, bool)> {
    if p.get("$filter").and_then(serde_json::Value::as_str) != Some(ALGORITHM)
        || p.get("$window_s").and_then(serde_json::Value::as_i64) != Some(WINDOW_S)
    {
        return None;
    }
    let b64 = p
        .get("bits")
        .and_then(serde_json::Value::as_str)
        .filter(|s| s.len() == BASE64_LEN)?;
    let bits = decode_base64(b64).filter(|b| b.len() == BYTES)?;
    let n = p
        .get("n")
        .and_then(serde_json::Value::as_u64)
        .filter(|n| *n <= CAPACITY)?;
    let saturated = p.get("saturated").and_then(serde_json::Value::as_bool)?;
    Some((bits, n, saturated))
}

/// At ingestion: keep the well-formed `$trace_filter` events of `$server`,
/// [`MAX_PER_BATCH`] at most, with canonical properties only (the
/// algorithm, window, bits, `n` and `saturated`: anything else sent is
/// dropped) and no session, page, user dimension or flags. Returns how
/// many went. Every other event is left alone.
pub fn sanitize(events: &mut Vec<Event>) -> usize {
    if !events.iter().any(|e| e.event == names::TRACE_FILTER) {
        return 0;
    }
    let before = events.len();
    let mut kept = 0usize;
    events.retain_mut(|e| {
        if e.event != names::TRACE_FILTER {
            return true;
        }
        if e.distinct_id != names::SERVER_ID || kept >= MAX_PER_BATCH {
            return false;
        }
        let Some(canonical) = canonical(&e.properties) else {
            return false;
        };
        kept += 1;
        e.properties = canonical;
        e.session_id = None;
        e.url = None;
        e.path = None;
        e.feature = None;
        e.role = None;
        e.account = None;
        e.plan = None;
        e.flags = None;
        true
    });
    before - events.len()
}

/// The canonical properties of a sent filter, or `None` when it is not one.
fn canonical(properties: &str) -> Option<String> {
    if properties.len() > openlens_event::limits::MAX_PROPERTIES_BYTES {
        return None;
    }
    let p: serde_json::Map<String, serde_json::Value> = serde_json::from_str(properties).ok()?;
    let (_, n, saturated) = fields(&p)?;
    let bits = p.get("bits")?.as_str()?;
    Some(
        serde_json::json!({
            "$filter": ALGORITHM,
            "$window_s": WINDOW_S,
            "bits": bits,
            "n": n,
            "saturated": saturated,
        })
        .to_string(),
    )
}

/// Whether the server saw a failed request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    /// Its trace id is in a server's filter (probably: a Bloom filter has
    /// false positives).
    Received,
    /// In no filter around it: it never reached the server (the network
    /// or the device).
    NotReceived,
    /// Not known ([`Why`]).
    Unknown,
}

/// Why a failed request's reach is unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// It carries no trace id (no `traceparent` of the app's own, or a
    /// repeat the SDK counted instead of sending).
    NoTrace,
    /// Its path matches no route the server SDK counts: it may go to a
    /// server without the SDK.
    NotARoute,
    /// No filter covers the time it was sent.
    NoFilter,
    /// A filter around it is saturated.
    Saturated,
    /// A server process started around it: a filter may be lost.
    Restart,
    /// Too recent: a filter around it may not be stored yet.
    TooRecent,
}

/// A failed request to classify.
#[derive(Debug, Clone, Copy)]
pub struct Asked<'a> {
    /// Its trace id, when it carries one.
    pub trace: Option<&'a str>,
    /// When the browser saw it fail.
    pub at: DateTime<Utc>,
    /// How long after it was sent (`$ms`), when known.
    pub ms: Option<f64>,
    /// `GET`, `PUT`…
    pub method: Option<&'a str>,
    /// Its path as the browser SDK sent it (`$path`).
    pub path: Option<&'a str>,
}

impl Asked<'_> {
    /// When it was sent: `at` minus `$ms` (bounded).
    #[must_use]
    pub fn sent(&self) -> DateTime<Utc> {
        let ms = self
            .ms
            .filter(|m| m.is_finite())
            .map_or(0.0, |m| m.clamp(0.0, MAX_MS));
        self.at - Duration::milliseconds(ms as i64)
    }

    /// The span the server may have received it in: from its sending
    /// (less the clock skew) to [`LATE_S`] after it failed.
    #[must_use]
    pub fn span(&self) -> (DateTime<Utc>, DateTime<Utc>) {
        (
            self.sent() - Duration::seconds(SKEW_S),
            self.at + Duration::seconds(LATE_S),
        )
    }
}

/// What the server SDKs sent around the failed requests.
#[derive(Debug, Clone, Default)]
pub struct Evidence {
    /// Trace filters.
    pub filters: Vec<Filter>,
    /// Server process starts (`$runtime_stats` with `process.start`).
    pub starts: Vec<DateTime<Utc>>,
    /// The routes the server SDK counted.
    pub routes: Vec<Template>,
}

/// Whether the server saw `a`, and why not known when it is not, at `now`.
/// Never a guess: "not received" needs every condition of the module.
#[must_use]
pub fn classify(a: &Asked<'_>, ev: &Evidence, now: DateTime<Utc>) -> (Reach, Option<Why>) {
    let Some(trace) = a.trace.filter(|t| valid_trace_id(t)) else {
        return (Reach::Unknown, Some(Why::NoTrace));
    };
    let (from, to) = a.span();
    let around: Vec<&Filter> = ev
        .filters
        .iter()
        .filter(|f| f.start < to && f.end() > from)
        .collect();
    if around.iter().any(|f| f.contains(trace)) {
        return (Reach::Received, None);
    }
    // The last window the span reaches must be closed and stored.
    let last = to.timestamp() - to.timestamp().rem_euclid(WINDOW_S);
    if now.timestamp() < last + WINDOW_S + SETTLE_S {
        return (Reach::Unknown, Some(Why::TooRecent));
    }
    if !ev
        .routes
        .iter()
        .any(|t| matches(t, a.method, a.path.unwrap_or_default()))
    {
        return (Reach::Unknown, Some(Why::NotARoute));
    }
    let sent = a.sent();
    let skew = Duration::seconds(SKEW_S);
    if !around
        .iter()
        .any(|f| f.start - skew <= sent && sent < f.end() + skew)
    {
        return (Reach::Unknown, Some(Why::NoFilter));
    }
    if around.iter().any(|f| f.saturated) {
        return (Reach::Unknown, Some(Why::Saturated));
    }
    if ev.starts.iter().any(|s| (from..=to).contains(s)) {
        return (Reach::Unknown, Some(Why::Restart));
    }
    (Reach::NotReceived, None)
}
