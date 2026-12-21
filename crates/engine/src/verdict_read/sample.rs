//! What each release brings to the sample of its batch (#1031, D-162):
//! what [`crate::verdict::cut`] cuts with.
//!
//! - A release's sessions are those that started before the next
//!   release's first event (to now for the newest): its share stops
//!   moving once it is superseded, so a closed batch keeps its releases
//!   when late sessions of an old release come in.
//! - For the releases under the minimums, the ids of their sessions and
//!   people are read too, so a group counts each once, as its verdict
//!   does: the same 4 people on six releases are 4 people, not 24.
//!
//! Two grouped queries, the second over the releases under the minimums
//! only (fewer than [`MIN_SESSIONS`] sessions each, or fewer than
//! [`MIN_USERS`] people), so it stays small.

use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;

use crate::board_people;
use crate::board_sessions::SessionRows;
use crate::releases::Release;
use crate::stats::MIN_SESSIONS;
use crate::verdict::{MIN_USERS, Sample};
use crate::{Filters, Result, Span, int, lit, lookups, source, text};

/// Rows read at most per query.
const MAX_ROWS: usize = 20_000;

/// The sample of each release of `ours` (oldest first, with its first
/// event), in the same order. A release whose ids could not all be read
/// (more rows than [`MAX_ROWS`]) keeps its counts alone: the cut then adds
/// them up.
pub(super) async fn samples(
    q: &QueryEngine,
    project: &str,
    environment: &str,
    map: Option<(&FeatureMap, i64)>,
    now: DateTime<Utc>,
    ours: &[(DateTime<Utc>, &Release)],
    solo: bool,
) -> Result<Vec<Sample>> {
    let Some((oldest, _)) = ours.first() else {
        return Ok(Vec::new());
    };
    let days = ((now - *oldest).num_days() + 2).clamp(1, super::DAYS);
    let f = Filters {
        environment: environment.to_owned(),
        ..Filters::default()
    };
    let q = &q.with_params(&f.params()?);
    let src = source(map.map(|(m, _)| m));
    let role = map.map_or_else(|| "role".to_owned(), |(m, _)| lookups(m).0);
    let (_, task) = super::tasks(map)?;
    let rolled =
        board_people::rolled_days_back(q, project, "session_day", map.map(|(_, v)| v), now, days)
            .await?;
    let rows = SessionRows {
        src: &src,
        role,
        task: &task,
        rolled,
        now,
        completion: None,
    }
    .rows(&f, Span::days(days))?;
    let (users, people, person) = super::users(q, project).await?;
    // Each release with the end of its share: the next release's first
    // event (read to the minute, so a minute more), or now.
    let mut ends = Vec::with_capacity(ours.len());
    for (i, (_, r)) in ours.iter().enumerate() {
        let end = ours.get(i + 1).map_or(now, |(t, _)| *t) + Duration::minutes(1);
        ends.push(format!(
            "({}, {})",
            lit(&r.release)?,
            super::grouped::at(end)
        ));
    }
    let m = format!(
        "(SELECT column1 AS mrel, column2 AS mto FROM (VALUES {}) AS v) AS m",
        ends.join(", ")
    );
    let shared = format!(
        "(SELECT d.release AS release, d.session_id AS session_id, \
           min(d.distinct_id) AS uid, min(d.first_ts) AS t0 \
           FROM {rows} WHERE d.release IS NOT NULL GROUP BY d.release, d.session_id) s \
         JOIN {m} ON s.release = m.mrel AND s.t0 < m.mto{people}"
    );
    let counts_sql = format!(
        "SELECT s.release AS release, {users} AS users, count(*) AS sessions \
         FROM {shared} GROUP BY s.release LIMIT {MAX_ROWS}"
    );
    let mut out: HashMap<String, Sample> = HashMap::new();
    for r in &q.sql(project, &counts_sql).await?.rows {
        out.insert(
            text(r, "release").unwrap_or_default(),
            Sample {
                sessions: int(r, "sessions"),
                users: int(r, "users"),
                ..Sample::default()
            },
        );
    }
    // The releases under the minimums: their sessions (with their people)
    // when they have few sessions, else their people when they have few.
    let (mut few_sessions, mut few_people) = (Vec::new(), Vec::new());
    for (name, s) in &out {
        if s.sessions < MIN_SESSIONS {
            few_sessions.push(lit(name)?);
        } else if !solo && s.users < MIN_USERS {
            few_people.push(lit(name)?);
        }
    }
    let sessions_sql = (!few_sessions.is_empty()).then(|| {
        format!(
            "SELECT s.release AS release, s.session_id AS sid, {person} AS person \
             FROM {shared} WHERE s.release IN ({}) LIMIT {MAX_ROWS}",
            few_sessions.join(", ")
        )
    });
    let people_sql = (!few_people.is_empty()).then(|| {
        format!(
            "SELECT s.release AS release, {person} AS person FROM {shared} \
             WHERE s.release IN ({}) AND {person} IS NOT NULL \
             GROUP BY s.release, {person} LIMIT {MAX_ROWS}",
            few_people.join(", ")
        )
    });
    let read = |sql: Option<String>| async move {
        match sql {
            Some(s) => q.sql(project, &s).await.map(|r| r.rows),
            None => Ok(Vec::new()),
        }
    };
    let (by_session, by_person) = futures::try_join!(read(sessions_sql), read(people_sql))?;
    for r in by_session.iter().chain(&by_person) {
        let Some(s) = text(r, "release").and_then(|n| out.get_mut(&n)) else {
            continue;
        };
        if let Some(sid) = text(r, "sid") {
            s.session_ids.push(sid);
        }
        if let Some(p) = text(r, "person")
            && s.users < MIN_USERS
            && !s.people.contains(&p)
        {
            s.people.push(p);
        }
    }
    Ok(ours
        .iter()
        .map(|(_, r)| out.remove(&r.release).unwrap_or_default())
        .collect())
}
