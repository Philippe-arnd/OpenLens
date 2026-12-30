//! Error groups: `$error` events grouped by a fingerprint of their
//! normalised message (numbers, ids and quoted values masked) and source
//! file, with the users, roles, releases and places they hit, where they
//! were raised (browser or server, #624) and, for a server group, the
//! browser sessions whose requests raised it.
//!
//! Failed requests (`$request_failed`) are counted beside the groups
//! ([`FailedRequests`]): those the visitor or the OS interrupted (the page
//! was hidden during the request, or it was aborted, #958) apart, never as
//! errors (#971). The others are split by whether the server ever saw
//! them (#959, D-157, [`crate::reach`]): received, never received (the
//! network or the device), or unknown.

use serde::Serialize;

use crate::population::{all_per_day, all_per_day_between};
use crate::{Filters, OCCURRENCES, PagePeriod, Result, Span, int, text};
use openlens_query::QueryEngine;

pub mod context;
pub mod list;

/// One group of errors.
#[derive(Debug, Clone, Serialize)]
pub struct ErrorGroup {
    /// Fingerprint (normalised message @ source file).
    pub fingerprint: String,
    /// One real message of the group.
    pub sample: String,
    /// Occurrences: the rows, plus the repeats the SDK counted instead of
    /// sending (#703, D-107).
    pub count: i64,
    /// Distinct users hit.
    pub users: i64,
    /// Distinct sessions hit.
    pub sessions: i64,
    /// First and last time seen.
    pub first_seen: String,
    /// Last time seen.
    pub last_seen: String,
    /// Most affected roles, releases and places (feature or page), with users.
    pub roles: Vec<(String, i64)>,
    /// Releases.
    pub releases: Vec<(String, i64)>,
    /// Places.
    pub places: Vec<(String, i64)>,
    /// The session of the latest occurrence (links to its replay).
    pub last_session: Option<String>,
    /// User of the latest occurrence (links to their profile).
    pub last_user: Option<String>,
    /// The stack of the latest occurrence, as sent (minified).
    pub stack: Option<String>,
    /// The release of the latest occurrence (to pick its source maps).
    pub last_release: Option<String>,
    /// Raised on a server (`$kind: server`, sent by a server SDK, #593):
    /// the group's origin, browser otherwise.
    pub server: bool,
    /// A server group's browser sessions (#624), latest first, at most
    /// [`LINKED_MAX`]: the session the browser SDK sent with the request
    /// (`x-openlens-session`), or, without one, the session of the failed
    /// request (`$request_failed`) with the same trace id. `replay` is set
    /// by [`mark_replays`].
    pub linked: Vec<LinkedSession>,
}

/// A browser session linked to a server error group (#624).
#[derive(Debug, Clone, Serialize)]
pub struct LinkedSession {
    /// The browser's session id.
    pub session: String,
    /// The user of that session, when known (never `$server`).
    pub user: Option<String>,
    /// The latest linked occurrence (UTC).
    pub last_seen: String,
    /// A recording of that session exists.
    pub replay: bool,
    /// Linked only through requests the visitor interrupted (#971): the
    /// page was hidden or the request aborted, so the visitor may not
    /// have seen the failure.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub interrupted: bool,
}

/// The browser's failed requests of a period (#971): real
/// failures, and those the visitor interrupted, counted apart.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct FailedRequests {
    /// Requests that failed (5xx or no response), not interrupted:
    /// occurrences, repeats included.
    pub failed: i64,
    /// Users who hit them.
    pub failed_users: i64,
    /// Requests the visitor or the OS interrupted: the page was hidden
    /// during the request, or it was aborted. Not errors.
    pub interrupted: i64,
    /// Users whose requests were interrupted.
    pub interrupted_users: i64,
    /// Of `failed`, whether the server saw them (#959, D-157).
    pub reach: ReachSplit,
    /// The latest failed requests with a trace id, newest first, at most
    /// [`crate::reach::read::RECENT_MAX`], each with whether the server
    /// saw it and, when an exemplar has its trace id, the server's side.
    pub recent: Vec<crate::reach::read::Classified>,
}

