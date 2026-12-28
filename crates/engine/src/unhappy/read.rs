//! The reads behind the `unhappy` comparisons (#1085, D-181): each person's
//! latest answer, what their session's events met before it, and the
//! frictions its recording holds before it.

use std::collections::{BTreeMap, BTreeSet};

use chrono::Utc;
use openlens_event::names::MOOD;
use openlens_meta::Project;
use openlens_query::QueryEngine;

use super::{Answered, DAYS, MAX_PEOPLE, Met, Readiness, Sample};
use crate::candidates::Candidate;
use crate::commands::{Error, Host};
use crate::errors::{FINGERPRINT, INTERRUPTED};
use crate::frictions::{self, derive};
use crate::mood_score::MIN_PEOPLE;
use crate::session_digest::Kind;
use crate::{Filters, INTERACTION, int, text};

/// The frictions of a recording that are compared.
const FRICTIONS: [Kind; 4] = [Kind::DeadClick, Kind::Rage, Kind::UTurn, Kind::Correction];
/// Recordings whose events one query reads.
const BATCH: usize = 25;
/// The most different things met read, those met in the most sessions
/// first: one row each, however many sessions met it.
const MAX_THINGS: usize = 10_000;
/// A failed request's method and path, numbers and ids masked and its
/// query left out. Reads the column `properties`.
const REQUEST: &str = "concat(coalesce(upper(regexp_match(properties, '\"\\$method\":\"([A-Za-z]{1,10})\"')[1]), '?'), ' ', \
     coalesce(regexp_replace(regexp_replace(regexp_match(properties, '\"\\$path\":\"([^\"]{1,300})\"')[1], \
       '[?#].*$', ''), '[0-9a-fA-F-]{12,}|[0-9]+', 'N', 'g'), '?'))";

/// Everything compared between the *Not great* sessions and the others
/// (#1149), and what it rests on.
pub(crate) async fn candidates<H: Host>(
    host: &H,
    p: &Project,
    f: &Filters,
) -> Result<(Vec<Candidate>, Readiness), Error> {
    let s = sample(host, p, f).await?;
    Ok(super::found::candidates(&s))
}

/// The answers and what their sessions met. Nothing is read past the
/// answers while a side has fewer than [`MIN_PEOPLE`]; the recordings'
/// frictions are extra, left out when the recordings cannot be read.
async fn sample<H: Host>(host: &H, p: &Project, f: &Filters) -> Result<Sample, Error> {
    let map = host.feature_map(&p.id).await;
    let version = map.as_ref().map_or(0, |(_, v)| *v);
    let src = crate::source(map.as_ref().map(|(m, _)| m));
    let unavailable = |e: crate::EngineError| Error::Unavailable(e.to_string());
    let answered = answered(host.query(), &p.id, &src, f)
        .await
        .map_err(unavailable)?;
    let sad = answered.iter().filter(|a| a.not_great).count() as i64;
    let mut s = Sample {
        answered,
        ..Sample::default()
    };
    if sad >= MIN_PEOPLE && s.answered.len() as i64 - sad >= MIN_PEOPLE {
        s.met = met(host.query(), &p.id, &src, f)
            .await
            .map_err(unavailable)?;
        let help = crate::searches::help_sql(map.as_ref().map(|(m, _)| m));
        let (ids, frictions) = recorded(host, p, (&src, &help), version, &s.answered)
            .await
            .unwrap_or_default();
        s.recorded = ids;
        s.met.extend(frictions);
    }
    Ok(s)
}

/// The CTE `a`: each person's latest answer over `w` in `src`, the latest
/// first, at most [`MAX_PEOPLE`]: `sid`, `answer` (1 to 3) and
/// `answered_at`.
fn latest(src: &str, w: &str) -> String {
    format!(
        "a AS (SELECT sid, answer, answered_at FROM \
           (SELECT sid, answer, answered_at, \
                   row_number() OVER (PARTITION BY who ORDER BY answered_at DESC) AS rn \
            FROM (SELECT distinct_id AS who, session_id AS sid, {} AS answer, timestamp AS answered_at \
                  FROM {src} WHERE {w} AND event = '{MOOD}' AND session_id IS NOT NULL \
                  AND session_id <> '') m \
            WHERE answer IS NOT NULL) r \
         WHERE rn = 1 ORDER BY answered_at DESC LIMIT {MAX_PEOPLE})",
        crate::mood_score::level()
    )
}

/// `expr` (a timestamp) in ms since the epoch.
fn ms(expr: &str) -> String {
    format!("CAST(date_part('epoch', {expr}) * 1000 AS BIGINT)")
}

