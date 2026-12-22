//! The numbers of groups of an environment's sessions (#1031, D-162):
//! the releases of each batch together (users and Web Vitals cannot be
//! added up from each release's), or the days before each batch, its
//! baseline. One grouped query per family for every group at once, the
//! groups a small table joined to the sessions: never a query per
//! release or per batch.
//!
//! As for a release ([`super::sides`]): the team's own users are left
//! out, users are the people identified (D-150), sessions come from
//! `session_day` for the closed days and the events for the others.

use std::collections::HashMap;
use std::ops::Range;

use chrono::{DateTime, Duration, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;

use crate::board_people;
use crate::board_sessions::SessionRows;
use crate::stats::MIN_SESSIONS;
use crate::verdict::{BASELINE_DAYS, FeatureUse, Side, VitalP75, WIDE_BASELINE_DAYS};
use crate::{Filters, Result, Span, float, int, lit, lookups, source};

/// Days read at most: the releases' window and the widest baseline of its
/// oldest batch.
const MAX_DAYS: i64 = super::DAYS + WIDE_BASELINE_DAYS + 2;
/// Rows read at most per query (groups × features at most).
const MAX_ROWS: usize = 50_000;

/// What the sessions are grouped by.
pub(super) enum Groups<'a> {
    /// Each release's group: (release, group).
    Releases(&'a [(String, usize)]),
    /// Each group's period: (group, from, to), UTC, `to` left out.
    Windows(&'a [(usize, DateTime<Utc>, DateTime<Utc>)]),
}

/// An instant as an SQL timestamp literal (UTC, to the microsecond).
pub(super) fn at(t: DateTime<Utc>) -> String {
    format!(
        "CAST('{}' AS TIMESTAMP)",
        t.format("%Y-%m-%dT%H:%M:%S%.6fZ")
    )
}

impl Groups<'_> {
    fn is_empty(&self) -> bool {
        match self {
            Self::Releases(l) => l.is_empty(),
            Self::Windows(l) => l.is_empty(),
        }
    }

    /// The groups as a table `m`: `mrel` and `mid`, or `mid`, `mfrom` and
    /// `mto`. Release names are quoted literals.
    fn table(&self) -> Result<String> {
        let (cols, rows) = match self {
            Self::Releases(l) => (
                "column1 AS mrel, column2 AS mid",
                l.iter()
                    .map(|(r, i)| Ok(format!("({}, {i})", lit(r)?)))
                    .collect::<Result<Vec<_>>>()?,
            ),
            Self::Windows(l) => (
                "column1 AS mid, column2 AS mfrom, column3 AS mto",
                l.iter()
                    .map(|(i, f, t)| format!("({i}, {}, {})", at(*f), at(*t)))
                    .collect(),
            ),
        };
        Ok(format!(
            "(SELECT {cols} FROM (VALUES {}) AS v) AS m",
            rows.join(", ")
        ))
    }
}

fn gid(r: &serde_json::Map<String, serde_json::Value>) -> Option<usize> {
    usize::try_from(int(r, "gid")).ok()
}

/// The numbers of each group over the last `days` days: users, sessions,
/// bounces, errors, tasks and Web Vitals, and for periods the features
/// with a success event too (a batch's are its releases' added up). A
/// group with no session is missing.
pub(super) async fn grouped(
    q: &QueryEngine,
    project: &str,
    environment: &str,
    map: Option<(&FeatureMap, i64)>,
    now: DateTime<Utc>,
    days: i64,
    groups: Groups<'_>,
) -> Result<HashMap<usize, Side>> {
    if groups.is_empty() {
        return Ok(HashMap::new());
    }
    let days = days.clamp(1, MAX_DAYS);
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
        // A period's task completion comes from the features query below.
        completion: None,
    };
    let rows = sessions.rows(&f, Span::days(days))?;
    let (users, people, _) = super::users(q, project).await?;
    let m = groups.table()?;
    let per_session = "sum(d.n) AS n, \
         date_part('epoch', max(d.last_ts)) - date_part('epoch', min(d.first_ts)) AS secs, \
         sum(d.errors) AS errors, sum(d.tasks) AS tasks";
    let totals = format!(
        "{users} AS users, count(*) AS sessions, \
         sum(CASE WHEN s.n <= 1 THEN 1 ELSE 0 END) AS bounced, \
         sum(CASE WHEN s.errors > 0 THEN 1 ELSE 0 END) AS bad, \
         sum(CASE WHEN s.tasks > 0 THEN 1 ELSE 0 END) AS with_task, sum(s.tasks) AS tasks, \
         avg(CASE WHEN s.n > 1 THEN s.secs END) AS avg_secs"
    );
    let w = f.clause_at(days, now)?;
    let vitals_of = |join: &str| {
        format!(
            "SELECT m.mid AS gid, vital_name AS name, \
             approx_percentile_cont(vital_value, 0.75) AS p75, count(*) AS samples \
             FROM {src} JOIN {m} ON {join} WHERE {w} AND event = '$vital' \
             AND release IS NOT NULL AND vital_name IN ('LCP', 'INP', 'CLS') \
             AND vital_value IS NOT NULL AND {waited} \
             GROUP BY m.mid, vital_name LIMIT {MAX_ROWS}",
            waited = crate::vitals::waited()
        )
    };
    let (kpis_sql, vitals_sql, features_sql) = match &groups {
        // A batch: each session once per batch, whichever of its
        // releases it ran.
        Groups::Releases(_) => (
            format!(
                "SELECT s.gid AS gid, {totals} \
                 FROM (SELECT m.mid AS gid, d.session_id AS session_id, \
                       min(d.distinct_id) AS uid, {per_session} \
                       FROM {rows} JOIN {m} ON d.release = m.mrel \
                       GROUP BY m.mid, d.session_id) s{people} \
                 GROUP BY s.gid LIMIT {MAX_ROWS}"
            ),
            vitals_of("release = m.mrel"),
            None,
        ),
        // A period: each session in the periods its first event falls in.
        Groups::Windows(_) => {
            let starts = format!(
                "(SELECT d.session_id AS session_id, min(d.distinct_id) AS uid, \
                  min(d.first_ts) AS t0, {per_session} \
                  FROM {rows} WHERE d.release IS NOT NULL GROUP BY d.session_id) s"
            );
            let features = if successes.is_empty() {
                None
            } else {
                let (skip, rolled) = board_people::split(&rolled_features, now, days, &f, &role);
                let mut fr = format!(
                    "SELECT session_id, release, feature, \
                     sum(CASE WHEN {task} THEN 1 ELSE 0 END) AS ok \
                     FROM {src} WHERE {w}{skip} AND session_id IS NOT NULL \
                     AND feature IS NOT NULL GROUP BY session_id, release, feature, date"
                );
                if let Some(rw) = rolled {
                    fr.push_str(&format!(
                        " UNION ALL SELECT session_id, release, feature, successes AS ok \
                         FROM session_feature_day WHERE {rw}"
                    ));
                }
                Some(format!(
                    "SELECT m.mid AS gid, x.feature AS feature, count(*) AS sessions, \
                     sum(CASE WHEN x.ok > 0 THEN 1 ELSE 0 END) AS succeeded \
                     FROM (SELECT session_id, feature, sum(ok) AS ok FROM ({fr}) r \
                           WHERE release IS NOT NULL GROUP BY session_id, feature) x \
                     JOIN {starts} ON x.session_id = s.session_id \
                     JOIN {m} ON s.t0 >= m.mfrom AND s.t0 < m.mto \
                     GROUP BY m.mid, x.feature LIMIT {MAX_ROWS}"
                ))
            };
            (
                format!(
                    "SELECT m.mid AS gid, {totals} FROM {starts} \
                     JOIN {m} ON s.t0 >= m.mfrom AND s.t0 < m.mto{people} \
                     GROUP BY m.mid LIMIT {MAX_ROWS}"
                ),
                vitals_of("timestamp >= m.mfrom AND timestamp < m.mto"),
                features,
            )
        }
    };
    let features_fut = async {
        match &features_sql {
            Some(s) => Some(q.sql(project, s).await),
            None => None,
        }
    };
    // A period's answers to the mood check (#1119, D-179); a batch's are
    // its releases' added up.
    let mood_sql = match &groups {
        Groups::Releases(_) => None,
        Groups::Windows(_) => Some(format!(
            "SELECT m.mid AS gid, {} FROM (SELECT timestamp, {} AS level FROM {src} \
             WHERE {w} AND event = '{}' AND release IS NOT NULL) a \
             JOIN {m} ON a.timestamp >= m.mfrom AND a.timestamp < m.mto \
             GROUP BY m.mid LIMIT {MAX_ROWS}",
            crate::mood_score::per_level(),
            crate::mood_score::level(),
            openlens_event::names::MOOD
        )),
    };
    let mood_fut = async {
        match &mood_sql {
            Some(s) => Some(q.sql(project, s).await),
            None => None,
        }
    };
    let (kpis, vitals, features, mood) = futures::join!(
        q.sql(project, &kpis_sql),
        q.sql(project, &vitals_sql),
        features_fut,
        mood_fut
    );
    let mut out: HashMap<usize, Side> = HashMap::new();
    for r in &kpis?.rows {
        let Some(g) = gid(r) else {
            continue;
        };
        out.insert(
            g,
            Side {
                users: int(r, "users"),
                sessions: int(r, "sessions"),
                bounced: int(r, "bounced"),
                error_sessions: int(r, "bad"),
                task_sessions: int(r, "with_task"),
                tasks: int(r, "tasks"),
                avg_secs: float(r, "avg_secs"),
                // The value number as on a release (D-165): a batch's
                // comes from its releases', a period's from the features
                // read below.
                completion: !successes.is_empty(),
                ..Side::default()
            },
        );
    }
    for r in &vitals?.rows {
        if let Some(s) = gid(r).and_then(|g| out.get_mut(&g)) {
            s.vitals.push(VitalP75 {
                name: crate::text(r, "name").unwrap_or_default(),
                p75: float(r, "p75"),
                samples: int(r, "samples"),
            });
        }
    }
    if let Some(mood) = mood {
        for r in &mood?.rows {
            if let Some(s) = gid(r).and_then(|g| out.get_mut(&g)) {
                s.mood = crate::mood_score::answers_of(r).levels;
            }
        }
    }
    if let Some(features) = features {
        for r in &features?.rows {
            let feature = crate::text(r, "feature").unwrap_or_default();
            if !successes.iter().any(|(k, _)| *k == feature) {
                continue;
            }
            if let Some(s) = gid(r).and_then(|g| out.get_mut(&g)) {
                s.features.push(FeatureUse {
                    feature,
                    sessions: int(r, "sessions"),
                    succeeded: int(r, "succeeded"),
                });
            }
        }
    }
    Ok(out)
}