/// The browser's failed requests by whether the server saw them (#959,
/// D-157). `received + not_received + unknown = failed`.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct ReachSplit {
    /// In a server's trace filter: received (probably: a Bloom filter has
    /// false positives, about 0.2 % per filter).
    pub received: i64,
    /// In no trace filter around them: they never reached the server (the
    /// network or the device). Never a regression or an alert.
    pub not_received: i64,
    /// Users with a request that never reached the server.
    pub not_received_users: i64,
    /// Not known: no trace id (repeats included), no filter for that
    /// time, a saturated filter, a route the server SDK does not count, a
    /// restart, or too recent. Never guessed.
    pub unknown: i64,
    /// More traced requests than [`crate::reach::read::MAX_CLASSIFIED`]:
    /// only the latest were classified, the rest are unknown.
    pub capped: bool,
}

/// Most browser sessions kept per server group.
pub const LINKED_MAX: usize = 5;

/// Which error groups to read (#624): every group, or those raised in the
/// browser or on a server only.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    /// Every group.
    #[default]
    All,
    /// Groups raised in the browser.
    Browser,
    /// Groups raised on a server.
    Server,
}

impl Origin {
    /// From a request value: `browser` or `server`, anything else is every
    /// group (the value is hostile: compared, never stored).
    #[must_use]
    pub fn parse(v: Option<&str>) -> Self {
        match v.map(str::trim) {
            Some("browser") => Self::Browser,
            Some("server") => Self::Server,
            _ => Self::All,
        }
    }

    /// The request value, empty for every group.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "",
            Self::Browser => "browser",
            Self::Server => "server",
        }
    }
}

/// The order of the error groups.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    /// The most users first.
    #[default]
    Users,
    /// The most sessions first.
    Sessions,
}

impl Sort {
    /// The names a request may give.
    pub const NAMES: [&'static str; 2] = ["users", "sessions"];

    /// From a request value; none for any other.
    #[must_use]
    pub fn parse(v: &str) -> Option<Self> {
        match v {
            "users" => Some(Self::Users),
            "sessions" => Some(Self::Sessions),
            _ => None,
        }
    }

    /// The `ORDER BY` of the groups.
    fn sql(self) -> &'static str {
        match self {
            Self::Users => "users DESC, sessions DESC, n DESC, fp",
            Self::Sessions => "sessions DESC, users DESC, n DESC, fp",
        }
    }
}

/// 1 for an error raised on a server (`$kind: server`, #593), else 0.
/// Reads the column `properties`.
pub(crate) const SERVER_ERROR: &str =
    "CASE WHEN strpos(properties, '\"$kind\":\"server\"') > 0 THEN 1 ELSE 0 END";

/// The W3C trace id an event carries (`trace_id`, #601), or NULL. Reads
/// the column `properties`.
pub(crate) const TRACE_ID: &str = "regexp_match(properties, '\"trace_id\":\"([0-9a-f]{32})\"')[1]";

/// A `$request_failed` the visitor or the OS interrupted (#958, #971):
/// the page was hidden during the request, or it was aborted. A condition
/// on the typed column of the `events` view, for `$request_failed` rows.
pub(crate) const INTERRUPTED: &str = "coalesce(request_interrupted, false)";

/// The pseudo user of server events tied to no user (#593): never a user.
pub(crate) const SERVER_ID: &str = openlens_event::names::SERVER_ID;

