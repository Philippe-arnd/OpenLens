//! Where the board's sessions block and releases table read from (#498,
//! D-047): both count sessions, so a closed day can come from its
//! `session_day` rows (D-041) instead of its events.
//!
//! Each block reads one row per session, person, release and UTC day,
//! with the session's first and last time, interactions, errors and tasks
//! on that day: `session_day` for a day chosen as the people blocks choose
//! theirs ([`board_people::split`]), the events, grouped the same way, for
//! every other day. A session is then re-assembled across days (and
//! across both sources) before it is counted, so a session crossing
//! midnight is still one session.
//!
//! A session still open counts for no task (D-252, [`still`]): it stays in
//! the sessions, bounces and errors, and joins the completion 30 minutes
//! after its last event. A rolled day is closed, so its rows are never
//! those of an open session's last events: these come from the events.

use chrono::{DateTime, NaiveDate, Utc};

use super::*;
use crate::session_over::still;
use crate::verdict_read::SESSION_USER;

/// The board's per-session-day rows: which days come from the rollup, and
/// how to read the rest from the events.
pub(crate) struct SessionRows<'a> {
    /// The board's event source: the events, with the map's roles and features.
    pub src: &'a str,
    /// The canonical role of a raw `role`: the map's lookup, or `role`.
    pub role: String,
    /// Whether an event is a completed task, on the board's source.
    pub task: &'a str,
    /// Closed days whose `session_day` rows were rolled with the map in
    /// force, oldest first.
    pub rolled: Vec<NaiveDate>,
    /// The board's clock: windows and days are cut at this instant.
    pub now: DateTime<Utc>,
    /// Task completion (D-165), when the map declares success events.
    pub completion: Option<Completion>,
}

/// What task completion reads (#1034, D-165): one row per session,
/// release and feature with a success event, with that feature's success
/// events (`ok`). `session_feature_day` (D-054) for a closed day chosen as
/// the people blocks choose theirs, the events grouped the same way for
/// the others.
pub(crate) struct Completion {
    /// The features with a success event, as SQL literals: `'a', 'b'`.
    pub features: String,
    /// Closed days whose `session_feature_day` rows were rolled with the
    /// map in force.
    pub rolled: Vec<NaiveDate>,
}

