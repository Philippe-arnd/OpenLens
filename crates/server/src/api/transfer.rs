//! Import and export of events. Moved out of api.rs as is (#307).

use std::collections::HashMap;

use axum::body::{Body, Bytes};
use chrono::{DateTime, NaiveDate, Utc};
use openlens_event::{CaptureBatch, RawEvent};
use serde_json::Map;

use super::*;

/// `POST /api/projects/{id}/import`: backfill from the app's own data.
///
/// Body: JSONL. A line with `"type": "person"` is a user
/// (`id`, `role`, `account`, `plan`, `display_name`, `created_at`,
/// `last_seen_at`): it
/// updates the person and adds `$identify` at `created_at` and `$seen` at
/// `last_seen_at`. A valid `created_at` (RFC 3339, from 1990 to now) is
/// also the person's signup date (#707, D-111), carried by the
/// `$identify` as `$created_at`. Any other line is an event (`event`, `distinct_id`,
/// `timestamp`, `properties`, and its own `uuid` if it has one), e.g. a past
/// success event; a row of an export is one too. Every imported event carries
/// `$backfill: true`. A line about a forgotten person is refused; about
/// someone who withdrew, one that tells of a time before it (D-301). So is one
/// whose time cannot be read or is in the future, or an event without one
/// (D-282, D-309): it would be stored as something that happened now. So is a
/// user whose id is of one day (D-322): nobody is kept under it.
///
/// Sending a line again is safe (D-274): an event without a `uuid` gets one
/// made from its content, so it is stored once however the file was cut.
/// Lines of one request that are the same are as many events; `repeat` says
/// how many times a line came in the requests before. A chunk whose SHA-256
/// was already imported is refused with 409, also when 0.19.0 imported it,
/// without the `repeat` of its lines. A chunk that gave no event and
/// no person is not kept as imported (#1187). The days of
/// its events are read from them until they are rolled up again (#1215,
/// D-272).
pub(super) async fn import(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
    body: String,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    let p = match known_project(&state, &project).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    if let Some(r) = crate::capture::disk_full(&state) {
        return r;
    }
    if given(&body).count() > IMPORT_MAX_LINES {
        return err(
            StatusCode::PAYLOAD_TOO_LARGE,
            "at most 20,000 lines per request: split the file (the CLI does)",
        );
    }
    crate::identity::ensure(&state, &p.id);
    // One blocking step: a client that leaves does not stop it halfway.
    let done = tokio::task::spawn_blocking(move || take(&state, &p.id, &body)).await;
    match done {
        Ok(Ok(Some(report))) => Json(report).into_response(),
        Ok(Ok(None)) => err(StatusCode::CONFLICT, "this chunk was already imported"),
        Ok(Err(e)) => err(StatusCode::SERVICE_UNAVAILABLE, &e),
        Err(_) => err(StatusCode::INTERNAL_SERVER_ERROR, "import task failed"),
    }
}

/// The lines of an import, blank ones left out.
fn given(body: &str) -> impl Iterator<Item = &str> {
    body.lines().filter(|l| !l.trim().is_empty())
}

/// A user line of an import.
struct Person {
    id: String,
    role: Option<String>,
    account: Option<String>,
    plan: Option<String>,
    name: Option<String>,
    signed_up: Option<DateTime<Utc>>,
    /// When the line says the person was there, oldest first: created, then
    /// last seen; now when it says neither.
    seen: Vec<DateTime<Utc>>,
}

/// What the lines of an import give.
#[derive(Default)]
struct Lines {
    raws: Vec<RawEvent>,
    persons: Vec<Person>,
    rejected: Vec<Value>,
}

/// The uuid of an imported event that has none, made from what it is and the
/// project it goes to.
fn import_id(project: &str, what: &Value) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(json!([project, what]).to_string());
    openlens_event::uuid_from(digest.first_chunk::<16>().copied().unwrap_or_default())
}

/// Whether an imported line's time can be read, as the events are.
fn readable(time: &str) -> bool {
    DateTime::parse_from_rfc3339(time).is_ok()
}

/// Whether an imported line's time is in the future, by more than a clock
/// may be wrong: such an event would be stored at the time of the import.
fn ahead(time: &str, now: DateTime<Utc>) -> bool {
    let latest = now + chrono::Duration::seconds(openlens_event::limits::MAX_FUTURE_SKEW_SECS);
    DateTime::parse_from_rfc3339(time).is_ok_and(|t| t > latest)
}