/// An error's group (#522 shares it): its message with numbers, ids and
/// quoted values masked, `@`, and its source file without query, line and
/// column. The addresses in the message are cut like capture cuts them
/// ([`openlens_event::address::without_queries`]), so an error stored before
/// that rule stays in the group of those after it. Reads the columns `msg`
/// and `source`.
pub(crate) const FINGERPRINT: &str = "concat( \
     regexp_replace(regexp_replace(regexp_replace(coalesce(msg, '(no message)'), \
                    '(?i)(?:([a-z][a-z0-9+.-]*://[^\\s?#\"''<>\\\\]*)[?#]|([^\\s?#\"''<>\\\\]*/[^\\s?#\"''<>\\\\]*)[?#][a-z0-9_.%\\[\\]-]+=[^\\s\"''<>\\\\=)\\]},.;:])[^\\s\"''<>\\\\]*?((?::[0-9]{1,7}:[0-9]{1,7})?[)\\]},.;:]*)([\\s\"''<>\\\\]|$)', '\\1\\2\\3\\4', 'g'), \
                    '0x[0-9a-fA-F]+|[0-9a-fA-F-]{12,}|[0-9]+', 'N', 'g'), \
                    '''[^'']*''|\\\\\"[^\\\\]*\\\\\"', '…', 'g'), \
     ' @ ', coalesce(regexp_replace(regexp_replace(source, '[?#].*$', ''), ':[0-9]+:[0-9]+$', ''), '?'))";

/// The browser sessions of server errors (#624), per group `fp`: the
/// session each was sent with, else the session of the failed request
/// (`$request_failed`, read from `src` where `w` holds) with its trace id.
/// `base` defines `g` with the columns `fp`, `session_id`, `uid`,
/// `timestamp`, `trace` and `srv`. Rows `fp`, `sid`, `uid`, `seen` and
/// `intr` (1 when every request linking them was interrupted by the
/// visitor, #971): the latest [`LINKED_MAX`] sessions of each group, 1000
/// rows at most. Both branches of `l` keep `intr` nullable, with the
/// `coalesce` applied after the union: DataFusion rejects a union whose
/// branches differ in nullability.
pub(crate) fn linked_sql(base: &str, src: &str, w: &str) -> String {
    format!(
        "{base}, s AS (SELECT fp, session_id, uid, timestamp, trace FROM g WHERE srv = 1), \
         b AS (SELECT session_id, nullif(distinct_id, '{SERVER_ID}') AS uid, timestamp, {TRACE_ID} AS trace, \
               request_interrupted AS intr \
               FROM {src} WHERE {w} AND event = '$request_failed' AND session_id IS NOT NULL), \
         l AS (SELECT fp, session_id, uid, timestamp, CAST(NULL AS BOOLEAN) AS intr FROM s WHERE session_id IS NOT NULL \
               UNION ALL SELECT s.fp, b.session_id, b.uid, b.timestamp, b.intr FROM s JOIN b ON s.trace = b.trace \
               WHERE s.session_id IS NULL AND b.trace IS NOT NULL), \
         p AS (SELECT fp, session_id AS sid, max(uid) AS uid, CAST(max(timestamp) AS VARCHAR) AS seen, \
               min(CASE WHEN coalesce(intr, false) THEN 1 ELSE 0 END) AS intr \
               FROM l WHERE session_id <> '' GROUP BY fp, session_id) \
         SELECT fp, sid, uid, seen, intr FROM \
         (SELECT *, row_number() OVER (PARTITION BY fp ORDER BY seen DESC, sid) AS rk FROM p) r \
         WHERE rk <= {LINKED_MAX} ORDER BY rk, seen DESC LIMIT 1000"
    )
}

/// The days read when the filters name no period: for what keeps the window
/// it was given (Ask, tickets, findings).
const FIXED_DAYS: i64 = 30;

/// The errors of one period: what the Errors page and its API read.
#[derive(Debug)]
pub struct ErrorsReport {
    /// The period, as the board's for the same filters (D-373).
    pub period: PagePeriod,
    /// The top 20 groups, most users first.
    pub groups: Vec<ErrorGroup>,
    /// The browser's failed requests. A failed read leaves the groups.
    pub failed: Result<FailedRequests>,
}

