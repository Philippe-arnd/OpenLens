//! Flag cohorts: the sessions of each flag against the rest, for the flag
//! cards and for tickets shipped behind a flag (#704). Moved out of
//! `insights.rs` as is (file length, #307).

use super::*;
use crate::ERROR_COUNT;
use crate::verdict_read::SESSION_USER;
use openlens_featuremap::FeatureMap;

/// Compare the sessions of each flag seen lately (at most 5) with the rest.
pub(crate) async fn flag_cohorts(
    q: &QueryEngine,
    project: &str,
    src: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
) -> Result<Vec<FlagCohort>> {
    let q = &q.with_params(&f.params()?);
    let w = f.clause(30)?;
    let seen = q
        .sql(
            project,
            &format!("SELECT DISTINCT flags FROM {src} WHERE {w} AND flags IS NOT NULL LIMIT 200"),
        )
        .await?;
    let mut keys: Vec<String> = seen
        .rows
        .iter()
        .filter_map(|r| text(r, "flags"))
        .flat_map(|s| s.split(',').map(str::to_owned).collect::<Vec<_>>())
        .filter(|k| valid_flag(k))
        .collect();
    keys.sort();
    keys.dedup();
    keys.truncate(5);
    let runs = keys
        .iter()
        .map(|key| cohort_of(q, project, src, &w, key, map));
    futures::future::join_all(runs).await.into_iter().collect()
}

/// One flag's sessions against the rest over the last `days` days (1 to
/// 112), for a ticket shipped behind it (#704): `None` when the key is not
/// a flag key.
pub(crate) async fn flag_cohort(
    q: &QueryEngine,
    project: &str,
    src: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    key: &str,
    days: i64,
) -> Result<Option<FlagCohort>> {
    if !valid_flag(key) {
        return Ok(None);
    }
    let q = &q.with_params(&f.params()?);
    let w = f.clause(days.clamp(1, 112))?;
    cohort_of(q, project, src, &w, key, map).await.map(Some)
}