/// Each person's latest answer over the last [`DAYS`] days in `src` with
/// `f`, and when its session's first event came.
async fn answered(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
) -> crate::Result<Vec<Answered>> {
    let q = q.with_params(&f.params()?);
    let w = f.clause(DAYS)?;
    let sql = format!(
        "WITH {} SELECT a.sid, a.answer, {} AS at_ms, {} AS first_ms FROM a \
         JOIN (SELECT session_id, timestamp FROM {src} WHERE {w} AND session_id IS NOT NULL) e \
           ON e.session_id = a.sid \
         GROUP BY a.sid, a.answer, a.answered_at",
        latest(src, &w),
        ms("a.answered_at"),
        ms("min(e.timestamp)")
    );
    Ok(q.sql(project, &sql)
        .await?
        .rows
        .iter()
        .filter_map(|r| {
            Some(Answered {
                session: text(r, "sid")?,
                not_great: int(r, "answer") == 1,
                at_ms: int(r, "at_ms"),
                first_ms: int(r, "first_ms"),
            })
        })
        .collect())
}

/// What each answered session's events met before its answer, by
/// subject: error groups, failed requests the visitor did not interrupt,
/// Web Vitals rated poor (per vital and feature, else page) and features
/// used.
async fn met(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
) -> crate::Result<BTreeMap<String, Met>> {
    let q = q.with_params(&f.params()?);
    let w = f.clause(DAYS)?;
    let sql = format!(
        "WITH {a}, \
         m AS (SELECT a.sid, e.event, e.feature, e.path, e.msg, e.source, e.vital_name, \
                      e.vital_rating, e.intr, e.properties \
               FROM (SELECT session_id, timestamp, event, feature, path, error_message AS msg, \
                            error_source AS source, vital_name, vital_rating, {INTERRUPTED} AS intr, \
                            properties FROM {src} \
                     WHERE {w} AND session_id IS NOT NULL \
                     AND (event IN ('$error', '$request_failed', '$vital') \
                          OR ({INTERACTION} AND feature IS NOT NULL))) e \
               JOIN a ON e.session_id = a.sid WHERE e.timestamp <= a.answered_at) \
         SELECT kind, what, min(sample) AS sample, array_agg(DISTINCT CAST(sid AS VARCHAR)) AS sids, \
             count(DISTINCT sid) AS n FROM \
           (SELECT sid, \
              CASE WHEN event = '$error' THEN 'error' WHEN event = '$request_failed' THEN 'request' \
                   WHEN event = '$vital' THEN 'vital' ELSE 'feature' END AS kind, \
              CASE WHEN event = '$error' THEN {FINGERPRINT} \
                   WHEN event = '$request_failed' THEN {REQUEST} \
                   WHEN event = '$vital' THEN concat(coalesce(vital_name, '?'), ':', coalesce(feature, path, '?')) \
                   ELSE feature END AS what, \
              CASE WHEN event = '$error' THEN msg END AS sample \
            FROM m \
            WHERE (event <> '$request_failed' OR NOT intr) \
              AND (event <> '$vital' OR vital_rating = 'poor')) x \
         WHERE what IS NOT NULL GROUP BY kind, what \
         ORDER BY n DESC, kind, what LIMIT {MAX_THINGS}",
        a = latest(src, &w),
    );
    let mut out: BTreeMap<String, Met> = BTreeMap::new();
    for r in &q.sql(project, &sql).await?.rows {
        let (Some(kind), Some(what)) = (text(r, "kind"), text(r, "what")) else {
            continue;
        };
        let sids = r.get("sids").and_then(serde_json::Value::as_array);
        // An error's name quotes the first of its messages.
        let met = Met {
            name: super::name(&kind, &what, text(r, "sample").as_deref()),
            recorded: false,
            sessions: sids
                .into_iter()
                .flatten()
                .filter_map(|s| s.as_str().map(str::to_owned))
                .collect(),
        };
        out.insert(format!("{kind}:{what}"), met);
    }
    Ok(out)
}