/// The error groups of `origin` and the browser's failed requests, over the
/// period of `f`: the last 28 whole days when a page or a command was asked
/// for no other.
///
/// # Errors
/// A period the board refuses, or groups that cannot be read.
pub async fn errors_report(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    origin: Origin,
) -> Result<ErrorsReport> {
    let period = f.period(q, project, FIXED_DAYS).await?;
    let (groups, failed) = futures::join!(
        groups_in(q, project, src, f, &period, (origin, Sort::Users)),
        failed_in(q, project, src, f, &period)
    );
    Ok(ErrorsReport {
        groups: groups?,
        failed,
        period,
    })
}

/// The top 20 error groups of the period of `f`, most users first.
pub async fn error_groups(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
) -> Result<Vec<ErrorGroup>> {
    error_groups_of(q, project, src, f, Origin::All).await
}

/// [`error_groups`] raised in the browser or on a server only (#624).
/// Users are people: the `$server` pseudo user is none (#593 D).
pub async fn error_groups_of(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    origin: Origin,
) -> Result<Vec<ErrorGroup>> {
    let period = f.period(q, project, FIXED_DAYS).await?;
    groups_in(q, project, src, f, &period, (origin, Sort::Users)).await
}

/// The `$error` events of `src` where `w` holds: `e`, then `g` with the
/// group `fp` of each.
fn events_sql(src: &str, w: &str) -> String {
    format!(
        "WITH e AS (SELECT nullif(distinct_id, '{SERVER_ID}') AS uid, \
           on_day(nullif(distinct_id, '{SERVER_ID}'), timestamp) AS who, session_id, timestamp, role, release, \
           coalesce(feature, path) AS place, error_message AS msg, error_source AS source, error_stack AS stack, \
           {SERVER_ERROR} AS srv, {TRACE_ID} AS trace, {OCCURRENCES} AS occ \
           FROM {src} WHERE {w} AND event = '$error'), \
         g AS (SELECT *, {FINGERPRINT} AS fp FROM e)"
    )
}

/// The condition that keeps the groups of `origin`, over rows of a group.
fn having(origin: Origin) -> &'static str {
    match origin {
        Origin::All => "",
        Origin::Browser => " HAVING max(srv) = 0",
        Origin::Server => " HAVING max(srv) = 1",
    }
}