/// The sessions with `key` on against the others, within `w`: all
/// sessions, visitors' included, and how many users they hold (#1170,
/// D-195). `key` must
/// have passed [`valid_flag`]. The value number is task completion over
/// the features of `map` with a success event
/// ([`crate::board_sessions::success_features`]), else the share of
/// sessions with a feature use (D-165). A retirement flag
/// (`retire-<feature>`, #1082, D-176) leaves the feature it hides out of
/// both, on both sides: hiding it is not a task left undone.
pub(super) async fn cohort_of(
    q: &QueryEngine,
    project: &str,
    src: &str,
    w: &str,
    key: &str,
    map: Option<&FeatureMap>,
) -> Result<FlagCohort> {
    let gone = crate::subtraction::retired_by(key);
    let value = crate::board_sessions::success_features(map, gone)?;
    let value = value.as_ref();
    let used = match gone {
        Some(g) => format!("feature IS NOT NULL AND feature <> {}", crate::lit(g)?),
        None => "feature IS NOT NULL".to_owned(),
    };
    // `key` is restricted to [a-z0-9_-], so it is safe inside the literal.
    let has = format!(
        "max(CASE WHEN strpos(concat(',', coalesce(flags, ''), ','), ',{key},') > 0 THEN 1 ELSE 0 END)"
    );
    let sql = format!(
        "SELECT has, count(DISTINCT uid) AS users, count(*) AS sessions, \
         avg(CASE WHEN n > 1 THEN secs END) AS avg_secs, avg(CAST(tasks AS DOUBLE)) AS tps, stddev(CAST(tasks AS DOUBLE)) AS tps_sd, \
         avg(CASE WHEN errors > 0 THEN 1.0 ELSE 0.0 END) AS err, \
         sum(CASE WHEN tasks > 0 THEN 1 ELSE 0 END) AS with_task \
         FROM (SELECT session_id, {SESSION_USER} AS uid, \
               {has} AS has, \
               count(*) AS n, date_part('epoch', max(timestamp)) - date_part('epoch', min(timestamp)) AS secs, \
               sum({ERROR_COUNT}) AS errors, \
               sum(CASE WHEN {used} THEN 1 ELSE 0 END) AS tasks \
               FROM {src} WHERE {w} AND session_id IS NOT NULL GROUP BY session_id) s GROUP BY has"
    );
    // Task completion per side (D-165): one task per session and feature
    // with a success event, on the side of its session.
    let completion_sql = value.map(|(keys, task)| {
        format!(
            "WITH sh AS (SELECT session_id, {has} AS has FROM {src} \
               WHERE {w} AND session_id IS NOT NULL GROUP BY session_id), \
             t AS (SELECT session_id, feature, sum(CASE WHEN {task} THEN 1 ELSE 0 END) AS ok \
               FROM {src} WHERE {w} AND session_id IS NOT NULL AND feature IN ({keys}) \
               GROUP BY session_id, feature) \
             SELECT sh.has AS has, count(*) AS started, \
             sum(CASE WHEN t.ok > 0 THEN 1 ELSE 0 END) AS completed \
             FROM t JOIN sh ON t.session_id = sh.session_id GROUP BY sh.has"
        )
    });
    let completion = async {
        match &completion_sql {
            Some(sql) => q.sql(project, sql).await.map(Some),
            None => Ok(None),
        }
    };
    let (res, completion) = futures::join!(q.sql(project, &sql), completion);
    let (res, completion) = (res?, completion?);
    let mut c = FlagCohort {
        flag: key.to_owned(),
        with: CohortStats::default(),
        without: CohortStats::default(),
        p_errors: None,
        p_tasks: None,
        p_value: None,
    };
    for r in res.rows {
        let stats = CohortStats {
            users: int(&r, "users"),
            sessions: int(&r, "sessions"),
            avg_secs: r.get("avg_secs").and_then(Value::as_f64).unwrap_or(0.0),
            tasks_per_session: r.get("tps").and_then(Value::as_f64).unwrap_or(0.0),
            error_rate: r.get("err").and_then(Value::as_f64).unwrap_or(0.0),
            tasks_sd: r.get("tps_sd").and_then(Value::as_f64).unwrap_or(0.0),
            value: TaskValue::new(int(&r, "sessions"), int(&r, "with_task"), false),
        };
        if int(&r, "has") == 1 {
            c.with = stats
        } else {
            c.without = stats
        }
    }
    if let Some(done) = completion {
        for side in [&mut c.with, &mut c.without] {
            side.value = TaskValue::new(0, 0, true);
        }
        for r in done.rows {
            let v = TaskValue::new(int(&r, "started"), int(&r, "completed"), true);
            if int(&r, "has") == 1 {
                c.with.value = v
            } else {
                c.without.value = v
            }
        }
    }
    let (w, o) = (&c.with, &c.without);
    c.p_value = match (w.value.rate, o.value.rate) {
        (Some(a), Some(b)) => crate::stats::two_proportions(a, w.value.started, b, o.value.started),
        _ => None,
    };
    c.p_errors = crate::stats::two_proportions(w.error_rate, w.sessions, o.error_rate, o.sessions);
    c.p_tasks = crate::stats::two_means(
        w.tasks_per_session,
        w.tasks_sd,
        w.sessions,
        o.tasks_per_session,
        o.tasks_sd,
        o.sessions,
    );
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn side(tps: f64, started: i64, completed: i64) -> CohortStats {
        CohortStats {
            users: 200,
            sessions: 1_000,
            tasks_per_session: tps,
            value: TaskValue::new(started, completed, true),
            ..CohortStats::default()
        }
    }

    fn cohort(with: CohortStats, without: CohortStats) -> FlagCohort {
        let p_value = crate::stats::two_proportions(
            with.value.rate.unwrap_or(0.0),
            with.value.started,
            without.value.rate.unwrap_or(0.0),
            without.value.started,
        );
        FlagCohort {
            flag: "new-nav".into(),
            with,
            without,
            p_errors: None,
            p_tasks: Some(0.0001),
            p_value,
        }
    }

    /// A flag wins on the value number (D-165), not on tasks per session:
    /// more tasks per session with the same completion is no win, more
    /// completed tasks with fewer per session is one.
    #[test]
    fn a_flag_wins_on_task_completion_not_on_tasks_per_session() {
        let busier = cohort(side(3.0, 800, 400), side(2.0, 800, 400));
        assert!(flag_cards(&[busier]).iter().all(|c| c.kind != "flag_win"));
        let better = cohort(side(1.5, 800, 600), side(2.0, 800, 400));
        assert!(flag_cards(&[better]).iter().any(|c| c.kind == "flag_win"));
    }
}