/// The answered sessions whose recording was read, the latest answers
/// first and at most [`frictions::MAX_SCAN`], and the frictions each
/// recording holds before its answer, by subject
/// (`friction:<kind>:<page>[:<element>]`). A recording's positions start
/// at its session's first event: a friction is kept when it came before
/// the answer.
async fn recorded<H: Host>(
    host: &H,
    p: &Project,
    (src, help): (&str, &str),
    version: i64,
    answered: &[Answered],
) -> Result<(BTreeSet<String>, BTreeMap<String, Met>), Error> {
    let by_id: BTreeMap<&str, &Answered> =
        answered.iter().map(|a| (a.session.as_str(), a)).collect();
    let root = host.data_dir().to_path_buf();
    let (r, pid) = (root.clone(), p.id.clone());
    let all =
        joined(tokio::task::spawn_blocking(move || openlens_replay::list_all(&r, &pid)).await)?;
    let mut list: Vec<openlens_replay::Summary> = joined(all)?
        .into_iter()
        .filter(|s| by_id.contains_key(s.session_id.as_str()))
        .collect();
    let at = |id: &str| by_id.get(id).map_or(0, |a| a.at_ms);
    list.sort_by_key(|s| std::cmp::Reverse(at(s.session_id.as_str())));
    list.truncate(frictions::MAX_SCAN);
    let (r, pid) = (root.clone(), p.id.clone());
    let (mut sessions, missing) =
        joined(tokio::task::spawn_blocking(move || derive::cached(&r, &pid, list, version)).await)?;
    if !missing.is_empty() {
        let mut events = BTreeMap::new();
        for batch in missing.chunks(BATCH) {
            let names: Vec<String> = batch.iter().map(|s| s.session_id.clone()).collect();
            let (Some(lo), Some(hi)) = (
                batch.iter().map(|s| s.started).min(),
                batch.iter().map(|s| s.started).max(),
            ) else {
                continue;
            };
            let got =
                crate::session_digest::tracked_many(host.query(), &p.id, src, &names, lo, hi, help)
                    .await
                    .map_err(|e| Error::Unavailable(e.to_string()))?;
            events.extend(got);
        }
        let (r, pid, now) = (root, p.id.clone(), Utc::now());
        let (more, _) = joined(
            tokio::task::spawn_blocking(move || {
                derive::derive_all(&r, &pid, &missing, &events, version, now)
            })
            .await,
        )?;
        sessions.extend(more);
    }

    let mut ids = BTreeSet::new();
    let mut met: BTreeMap<String, Met> = BTreeMap::new();
    for s in &sessions {
        let Some(a) = by_id.get(s.id.as_str()) else {
            continue;
        };
        ids.insert(s.id.clone());
        let before = a.at_ms - a.first_ms;
        for spot in s
            .derived
            .spots
            .iter()
            .filter(|x| FRICTIONS.contains(&x.kind) && x.ms <= before)
        {
            let Some(page) = &spot.page else {
                continue;
            };
            let slug = serde_json::to_value(spot.kind)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default();
            let (subject, name) = match &spot.element {
                Some(e) => (
                    format!("friction:{slug}:{page}:{e}"),
                    format!(
                        "{} on {page} {}",
                        frictions::word(spot.kind),
                        super::quote(e)
                    ),
                ),
                None => (
                    format!("friction:{slug}:{page}"),
                    format!("{} on {page}", frictions::word(spot.kind)),
                ),
            };
            met.entry(subject)
                .or_insert_with(|| Met {
                    name,
                    recorded: true,
                    sessions: BTreeSet::new(),
                })
                .sessions
                .insert(s.id.clone());
        }
    }
    Ok((ids, met))
}

/// A blocking task's result, or why it failed.
fn joined<T>(r: Result<T, impl std::fmt::Display>) -> Result<T, Error> {
    r.map_err(|e| Error::Unavailable(format!("the recordings cannot be read: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One thing met in many sessions is one row: the engine's row limit
    /// does not drop sessions, which would change the shares.
    #[tokio::test]
    async fn a_thing_met_keeps_every_session_past_the_row_limit() {
        use openlens_storage::{FlushPolicy, Writer};
        let dir = tempfile::tempdir().unwrap();
        let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
        let ts = Utc::now() - chrono::Duration::hours(1);
        let event = |i: i64, name: &str, minute: i64, properties: &str| openlens_event::Event {
            uuid: format!("{name}-{i}"),
            project: "p".into(),
            event: name.into(),
            distinct_id: format!("u{i}"),
            session_id: Some(format!("s{i}")),
            timestamp: ts + chrono::Duration::minutes(minute),
            received_at: ts,
            url: None,
            path: Some("/export".into()),
            feature: Some("export".into()),
            role: None,
            account: None,
            plan: None,
            environment: "production".into(),
            release: None,
            flags: None,
            properties: properties.into(),
        };
        let answer = format!("{{\"{}\":1}}", openlens_event::mood::LEVEL);
        let all: Vec<_> = (0..5)
            .flat_map(|i| [event(i, "exported", 0, "{}"), event(i, MOOD, 5, &answer)])
            .collect();
        w.append(&all).unwrap();
        w.flush().unwrap();
        let limits = openlens_query::Limits {
            max_rows: 3,
            ..openlens_query::Limits::default()
        };
        let q = QueryEngine::new(dir.path(), limits);
        let met = met(&q, "p", "events", &Filters::default()).await.unwrap();
        assert_eq!(met["feature:export"].sessions.len(), 5, "{met:?}");
    }
}