/// The properties of a row of an export: JSON text there, and those that
/// have a column of their own left out of it.
fn exported(properties: &str, row: &Map<String, Value>) -> Map<String, Value> {
    let Ok(Value::Object(mut props)) = serde_json::from_str::<Value>(properties) else {
        return Map::new();
    };
    for (column, name) in [
        ("url", "$current_url"),
        ("path", "$pathname"),
        ("feature", "$feature"),
        ("role", "$role"),
        ("account", "$account"),
        ("plan", "$plan"),
        ("environment", "$environment"),
        ("release", "$release"),
        ("flags", "$flags"),
    ] {
        if let Some(v) = row.get(column).filter(|v| v.is_string()) {
            props.insert(name.into(), v.clone());
        }
    }
    props
}

/// The earliest time an imported line tells about, among its `dates`; `now`
/// when it has none that can be read.
fn earliest(line: &Map<String, Value>, dates: &[&str], now: DateTime<Utc>) -> DateTime<Utc> {
    dates
        .iter()
        .filter_map(|k| DateTime::parse_from_rfc3339(line.get(*k)?.as_str()?).ok())
        .map(|t| t.with_timezone(&Utc))
        .min()
        .unwrap_or(now)
}

/// Read the lines of an import into `project`. `forgotten` says whether what
/// someone did at a time is erased: an error when it cannot.
fn read_lines(
    project: &str,
    body: &str,
    now: DateTime<Utc>,
    forgotten: impl Fn(&str, DateTime<Utc>) -> Result<bool, String>,
) -> Result<Lines, String> {
    let mut out = Lines::default();
    // How many times each line without a uuid came: twice is two events.
    let mut times: HashMap<String, u64> = HashMap::new();
    for (i, line) in given(body).enumerate() {
        let mut refuse = |why: &str| {
            out.rejected.push(json!({ "line": i + 1, "reason": why }));
        };
        let Ok(Value::Object(mut o)) = serde_json::from_str::<Value>(line) else {
            refuse("not a JSON object");
            continue;
        };
        let text = |o: &Map<String, Value>, k: &str| match o.get(k) {
            Some(Value::String(s)) => Some(s.clone()),
            Some(Value::Number(n)) => Some(n.to_string()),
            _ => None,
        };
        let person = o.get("type").and_then(Value::as_str) == Some("person");
        let who = text(&o, if person { "id" } else { "distinct_id" })
            .map(|id| id.trim().to_owned())
            .filter(|id| !id.is_empty());
        let dates: &[&str] = if person {
            &["created_at", "last_seen_at"]
        } else {
            &["timestamp"]
        };
        if let Some(id) = &who
            && forgotten(id, earliest(&o, dates, now))?
        {
            refuse("this person was erased: nothing about them is recorded");
            continue;
        }
        if person {
            let Some(id) = who else {
                refuse("person needs an id");
                continue;
            };
            if openlens_event::daily_id::is_daily(&id) {
                refuse("this id is of one day, for someone measured anonymously: it is no person");
                continue;
            }
            let date = |k: &str| text(&o, k).filter(|d| !d.trim().is_empty());
            let (created, last_seen) = (date("created_at"), date("last_seen_at"));
            if [&created, &last_seen]
                .into_iter()
                .flatten()
                .any(|d| !readable(d))
            {
                refuse(
                    "created_at and last_seen_at are RFC 3339, such as 2026-10-02T09:00:00Z, or left out",
                );
                continue;
            }
            if [&created, &last_seen]
                .into_iter()
                .flatten()
                .any(|d| ahead(d, now))
            {
                refuse("created_at or last_seen_at is in the future");
                continue;
            }
            let mut props = Map::new();
            props.insert("$backfill".into(), Value::Bool(true));
            for k in ["role", "account", "plan"] {
                if let Some(v) = text(&o, k) {
                    props.insert(format!("${k}"), Value::String(v));
                }
            }
            let signed_up = created
                .as_deref()
                .and_then(|c| openlens_event::signup_date(c, now));
            if let (Some(c), Some(_)) = (&created, signed_up) {
                props.insert(
                    openlens_event::names::CREATED_AT.into(),
                    Value::String(c.clone()),
                );
            }
            let mut seen = Vec::new();
            for (event, at) in [("$identify", created), ("$seen", last_seen)] {
                let Some(ts) = at else { continue };
                if let Ok(t) = DateTime::parse_from_rfc3339(&ts) {
                    seen.push(t.with_timezone(&Utc).min(now));
                }
                // Not the role nor the plan: exported again after they
                // changed, the line is still the same visit.
                let uuid = import_id(project, &json!(["person", event, id, ts]));
                out.raws.push(RawEvent {
                    event: event.into(),
                    distinct_id: Some(id.clone()),
                    timestamp: Some(ts),
                    uuid: Some(uuid),
                    properties: Some(props.clone()),
                    ..RawEvent::default()
                });
            }
            seen.sort();
            if seen.is_empty() {
                seen.push(now);
            }
            out.persons.push(Person {
                role: text(&o, "role"),
                account: text(&o, "account"),
                plan: text(&o, "plan"),
                name: text(&o, "display_name")
                    .and_then(|n| openlens_event::display_name::clean(&n)),
                signed_up,
                seen,
                id,
            });
        } else {
            let Some(timestamp) = text(&o, "timestamp").filter(|t| readable(t)) else {
                refuse(
                    "no timestamp that can be read: give RFC 3339, such as 2026-10-02T09:00:00Z",
                );
                continue;
            };
            if ahead(&timestamp, now) {
                refuse("timestamp is in the future");
                continue;
            }
            let before = o.remove("repeat").and_then(|n| n.as_u64()).unwrap_or(0);
            let own = text(&o, "uuid").filter(|u| openlens_event::is_uuid(u.trim()));
            let uuid = own.unwrap_or_else(|| {
                let line = import_id(project, &json!(["event", o]));
                let n = times.entry(line.clone()).or_default();
                let nth = before.saturating_add(*n);
                *n += 1;
                import_id(project, &json!(["nth", line, nth]))
            });
            let mut props = match o.remove("properties") {
                Some(Value::Object(m)) => m,
                Some(Value::String(s)) => exported(&s, &o),
                _ => Map::new(),
            };
            // `openlens-cli import --format` gives an event without a page
            // the home page and an empty address: it was on no page.
            if props.get("$pathname").is_some_and(|p| p == "/")
                && props
                    .get("$current_url")
                    .and_then(Value::as_str)
                    .is_some_and(|u| u.trim().is_empty())
            {
                props.remove("$pathname");
            }
            props.insert("$backfill".into(), Value::Bool(true));
            out.raws.push(RawEvent {
                event: text(&o, "event").unwrap_or_default(),
                distinct_id: who,
                timestamp: Some(timestamp),
                session_id: text(&o, "session_id"),
                uuid: Some(uuid),
                properties: Some(props),
            });
        }
    }
    Ok(out)
}