/// The top 20 groups of the errors of `src` over `period`, raised in one
/// place or all, in an order.
async fn groups_in(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    period: &PagePeriod,
    (origin, sort): (Origin, Sort),
) -> Result<Vec<ErrorGroup>> {
    let q = &q.with_params(&f.params()?);
    let w = period.clause(f)?;
    let (base, having, order) = (events_sql(src, &w), having(origin), sort.sql());
    // With anonymous users, the average of the days the error came (D-322).
    let people = |first: &str, last: &str| all_per_day_between("count(DISTINCT who)", first, last);
    let users = people("min(timestamp)", "max(timestamp)");
    let groups_sql = format!(
        "{base} SELECT fp, min(msg) AS sample, sum(occ) AS n, {users} AS users, \
         count(DISTINCT session_id) AS sessions, CAST(min(timestamp) AS VARCHAR) AS first_seen, \
         CAST(max(timestamp) AS VARCHAR) AS last_seen, \
         last_value(session_id ORDER BY timestamp) AS last_session, \
         last_value(uid ORDER BY timestamp) AS last_user, max(srv) AS server, \
         last_value(stack ORDER BY timestamp) AS stack, last_value(release ORDER BY timestamp) AS last_release \
         FROM g GROUP BY fp{having} ORDER BY {order} LIMIT 20"
    );
    // The three roles, releases and places with the most users of each of
    // those groups, ranked in SQL: a page with ids in its address makes
    // more places than a query returns rows.
    let dims_sql = format!(
        "{base}, t AS (SELECT fp, {users} AS users, count(DISTINCT session_id) AS sessions, sum(occ) AS n, \
           min(timestamp) AS first, max(timestamp) AS last \
           FROM g GROUP BY fp{having} ORDER BY {order} LIMIT 20), \
         d AS (SELECT g.fp AS fp, x.dim AS dim, CASE WHEN x.dim = 'role' THEN coalesce(g.role, 'not identified') \
           WHEN x.dim = 'release' THEN coalesce(g.release, 'untagged') ELSE coalesce(g.place, '?') END AS v, \
           g.who AS who, t.first AS first, t.last AS last \
           FROM g JOIN t ON g.fp = t.fp CROSS JOIN (VALUES ('role'), ('release'), ('place')) AS x(dim)), \
         c AS (SELECT fp, dim, v, {of_group} AS users FROM d GROUP BY fp, dim, v) \
         SELECT fp, dim, v, users FROM \
         (SELECT *, row_number() OVER (PARTITION BY fp, dim ORDER BY users DESC, v) AS rk FROM c) r \
         WHERE rk <= 3 ORDER BY fp, dim, rk",
        of_group = people("max(first)", "max(last)"),
    );
    // A server error's browser sessions: the one it was sent with, else
    // the session of the failed request with its trace id. Bounded: the
    // latest LINKED_MAX per group.
    let linked_sql = linked_sql(&base, src, &w);
    let (groups, dims, linked) = futures::join!(
        q.sql(project, &groups_sql),
        q.sql(project, &dims_sql),
        q.sql(project, &linked_sql)
    );
    let dims = dims?.rows;
    let linked = linked?.rows;
    let sessions_of = |fp: &str| -> Vec<LinkedSession> {
        linked
            .iter()
            .filter(|r| text(r, "fp").as_deref() == Some(fp))
            .filter_map(|r| {
                Some(LinkedSession {
                    session: text(r, "sid")?,
                    user: text(r, "uid"),
                    last_seen: text(r, "seen").unwrap_or_default(),
                    replay: false,
                    interrupted: int(r, "intr") > 0,
                })
            })
            .take(LINKED_MAX)
            .collect()
    };
    let top = |fp: &str, dim: &str| -> Vec<(String, i64)> {
        dims.iter()
            .filter(|r| {
                text(r, "fp").as_deref() == Some(fp) && text(r, "dim").as_deref() == Some(dim)
            })
            .map(|r| (text(r, "v").unwrap_or_default(), int(r, "users")))
            .collect()
    };
    Ok(groups?
        .rows
        .iter()
        .map(|r| {
            let fp = text(r, "fp").unwrap_or_default();
            ErrorGroup {
                roles: top(&fp, "role"),
                releases: top(&fp, "release"),
                places: top(&fp, "place"),
                sample: text(r, "sample").unwrap_or_else(|| "(no message)".into()),
                count: int(r, "n"),
                users: int(r, "users"),
                sessions: int(r, "sessions"),
                first_seen: text(r, "first_seen").unwrap_or_default(),
                last_seen: text(r, "last_seen").unwrap_or_default(),
                last_session: text(r, "last_session"),
                last_user: text(r, "last_user"),
                // The stack is a JSON string body: undo its escapes.
                stack: text(r, "stack")
                    .and_then(|s| serde_json::from_str(&format!("\"{s}\"")).ok()),
                last_release: text(r, "last_release"),
                server: int(r, "server") > 0,
                linked: sessions_of(&fp),
                fingerprint: fp,
            }
        })
        .collect())
}

/// The browser's failed requests of the period of `f` over `src`, the
/// interrupted ones apart (#971). Users are people: the `$server` pseudo
/// user is none.
pub async fn failed_requests(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
) -> Result<FailedRequests> {
    let period = f.period(q, project, FIXED_DAYS).await?;
    failed_in(q, project, src, f, &period).await
}