impl SessionRows<'_> {
    /// Per session, release and feature with a success event over `span`:
    /// `session_id`, `release`, `feature`, `ok` (its success events that
    /// day) and `still` (1 when it may still go on). None without success
    /// events.
    fn completion_rows(&self, f: &Filters, span: Span) -> Result<Option<String>> {
        let Some(c) = &self.completion else {
            return Ok(None);
        };
        let (skip, rolled) = board_people::split_span(&c.rolled, self.now, span, f, &self.role);
        let mut rows = format!(
            "SELECT session_id, release, feature, sum(CASE WHEN {task} THEN 1 ELSE 0 END) AS ok, \
             {still} AS still \
             FROM {src} WHERE {w}{skip} AND session_id IS NOT NULL AND feature IN ({keys}) \
             GROUP BY session_id, release, feature, date",
            still = still("timestamp", self.now),
            task = self.task,
            src = self.src,
            w = f.clause_span(span, self.now)?,
            keys = c.features,
        );
        if let Some(w) = rolled {
            rows.push_str(&format!(
                " UNION ALL SELECT session_id, release, feature, successes AS ok, 0 AS still \
                 FROM session_feature_day WHERE {w} AND feature IN ({keys})",
                keys = c.features,
            ));
        }
        Ok(Some(format!("({rows}) AS fr")))
    }

    /// A table of per-session-day rows for the filters `f` over the span
    /// `span`: `session_id`, `distinct_id`, `release`, `first_ts`,
    /// `last_ts`, `n` (interactions), `errors` and `tasks`.
    pub(crate) fn rows(&self, f: &Filters, span: Span) -> Result<String> {
        let (skip, rolled) = board_people::split_span(&self.rolled, self.now, span, f, &self.role);
        let events = format!(
            "SELECT session_id, distinct_id, release, min(timestamp) AS first_ts, \
             max(timestamp) AS last_ts, sum(CASE WHEN {INTERACTION} THEN 1 ELSE 0 END) AS n, \
             sum({ERROR_COUNT}) AS errors, \
             sum(CASE WHEN {task} THEN 1 ELSE 0 END) AS tasks \
             FROM {src} WHERE {w}{skip} AND session_id IS NOT NULL \
             GROUP BY session_id, distinct_id, release, date",
            task = self.task,
            src = self.src,
            w = f.clause_span(span, self.now)?,
        );
        let Some(w) = rolled else {
            return Ok(format!("({events}) AS d"));
        };
        Ok(format!(
            "({events} UNION ALL SELECT session_id, person AS distinct_id, release, first_ts, \
             last_ts, interactions AS n, errors, tasks FROM session_day WHERE {w}) AS d"
        ))
    }

    /// The sessions block over `span` (7 days, or the release window and
    /// its comparison, D-055): per session (by `session_id` alone), its
    /// first person, its day in the reader's zone, its interactions,
    /// length, errors and tasks.
    pub(crate) fn sessions_sql(&self, f: &Filters, span: Span) -> Result<String> {
        // The day of the session's first event, in the reader's zone:
        // exact from `first_ts` in any zone (D-041).
        let day = format!(
            "CAST(CAST({} AS DATE) AS VARCHAR)",
            f.local("min(first_ts)")?
        );
        let sessions = format!(
            "SELECT count(*) AS sessions, \
             avg(CASE WHEN n > 1 THEN secs END) AS avg_secs, \
             avg(CASE WHEN n <= 1 THEN 1.0 ELSE 0.0 END) AS bounce_rate, \
             avg(CASE WHEN errors > 0 THEN 1.0 ELSE 0.0 END) AS error_rate, \
             sum(tasks) AS tasks, sum(CASE WHEN still = 0 THEN 1 ELSE 0 END) AS ended, \
             sum(CASE WHEN tasks > 0 AND still = 0 THEN 1 ELSE 0 END) AS with_task, \
             count(DISTINCT concat(uid, '|', day)) AS user_days \
             FROM (SELECT session_id, min(distinct_id) AS uid, {day} AS day, sum(n) AS n, \
                   date_part('epoch', max(last_ts)) - date_part('epoch', min(first_ts)) AS secs, \
                   sum(errors) AS errors, sum(tasks) AS tasks, {still} AS still \
                   FROM {rows} GROUP BY session_id) s",
            rows = self.rows(f, span)?,
            still = still("last_ts", self.now),
        );
        // Task completion (D-165): one more aggregate row beside it, a
        // session crossing midnight being one task per feature.
        Ok(match self.completion_rows(f, span)? {
            None => sessions,
            Some(fr) => format!(
                "SELECT a.*, c.started, coalesce(c.completed, 0) AS completed FROM ({sessions}) a CROSS JOIN \
                 (SELECT count(*) AS started, sum(CASE WHEN ok > 0 THEN 1 ELSE 0 END) AS completed \
                  FROM (SELECT session_id, feature, sum(ok) AS ok FROM {fr} \
                        GROUP BY session_id, feature HAVING max(still) = 0) t) c"
            ),
        })
    }

    /// The sessions block per day over `span` (#1059): per day of the
    /// reader's zone (a session's first event), its sessions, those with
    /// an error, those that are over and those of them with a completed
    /// task, and the tasks started and completed when the map declares
    /// success events (D-165), for the board's daily curves.
    pub(crate) fn daily_sql(&self, f: &Filters, span: Span) -> Result<String> {
        let day = format!(
            "CAST(CAST({} AS DATE) AS VARCHAR)",
            f.local("min(first_ts)")?
        );
        let s = format!(
            "SELECT session_id, {day} AS day, sum(errors) AS errors, sum(tasks) AS tasks, \
             {still} AS still FROM {rows} GROUP BY session_id",
            rows = self.rows(f, span)?,
            still = still("last_ts", self.now),
        );
        let counts = "count(*) AS sessions, sum(CASE WHEN s.errors > 0 THEN 1 ELSE 0 END) AS errored, \
             sum(CASE WHEN s.still = 0 THEN 1 ELSE 0 END) AS ended, \
             sum(CASE WHEN s.tasks > 0 AND s.still = 0 THEN 1 ELSE 0 END) AS with_task";
        Ok(match self.completion_rows(f, span)? {
            None => format!("SELECT s.day AS date, {counts} FROM ({s}) s GROUP BY s.day"),
            Some(fr) => format!(
                "SELECT s.day AS date, {counts}, coalesce(sum(c.started), 0) AS started, \
                 coalesce(sum(c.completed), 0) AS completed FROM ({s}) s LEFT JOIN \
                 (SELECT session_id, count(*) AS started, sum(CASE WHEN ok > 0 THEN 1 ELSE 0 END) AS completed \
                  FROM (SELECT session_id, feature, sum(ok) AS ok FROM {fr} GROUP BY session_id, feature \
                        HAVING max(still) = 0) t \
                  GROUP BY session_id) c ON s.session_id = c.session_id GROUP BY s.day"
            ),
        })
    }

    /// The releases table over 90 days, whatever the release filter: per
    /// release and session: users as the release verdict counts them, and
    /// every visitor beside them (#1169, D-194).
    pub(crate) fn releases_sql(&self, f: &Filters) -> Result<String> {
        let any_release = Filters {
            release: None,
            ..f.clone()
        };
        let releases = format!(
            "SELECT release, CAST(min(first) AS VARCHAR) AS first_seen, min(first) AS first_at, \
             count(DISTINCT uid) AS users, count(DISTINCT vid) AS visitors, \
             count(*) AS sessions, avg(CASE WHEN n > 1 THEN secs END) AS avg_secs, \
             avg(CASE WHEN n <= 1 THEN 1.0 ELSE 0.0 END) AS bounce_rate, \
             avg(CASE WHEN errors > 0 THEN 1.0 ELSE 0.0 END) AS error_rate, \
             avg(CAST(tasks AS DOUBLE)) AS tasks_per_session, \
             sum(CASE WHEN still = 0 THEN 1 ELSE 0 END) AS ended, \
             sum(CASE WHEN tasks > 0 AND still = 0 THEN 1 ELSE 0 END) AS with_task \
             FROM (SELECT release, session_id, {SESSION_USER} AS uid, \
                   min(CASE WHEN {NOT_SERVER} THEN distinct_id END) AS vid, min(first_ts) AS first, \
                   sum(n) AS n, \
                   date_part('epoch', max(last_ts)) - date_part('epoch', min(first_ts)) AS secs, \
                   sum(errors) AS errors, sum(tasks) AS tasks, {still} AS still \
                   FROM {rows} WHERE release IS NOT NULL GROUP BY release, session_id) s \
             GROUP BY release ORDER BY min(first) DESC LIMIT 5",
            rows = self.rows(&any_release, Span::days(90))?,
            still = still("last_ts", self.now),
        );
        // Task completion per release (D-165), over the same 90 days.
        Ok(match self.completion_rows(&any_release, Span::days(90))? {
            None => releases,
            Some(fr) => format!(
                "SELECT a.*, coalesce(c.started, 0) AS started, coalesce(c.completed, 0) AS completed \
                 FROM ({releases}) a LEFT JOIN \
                 (SELECT release, count(*) AS started, \
                         sum(CASE WHEN ok > 0 THEN 1 ELSE 0 END) AS completed \
                  FROM (SELECT release, session_id, feature, sum(ok) AS ok FROM {fr} \
                        WHERE release IS NOT NULL GROUP BY release, session_id, feature \
                        HAVING max(still) = 0) t \
                  GROUP BY release) c ON a.release = c.release \
                 ORDER BY a.first_at DESC"
            ),
        })
    }
}