/// `body` as 0.19.0 had it: without the `repeat` that `openlens-cli import`
/// now puts first in a line. `None` when it has none.
fn without_repeats(body: &str) -> Option<String> {
    let mut found = false;
    let mut out = String::with_capacity(body.len());
    for line in body.split_inclusive('\n') {
        let plain = line
            .split_once("{\"repeat\":")
            .filter(|(start, _)| start.trim().is_empty())
            .and_then(|(start, rest)| rest.split_once(',').map(|(n, fields)| (start, n, fields)))
            .filter(|(_, n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if let Some((start, _, fields)) = plain {
            found = true;
            out.push_str(start);
            out.push('{');
            out.push_str(fields);
        } else {
            out.push_str(line);
        }
    }
    found.then_some(out)
}

/// The hash of a chunk's text.
fn chunk_sha(body: &str) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(body.as_bytes()))
}

/// Recorded next to the hash of a chunk since `repeat` tells its lines apart
/// from the same ones of another chunk: 0.19.0 did not.
fn told_apart(sha: &str) -> String {
    format!("{sha}:repeat")
}

/// Import a chunk (blocking): what it gave, or `None` when it was already
/// imported. It is recorded as imported last, once its events are in the
/// files: whatever stops this before, the same chunk is taken again, and
/// the ids of its events keep them from being stored twice.
fn take(st: &AppState, project: &str, body: &str) -> Result<Option<Value>, String> {
    let was_imported = |sha: &str| {
        st.meta
            .was_imported(project, sha)
            .map_err(|e| e.to_string())
    };
    let sha = chunk_sha(body);
    if was_imported(&sha)? {
        return Ok(None);
    }
    // The events 0.19.0 took have ids of their own: only this keeps them
    // from being stored again.
    if let Some(plain) = without_repeats(body).map(|b| chunk_sha(&b))
        && was_imported(&plain)?
        && !was_imported(&told_apart(&plain))?
    {
        return Ok(None);
    }
    let now = Utc::now();
    let Lines {
        raws,
        persons,
        mut rejected,
    } = read_lines(project, body, now, |id, at| {
        st.meta
            .is_forgotten_at(project, id, at.timestamp_micros())
            .map_err(|e| e.to_string())
    })?;
    let mut events = Vec::with_capacity(raws.len());
    for chunk in raws.chunks(openlens_event::limits::MAX_BATCH_EVENTS) {
        let batch = CaptureBatch {
            batch: chunk.to_vec(),
            ..CaptureBatch::default()
        };
        if let Ok(n) = openlens_event::normalize_batch(project, batch, now) {
            for (i, e) in n.rejected {
                rejected.push(json!({ "event_index": i, "reason": e.to_string() }));
            }
            events.extend(n.events);
        }
    }
    crate::cookieless::clean_imported(&mut events);
    let report = json!({
        "accepted_events": events.len(), "persons": persons.len(), "rejected": rejected,
    });
    // Nothing was taken: sent again, it must not read as imported.
    if events.is_empty() && persons.is_empty() {
        return Ok(Some(report));
    }
    // The imported people and the identity of the events: one write (#510).
    let seen: Vec<openlens_meta::Seen<'_>> = persons
        .iter()
        .flat_map(|p| {
            p.seen.iter().map(move |at| openlens_meta::Seen {
                distinct_id: &p.id,
                role: p.role.as_deref(),
                account: p.account.as_deref(),
                plan: p.plan.as_deref(),
                name: p.name.as_deref(),
                at: *at,
                signed_up: p.signed_up,
            })
        })
        .collect();
    crate::identity::record(st, project, &events, &seen)?;
    crate::imports::store(st, project, &events)??;
    let rows = i64::try_from(given(body).count()).unwrap_or(i64::MAX);
    // The mark first: the hash alone would read as a chunk of 0.19.0.
    for key in [told_apart(&sha), sha] {
        st.meta
            .record_import(project, &key, rows)
            .map_err(|e| e.to_string())?;
    }
    Ok(Some(report))
}