async fn failed_in(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    period: &PagePeriod,
) -> Result<FailedRequests> {
    let q = &q.with_params(&f.params()?);
    let (w, span) = (period.clause(f)?, period.span());
    let sql = format!(
        "SELECT sum(CASE WHEN NOT i THEN occ ELSE 0 END) AS failed, \
                {failed} AS failed_users, \
                sum(CASE WHEN i THEN occ ELSE 0 END) AS interrupted, \
                {interrupted} AS interrupted_users \
         FROM (SELECT on_day(nullif(distinct_id, '{SERVER_ID}'), timestamp) AS uid, {INTERRUPTED} AS i, {OCCURRENCES} AS occ \
               FROM {src} WHERE {w} AND event = '$request_failed') x",
        failed = all_per_day("count(DISTINCT CASE WHEN NOT i THEN uid END)", span),
        interrupted = all_per_day("count(DISTINCT CASE WHEN i THEN uid END)", span),
    );
    let (rows, traced) = futures::join!(
        q.sql(project, &sql),
        crate::reach::read::traced(q, project, src, &w, crate::reach::read::MAX_CLASSIFIED)
    );
    let rows = rows?.rows;
    let mut out = rows
        .first()
        .map_or_else(FailedRequests::default, |r| FailedRequests {
            failed: int(r, "failed"),
            failed_users: int(r, "failed_users"),
            interrupted: int(r, "interrupted"),
            interrupted_users: int(r, "interrupted_users"),
            ..FailedRequests::default()
        });
    // Whether the server saw them (#959): a failed read of the server's
    // side leaves them unknown, never the page without its numbers.
    let traced = traced.unwrap_or_default();
    let (split, recent) = reach_of(q, project, &traced, out.failed, span).await;
    out.reach = split;
    out.recent = recent;
    Ok(out)
}

/// The reach split of `failed` requests whose traced ones are `traced`
/// (newest first) over `span`, and the latest classified; on the parameters of `q`
/// (`$env`). Unknown when the server's side cannot be read.
async fn reach_of(
    q: &QueryEngine,
    project: &str,
    traced: &[crate::reach::read::Failed],
    failed: i64,
    span: Span,
) -> (ReachSplit, Vec<crate::reach::read::Classified>) {
    use crate::reach::{Reach, read};
    let mut split = ReachSplit {
        unknown: failed,
        capped: traced.len() >= read::MAX_CLASSIFIED,
        ..ReachSplit::default()
    };
    if traced.is_empty() {
        return (split, Vec::new());
    }
    let asked: Vec<crate::reach::Asked<'_>> = traced.iter().map(read::Failed::asked).collect();
    let Ok(ev) = read::evidence(q, project, "$env", &asked).await else {
        return (split, Vec::new());
    };
    let verdicts = read::classify_all(traced, &ev, chrono::Utc::now());
    let mut users = std::collections::HashSet::new();
    for (f, (reach, _)) in traced.iter().zip(&verdicts) {
        match reach {
            Reach::Received => split.received += 1,
            Reach::NotReceived => {
                split.not_received += 1;
                if let Some(u) = &f.uid {
                    users.insert(u.as_str());
                }
            }
            Reach::Unknown => {}
        }
    }
    // Beside the users of the failed requests: counted as they are.
    let daily = q.daily(project).await.unwrap_or_default();
    split.not_received_users = span.mean(daily.of_all(), users.len() as i64);
    split.unknown = (failed - split.received - split.not_received).max(0);
    let recent = read::recent(q, project, "$env", traced, &verdicts)
        .await
        .unwrap_or_default();
    (split, recent)
}

/// Mark the linked sessions that have a recording (#624): a file check
/// each, at most 20 × [`LINKED_MAX`]. Blocking: run it off the async
/// threads.
pub fn mark_replays(root: &std::path::Path, project: &str, groups: &mut [ErrorGroup]) {
    for s in groups.iter_mut().flat_map(|g| g.linked.iter_mut()) {
        s.replay = openlens_replay::exists(root, project, &s.session);
    }
}