/// The features with a success event as SQL literals (`'a', 'b'`) and the
/// test of a success event (`event IN (…)`), for task completion (D-165);
/// none when the map declares no success event. Feature `skip` is left
/// out: the cohorts of a retirement flag leave the feature it hides out
/// (#1082, D-176).
pub(crate) fn success_features(
    map: Option<&openlens_featuremap::FeatureMap>,
    skip: Option<&str>,
) -> Result<Option<(String, String)>> {
    let Some(m) = map else {
        return Ok(None);
    };
    let (mut keys, mut events) = (Vec::new(), Vec::new());
    for x in m.features.iter().filter(|x| Some(x.key.as_str()) != skip) {
        if let Some(ev) = &x.success {
            keys.push(lit(&x.key)?);
            events.push(lit(ev)?);
        }
    }
    Ok((!keys.is_empty()).then(|| (keys.join(", "), format!("event IN ({})", events.join(", ")))))
}

/// A table of the first use of each feature in each session over the last
/// `days` days, for the filters `f` (#452, D-059): `session_id`,
/// `distinct_id`, `feature` and `first_ts`. A closed day comes from
/// `session_feature_day` (D-054) when it is in `rolled` (chosen as the
/// people blocks choose theirs, [`board_people::split`]), every other day
/// from the events grouped the same way; a session crossing midnight is
/// put back together (`min(first_ts)`). Events without a feature or a
/// session have no row, as in the rollup.
pub(crate) fn feature_rows(
    src: &str,
    role: &str,
    rolled: &[NaiveDate],
    now: DateTime<Utc>,
    f: &Filters,
    days: i64,
) -> Result<String> {
    feature_rows_of(src, role, rolled, now, f, days, None)
}

/// [`feature_rows`] for the people `who` only (a `SELECT distinct_id …`),
/// filtered before grouping, on the events and the rollup alike (#748).
pub(crate) fn feature_rows_of(
    src: &str,
    role: &str,
    rolled: &[NaiveDate],
    now: DateTime<Utc>,
    f: &Filters,
    days: i64,
    who: Option<&str>,
) -> Result<String> {
    let (skip, rolled) = board_people::split(rolled, now, days, f, role);
    let (only, only_person) = who.map_or_else(
        || (String::new(), String::new()),
        |w| {
            (
                format!(" AND distinct_id IN ({w})"),
                format!(" AND person IN ({w})"),
            )
        },
    );
    let mut rows = format!(
        "SELECT session_id, distinct_id, feature, min(timestamp) AS first_ts \
         FROM {src} WHERE {w}{skip}{only} AND session_id IS NOT NULL AND feature IS NOT NULL \
         GROUP BY session_id, distinct_id, feature, date",
        w = f.clause_at(days, now)?,
    );
    if let Some(w) = rolled {
        rows.push_str(&format!(
            " UNION ALL SELECT session_id, person AS distinct_id, feature, first_ts \
             FROM session_feature_day WHERE {w}{only_person}"
        ));
    }
    Ok(format!(
        "(SELECT session_id, distinct_id, feature, min(first_ts) AS first_ts \
         FROM ({rows}) r GROUP BY session_id, distinct_id, feature) AS sf"
    ))
}