#[derive(Deserialize)]
pub(super) struct ExportQuery {
    date: String,
}

/// Most rows one export request returns (one day of one project).
pub(super) const EXPORT_MAX_ROWS: usize = 500_000;

/// About how many bytes of an export are written at a time.
const EXPORT_PART: usize = 64 * 1024;

/// How long an export waits for the one before it. A protection (rule 17):
/// past it the client is told to come back, rather than left waiting.
const EXPORT_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// How long the client of an export may take to accept its next part. A
/// protection (rule 17): past it the answer is cut, so that a client that
/// stopped reading does not keep the turn from every other export.
const EXPORT_PART_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// The turn of an export, held while its rows are in memory: a day may be
/// hundreds of megabytes, so one at a time. `None` when the one before did
/// not end in time.
pub(crate) async fn export_turn(state: &AppState) -> Option<tokio::sync::OwnedMutexGuard<()>> {
    let turn = state.caches.exports.clone().lock_owned();
    tokio::time::timeout(EXPORT_WAIT, turn).await.ok()
}

/// Said when [`export_turn`] gives none.
pub(crate) const EXPORT_BUSY: &str = "another export is running; try again in a minute";

/// `GET /api/projects/{id}/export?date=YYYY-MM-DD`: one day of raw events
/// as JSONL, for agents doing deep analysis. The CLI walks a date range day
/// by day, so memory stays bounded. `x-openlens-truncated: true` when the
/// day had more than 500k events. 409 when the day is on S3 only.
pub(super) async fn export(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
    axum::extract::Query(q): axum::extract::Query<ExportQuery>,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    let p = match known_project(&state, &project).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    export_day(&state, &p.id, &q.date).await
}

/// The refusal of a day whose events are not all on this server (D-031).
async fn on_s3(state: &AppState, project: &str, day: NaiveDate) -> Option<Response> {
    let (root, key) = (state.data_dir.clone(), (project.to_owned(), day));
    let cold =
        tokio::task::spawn_blocking(move || crate::cold::cold_days(&root).contains(&key)).await;
    match cold {
        Ok(false) => None,
        Ok(true) => Some(err(
            StatusCode::CONFLICT,
            &format!(
                "the events of {day} are on S3 only: read them in the bucket, under {}/",
                crate::cold::rel(project, day)
            ),
        )),
        Err(_) => Some(err(StatusCode::INTERNAL_SERVER_ERROR, "export task failed")),
    }
}