/// `side`'s users, sessions, bounces, errors, tasks and Web Vitals
/// replaced by `exact`'s: a batch's own, read together.
pub(super) fn exact(side: &mut Side, exact: &Side) {
    side.users = exact.users;
    side.sessions = exact.sessions;
    side.bounced = exact.bounced;
    side.error_sessions = exact.error_sessions;
    side.task_sessions = exact.task_sessions;
    side.tasks = exact.tasks;
    side.avg_secs = exact.avg_secs;
    side.vitals.clone_from(&exact.vitals);
}

/// The days before a batch: its period and its numbers.
pub(super) struct Before {
    /// Start.
    pub from: DateTime<Utc>,
    /// End: the batch's first event.
    pub to: DateTime<Utc>,
    /// [`BASELINE_DAYS`] or [`WIDE_BASELINE_DAYS`].
    pub days: i64,
    /// Its numbers (no release, no server stats).
    pub side: Side,
}

/// The baseline of each batch of `cuts` (ranges into `starts`, each
/// release's first event): the [`BASELINE_DAYS`] before its first event,
/// or the [`WIDE_BASELINE_DAYS`] when those hold fewer than
/// [`MIN_SESSIONS`] sessions. Two grouped reads at most for every batch.
pub(super) async fn baselines(
    q: &QueryEngine,
    project: &str,
    environment: &str,
    map: Option<(&FeatureMap, i64)>,
    now: DateTime<Utc>,
    starts: &[DateTime<Utc>],
    cuts: &[Range<usize>],
) -> Result<Vec<Before>> {
    let periods =
        |days: i64, which: &dyn Fn(usize) -> bool| -> Vec<(usize, DateTime<Utc>, DateTime<Utc>)> {
            cuts.iter()
                .enumerate()
                .filter(|(i, _)| which(*i))
                .map(|(i, c)| {
                    let to = starts.get(c.start).copied().unwrap_or(now);
                    (i, to - Duration::days(days), to)
                })
                .collect()
        };
    let back = |p: &[(usize, DateTime<Utc>, DateTime<Utc>)]| {
        p.iter()
            .map(|(_, from, _)| (now - *from).num_days() + 2)
            .max()
            .unwrap_or(1)
    };
    let week = periods(BASELINE_DAYS, &|_: usize| true);
    let mut short = grouped(
        q,
        project,
        environment,
        map,
        now,
        back(&week),
        Groups::Windows(&week),
    )
    .await?;
    let thin = |i: usize| short.get(&i).map_or(0, |s| s.sessions) < MIN_SESSIONS;
    let month = periods(WIDE_BASELINE_DAYS, &thin);
    let mut wide = grouped(
        q,
        project,
        environment,
        map,
        now,
        back(&month),
        Groups::Windows(&month),
    )
    .await?;
    Ok(week
        .into_iter()
        .map(|(i, from, to)| {
            if month.iter().any(|(j, _, _)| *j == i) {
                Before {
                    from: to - Duration::days(WIDE_BASELINE_DAYS),
                    to,
                    days: WIDE_BASELINE_DAYS,
                    side: wide.remove(&i).unwrap_or_default(),
                }
            } else {
                Before {
                    from,
                    to,
                    days: BASELINE_DAYS,
                    side: short.remove(&i).unwrap_or_default(),
                }
            }
        })
        .collect())
}
