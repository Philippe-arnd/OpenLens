//! Flag cohorts: the sessions of each flag against the rest, for the flags
//! page (#704). Moved out of
//! `insights.rs` as is (file length, #307).

use super::*;
use crate::ERROR_COUNT;
use crate::population::per_day;
use crate::verdict_read::SESSION_USER;
use openlens_featuremap::FeatureMap;

/// Flags compared at most.
const FLAGS: usize = 5;
/// Days the flags are compared over.
const FLAG_DAYS: i64 = 30;
/// Names read at most: those that are no flag of ours are left out after.
const NAMES: usize = 200;

/// Compare the sessions of each flag with the rest: the [`FLAGS`] seen last,
/// by day, then those with the most events. By name in the answer.
pub(crate) async fn flag_cohorts(
    q: &QueryEngine,
    project: &str,
    src: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
) -> Result<Vec<FlagCohort>> {
    let q = &q.with_params(&f.params()?);
    let w = f.clause(FLAG_DAYS)?;
    let seen = q
        .sql(
            project,
            &format!(
                "SELECT flag, max(day) AS seen, sum(n) AS uses FROM \
                 (SELECT unnest(string_to_array(flags, ',')) AS flag, day, n FROM \
                  (SELECT flags, max(date) AS day, count(*) AS n FROM {src} \
                   WHERE {w} AND flags IS NOT NULL GROUP BY flags) AS s) AS u \
                 GROUP BY flag ORDER BY seen DESC, uses DESC, flag LIMIT {NAMES}"
            ),
        )
        .await?;
    let mut keys: Vec<String> = seen
        .rows
        .iter()
        .filter_map(|r| text(r, "flag"))
        .filter(|k| valid_flag(k))
        .take(FLAGS)
        .collect();
    keys.sort();
    let runs = keys
        .iter()
        .map(|key| cohort_of(q, project, src, &w, key, map));
    futures::future::join_all(runs).await.into_iter().collect()
}

/// The sessions with `key` on against the others, within `w`: all
/// sessions, visitors' included, and how many users they hold (#1170,
/// D-195). `key` must
/// have passed [`valid_flag`]. The value number is task completion over
/// the features of `map` with a success event
/// ([`crate::board_sessions::success_features`]), else the share of
/// sessions with a feature use (D-165). A retirement flag
/// (`retire-<feature>`, #1082, D-176) leaves the feature it hides out of
/// both, on both sides: hiding it is not a task left undone. A session
/// still open counts for no task yet, on either side (D-252).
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
    let still = crate::session_over::still("timestamp", chrono::Utc::now());
    // `key` is restricted to [a-z0-9_-], so it is safe inside the literal.
    let has = format!(
        "max(CASE WHEN strpos(concat(',', coalesce(flags, ''), ','), ',{key},') > 0 THEN 1 ELSE 0 END)"
    );
    let sql = format!(
        "SELECT has, {users} AS users, count(*) AS sessions, \
         avg(CASE WHEN n > 1 THEN secs END) AS avg_secs, avg(CAST(tasks AS DOUBLE)) AS tps, stddev(CAST(tasks AS DOUBLE)) AS tps_sd, \
         avg(CASE WHEN errors > 0 THEN 1.0 ELSE 0.0 END) AS err, \
         sum(CASE WHEN still = 0 THEN 1 ELSE 0 END) AS ended, \
         sum(CASE WHEN tasks > 0 AND still = 0 THEN 1 ELSE 0 END) AS with_task \
         FROM (SELECT session_id, on_day({SESSION_USER}, min(timestamp)) AS uid, \
               {has} AS has, \
               count(*) AS n, date_part('epoch', max(timestamp)) - date_part('epoch', min(timestamp)) AS secs, \
               sum({ERROR_COUNT}) AS errors, \
               sum(CASE WHEN {used} THEN 1 ELSE 0 END) AS tasks, {still} AS still \
               FROM {src} WHERE {w} AND session_id IS NOT NULL GROUP BY session_id) s GROUP BY has",
        users = per_day("count(DISTINCT uid)", Span::days(FLAG_DAYS)),
    );
    // Task completion per side (D-165): one task per session and feature
    // with a success event, on the side of its session.
    let completion_sql = value.map(|(declared, task)| {
        format!(
            "WITH sh AS (SELECT session_id, {has} AS has FROM {src} \
               WHERE {w} AND session_id IS NOT NULL GROUP BY session_id), \
             t AS (SELECT session_id, feature, sum(CASE WHEN {task} THEN 1 ELSE 0 END) AS ok \
               FROM {src} WHERE {w} AND session_id IS NOT NULL AND {declared} \
               GROUP BY session_id, feature HAVING {still} = 0) \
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
            value: TaskValue::new(int(&r, "ended"), int(&r, "with_task"), false),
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
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::whole::tests::{engine, event};

    /// Flags that nobody has any more take no place, whatever their name and
    /// however many were on together.
    #[tokio::test]
    async fn the_flags_in_use_are_compared_first() {
        let mut all = Vec::new();
        let mut on = |session: String, ago: i64, flags: String| {
            let mut e = event("ann", &session, "$pageview");
            e.timestamp -= chrono::Duration::days(ago);
            e.flags = Some(flags);
            all.push(e);
        };
        for i in 0..12 {
            on(format!("old-{i}"), 20, format!("a-old-{i},b-old-{}", i * 7));
        }
        on("now-1".into(), 0, "y-new,Not Ours".into());
        on("now-2".into(), 0, "z-new,y-new".into());
        let (_dir, q) = engine(&all, 10_000);
        let f = Filters::default();
        let found = flag_cohorts(&q, "p", "events", None, &f).await.unwrap();
        let flags: Vec<&str> = found.iter().map(|c| c.flag.as_str()).collect();
        assert_eq!(flags.len(), FLAGS, "{flags:?}");
        assert!(flags.ends_with(&["y-new", "z-new"]), "{flags:?}");
        let of = |flag: &str| found.iter().find(|c| c.flag == flag).unwrap();
        assert!(of("y-new").with.sessions > of("z-new").with.sessions);
    }
}