/// One day of a project's events as NDJSON (`date` is YYYY-MM-DD).
pub(crate) async fn export_day(state: &AppState, project: &str, date: &str) -> Response {
    let day = Some(date)
        .filter(|d| openlens_engine::reads::is_day(d))
        .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
    let Some(day) = day else {
        return err(StatusCode::BAD_REQUEST, "date must be YYYY-MM-DD");
    };
    let Some(turn) = export_turn(state).await else {
        return err(StatusCode::SERVICE_UNAVAILABLE, EXPORT_BUSY);
    };
    if let Some(r) = on_s3(state, project, day).await {
        return r;
    }
    let engine = openlens_query::QueryEngine::new(
        &state.data_dir,
        openlens_query::Limits {
            max_rows: EXPORT_MAX_ROWS,
            timeout: std::time::Duration::from_secs(120),
            ..openlens_query::Limits::default()
        },
    );
    let res = match openlens_engine::reads::day_events(&engine, project, date).await {
        Ok(res) => res,
        Err(e) => return err(StatusCode::BAD_REQUEST, &e.to_string()),
    };
    // The day may have left for S3 while it was read.
    if let Some(r) = on_s3(state, project, day).await {
        return r;
    }
    let truncated = if res.truncated { "true" } else { "false" };
    (
        [
            ("content-type", "application/x-ndjson"),
            ("x-openlens-truncated", truncated),
        ],
        in_parts(res.rows, turn, EXPORT_PART_WAIT),
    )
        .into_response()
}

/// `rows` as NDJSON, written as they are sent, each row freed on the way.
///
/// A task holds the rows and the turn, because a body that nobody reads runs
/// nothing, not even a timer. They end with the last part, when the client
/// leaves, or when it does not take a part within `wait`: its answer then
/// ends with an error, never as a whole export.
fn in_parts(
    rows: Vec<Map<String, Value>>,
    turn: tokio::sync::OwnedMutexGuard<()>,
    wait: std::time::Duration,
) -> Body {
    // `None` says that every row was sent.
    let (to_client, sent) = tokio::sync::mpsc::channel::<Option<Bytes>>(1);
    tokio::spawn(async move {
        let _turn = turn;
        let mut rows = rows.into_iter();
        loop {
            let mut part = String::new();
            while part.len() < EXPORT_PART
                && let Some(row) = rows.next()
            {
                part.push_str(&Value::Object(row).to_string());
                part.push('\n');
            }
            let last = part.is_empty();
            let part = (!last).then(|| Bytes::from(part));
            match tokio::time::timeout(wait, to_client.send(part)).await {
                Ok(Ok(())) if !last => {}
                // All sent, or the client left.
                Ok(_) => return,
                Err(_) => {
                    tracing::warn!("export cut: its client stopped reading");
                    return;
                }
            }
        }
    });
    let parts = futures::stream::unfold(Some(sent), |sent| async move {
        let mut sent = sent?;
        match sent.recv().await {
            Some(Some(part)) => Some((Ok(part), Some(sent))),
            Some(None) => None,
            // The task ended before it said that every row was sent.
            None => {
                let cut = std::io::Error::other("the export was not read in time");
                Some((Err(cut), None))
            }
        }
    });
    Body::from_stream(parts)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use std::sync::Arc;
    use std::time::Duration;

    use futures::StreamExt;

    use super::*;

    /// As many rows as `parts`, each one a part of its own.
    fn rows(parts: usize) -> Vec<Map<String, Value>> {
        let mut row = Map::new();
        row.insert("event".into(), Value::String("x".repeat(EXPORT_PART)));
        vec![row; parts]
    }

    #[tokio::test]
    async fn an_export_that_nobody_reads_frees_the_turn_and_is_cut() {
        let turns = Arc::new(tokio::sync::Mutex::new(()));
        let turn = turns.clone().lock_owned().await;
        let unread = in_parts(rows(5), turn, Duration::from_millis(50));
        let next = tokio::time::timeout(Duration::from_secs(30), turns.lock()).await;
        assert!(next.is_ok(), "the unread export keeps the turn");
        // The client that reads again is not told that it has everything.
        let read = axum::body::to_bytes(unread, usize::MAX).await;
        assert!(read.is_err());
    }

    #[tokio::test]
    async fn an_export_read_slowly_but_steadily_is_complete() {
        let turns = Arc::new(tokio::sync::Mutex::new(()));
        let turn = turns.clone().lock_owned().await;
        let rows = rows(10);
        let mut whole = String::new();
        for row in &rows {
            whole.push_str(&Value::Object(row.clone()).to_string());
            whole.push('\n');
        }
        // Read in more time than one part may take.
        let mut parts = in_parts(rows, turn, Duration::from_secs(2)).into_data_stream();
        let mut read = Vec::new();
        while let Some(part) = parts.next().await {
            read.extend_from_slice(&part.unwrap());
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        assert!(read == whole.as_bytes());
        assert!(turns.try_lock().is_ok(), "the turn ends with the last part");
    }
}
