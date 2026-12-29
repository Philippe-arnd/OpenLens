//! The numbers of an environment's sessions over a period (#1145, D-210):
//! the days before a release. One query per family.
//!
//! As for a release ([`super::sides`]): the team's own users are left
//! out, users are the people identified (D-150), sessions come from
//! `session_day` for the closed days and the events for the others.

use chrono::{DateTime, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;

use super::SESSION_USER;
use crate::board_people;
use crate::board_sessions::SessionRows;
use crate::session_over::still;
use crate::verdict::{FeatureUse, Side, VitalP75};
use crate::{Filters, Result, Span, float, int, lookups, source, text};

/// Days read at most: the releases' window and the longest period before
/// its oldest release.
const MAX_DAYS: i64 = super::DAYS + super::MAX_BASELINE_DAYS + 2;
/// Features read at most.
const MAX_ROWS: usize = 5_000;

/// An instant as an SQL timestamp literal (UTC, to the microsecond).
fn at(t: DateTime<Utc>) -> String {
    format!(
        "CAST('{}' AS TIMESTAMP)",
        t.format("%Y-%m-%dT%H:%M:%S%.6fZ")
    )
}

/// The numbers of `environment` from `from` to `to` (left out): users,
/// sessions, bounces, errors, tasks, Web Vitals, answers to the mood check
/// and the features with a success event. A session counts where its first
/// event falls. No release and no server stats: those are per release.
pub(super) async fn read(
    q: &QueryEngine,
    project: &str,
    environment: &str,
    map: Option<(&FeatureMap, i64)>,
    now: DateTime<Utc>,
    (from, to): (DateTime<Utc>, DateTime<Utc>),
) -> Result<Side> {
    let days = ((now - from).num_days() + 2).clamp(1, MAX_DAYS);
    let f = Filters {
        environment: environment.to_owned(),
        ..Filters::default()
    };
    let q = &q.with_params(&f.params()?);
    let src = source(map.map(|(m, _)| m));
    let role = map.map_or_else(|| "role".to_owned(), |(m, _)| lookups(m).0);
    let (successes, task) = super::tasks(map)?;
    let version = map.map(|(_, v)| v);
    let (rolled_sessions, rolled_features) = futures::try_join!(
        board_people::rolled_days_back(q, project, "session_day", version, now, days),
        board_people::rolled_days_back(q, project, "session_feature_day", version, now, days),
    )?;
    let sessions = SessionRows {
        src: &src,
        role: role.clone(),
        task: &task,
        rolled: rolled_sessions,
        now,
        // Task completion comes from the features query below.
        completion: None,
    };
    let rows = sessions.rows(&f, Span::days(days))?;
    // Each session with its first event.
    let started = format!(
        "(SELECT d.session_id AS session_id, on_day({SESSION_USER}, min(d.first_ts)) AS uid, \
          min(d.first_ts) AS t0, sum(d.n) AS n, \
          date_part('epoch', max(d.last_ts)) - date_part('epoch', min(d.first_ts)) AS secs, \
          sum(d.errors) AS errors, sum(d.tasks) AS tasks, {still} AS still \
          FROM {rows} WHERE d.release IS NOT NULL GROUP BY d.session_id) s",
        still = still("d.last_ts", now)
    );
    let (lo, hi) = (at(from), at(to));
    let within = format!("s.t0 >= {lo} AND s.t0 < {hi}");
    let kpis_sql = format!(
        "SELECT count(DISTINCT s.uid) AS user_days, {users} AS users, count(*) AS sessions, \
         sum(CASE WHEN s.n <= 1 THEN 1 ELSE 0 END) AS bounced, \
         sum(CASE WHEN s.errors > 0 THEN 1 ELSE 0 END) AS bad, \
         sum(CASE WHEN s.still = 0 THEN 1 ELSE 0 END) AS ended, \
         sum(CASE WHEN s.tasks > 0 AND s.still = 0 THEN 1 ELSE 0 END) AS with_task, sum(s.tasks) AS tasks, \
         avg(CASE WHEN s.n > 1 THEN s.secs END) AS avg_secs \
         FROM {started} WHERE {within}",
        users = crate::population::per_day(
            "count(DISTINCT s.uid)",
            Span {
                start: (now - from).num_seconds(),
                end: (now - to).num_seconds(),
            }
        ),
    );
    let w = f.clause_at(days, now)?;
    let events = format!("{w} AND timestamp >= {lo} AND timestamp < {hi} AND release IS NOT NULL");
    let vitals_sql = format!(
        "SELECT vital_name AS name, approx_percentile_cont(vital_value, 0.75) AS p75, \
         count(*) AS samples FROM {src} WHERE {events} AND event = '$vital' \
         AND vital_name IN ('LCP', 'INP', 'CLS') AND vital_value IS NOT NULL AND {waited} \
         GROUP BY vital_name",
        waited = crate::vitals::waited()
    );
    let mood_sql = format!(
        "SELECT {} FROM (SELECT {} AS level FROM {src} WHERE {events} AND event = '{}') a",
        crate::mood_score::per_level(),
        crate::mood_score::level(),
        openlens_event::names::MOOD
    );
    let features_sql = (!successes.is_empty()).then(|| {
        let (skip, rolled) = board_people::split(&rolled_features, now, days, &f, &role);
        let mut fr = format!(
            "SELECT session_id, release, feature, \
             sum(CASE WHEN {task} THEN 1 ELSE 0 END) AS ok, {still} AS still \
             FROM {src} WHERE {w}{skip} AND session_id IS NOT NULL \
             AND feature IS NOT NULL GROUP BY session_id, release, feature, date",
            still = still("timestamp", now)
        );
        if let Some(rw) = rolled {
            fr.push_str(&format!(
                " UNION ALL SELECT session_id, release, feature, successes AS ok, 0 AS still \
                 FROM session_feature_day WHERE {rw}"
            ));
        }
        format!(
            "SELECT x.feature AS feature, count(*) AS sessions, \
             sum(CASE WHEN x.ok > 0 THEN 1 ELSE 0 END) AS succeeded \
             FROM (SELECT session_id, feature, sum(ok) AS ok FROM ({fr}) r \
                   WHERE release IS NOT NULL GROUP BY session_id, feature \
                   HAVING max(still) = 0) x \
             JOIN {started} ON x.session_id = s.session_id WHERE {within} \
             GROUP BY x.feature ORDER BY sessions DESC LIMIT {MAX_ROWS}"
        )
    });
    let features_fut = async {
        match &features_sql {
            Some(s) => Some(q.sql(project, s).await),
            None => None,
        }
    };
    let (kpis, vitals, mood, features) = futures::join!(
        q.sql(project, &kpis_sql),
        q.sql(project, &vitals_sql),
        q.sql(project, &mood_sql),
        features_fut,
    );
    let mut side = kpis?.rows.first().map(super::kpis_side).unwrap_or_default();
    // The value number as on a release (D-165).
    side.completion = !successes.is_empty();
    side.vitals = vitals?
        .rows
        .iter()
        .map(|r| VitalP75 {
            name: text(r, "name").unwrap_or_default(),
            p75: float(r, "p75"),
            samples: int(r, "samples"),
        })
        .collect();
    if let Some(r) = mood?.rows.first() {
        side.mood = crate::mood_score::answers_of(r).levels;
    }
    if let Some(features) = features {
        side.features = features?
            .rows
            .iter()
            .filter_map(|r| {
                let feature = text(r, "feature")?;
                successes
                    .iter()
                    .any(|(k, _)| *k == feature)
                    .then(|| FeatureUse {
                        feature,
                        sessions: int(r, "sessions"),
                        succeeded: int(r, "succeeded"),
                    })
            })
            .collect();
    }
    Ok(side)
}
