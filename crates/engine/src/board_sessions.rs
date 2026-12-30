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
use crate::keylist::among;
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
    /// Whether `feature` has a success event, in SQL.
    pub features: String,
    /// Closed days whose `session_feature_day` rows were rolled with the
    /// map in force.
    pub rolled: Vec<NaiveDate>,
}

/// Whether an event is a completed task, in SQL: a success event of the map
/// ([`success_features`]), or any feature use when it declares none.
pub(crate) fn task_of(success: Option<&(String, String)>) -> &str {
    success.map_or("feature IS NOT NULL", |(_, event)| event.as_str())
}

impl<'a> SessionRows<'a> {
    /// The rows of a board at `now`, from `src`: `success` is what
    /// [`success_features`] says of its map, `rolled` the closed days read
    /// from `session_day`, then those read from `session_feature_day`.
    ///
    /// Task completion (D-165) reads the features with a success event;
    /// without them, the value is the share of sessions with a task.
    pub(crate) fn of(
        src: &'a str,
        role: String,
        success: Option<&'a (String, String)>,
        (rolled, rolled_features): (Vec<NaiveDate>, Vec<NaiveDate>),
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            src,
            role,
            task: task_of(success),
            rolled,
            now,
            completion: success.map(|(features, _)| Completion {
                features: features.clone(),
                rolled: rolled_features,
            }),
        }
    }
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
             FROM {src} WHERE {w}{skip} AND session_id IS NOT NULL AND {declared} \
             GROUP BY session_id, release, feature, date",
            still = still("timestamp", self.now),
            task = self.task,
            src = self.src,
            w = f.clause_span(span, self.now)?,
            declared = c.features,
        );
        if let Some(w) = rolled {
            rows.push_str(&format!(
                " UNION ALL SELECT session_id, release, feature, successes AS ok, 0 AS still \
                 FROM session_feature_day WHERE {w} AND {declared}",
                declared = c.features,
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
             FROM (SELECT session_id, on_day(min(distinct_id), min(first_ts)) AS uid, \
                   {day} AS day, sum(n) AS n, \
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

    /// The releases table: the 5 latest releases over 90 days, whatever the
    /// release filter, latest first. Per release and session: users as the
    /// release verdict counts them, and every visitor beside them (#1169,
    /// D-194).
    ///
    /// Which releases they are is read first, from one column. The table then
    /// reads the days since the oldest of them, not 90 days of sessions
    /// (D-267).
    pub(crate) async fn releases(
        &self,
        q: &QueryEngine,
        project: &str,
        f: &Filters,
    ) -> Result<Vec<Map<String, Value>>> {
        let f = Filters {
            release: None,
            ..f.clone()
        };
        let all = Span::days(90);
        let latest = q.sql(project, &self.latest_sql(&f, all)?).await?.rows;
        let Some(oldest) = latest.last() else {
            return Ok(Vec::new());
        };
        // From the midnight before its first session: that day comes from
        // the rollup as well.
        let since = DateTime::<Utc>::from_timestamp(float(oldest, "first") as i64, 0)
            .map(|t| t.date_naive().and_time(chrono::NaiveTime::MIN).and_utc());
        let start = since.map_or(all.start, |t| {
            crate::board_window::whole_seconds_up(self.now - t).clamp(0, all.start)
        });
        let table = self.releases_sql(&f, Span { start, end: 0 })?;
        let mut rows = q.sql(project, &table).await?.rows;
        // Older releases still in use on these days are not in the table.
        rows.retain(|r| latest.iter().any(|l| l.get("release") == r.get("release")));
        Ok(rows)
    }

    /// The 5 latest releases with a session over `span`, latest first:
    /// `release` and `first`, its first event in seconds since 1970.
    pub(crate) fn latest_sql(&self, f: &Filters, span: Span) -> Result<String> {
        let (skip, rolled) = board_people::split_span(&self.rolled, self.now, span, f, &self.role);
        let mut seen = format!(
            "SELECT release, min(timestamp) AS first_ts FROM {src} \
             WHERE {w}{skip} AND session_id IS NOT NULL AND release IS NOT NULL GROUP BY release",
            src = self.src,
            w = f.clause_span(span, self.now)?,
        );
        if let Some(w) = rolled {
            seen.push_str(&format!(
                " UNION ALL SELECT release, min(first_ts) AS first_ts FROM session_day \
                 WHERE {w} AND release IS NOT NULL GROUP BY release"
            ));
        }
        Ok(format!(
            "SELECT release, date_part('epoch', min(first_ts)) AS first FROM ({seen}) AS seen \
             GROUP BY release ORDER BY min(first_ts) DESC, release LIMIT 5"
        ))
    }

    /// The numbers of every release with a session over `span`, latest
    /// first.
    ///
    /// A session is put on one row, then the sessions of each person on one
    /// row, before anything is counted per release: these groupings go to
    /// disk when memory runs short. The people that a `count(DISTINCT …)`
    /// holds for one release have to fit in it, and those of a large app did
    /// not (D-267). A session has a user and a visitor, who may differ, so it
    /// goes through twice: once for each, and the numbers that are not
    /// people are taken from the visitor's side.
    fn releases_sql(&self, f: &Filters, span: Span) -> Result<String> {
        let sessions = format!(
            "SELECT release, {SESSION_USER} AS uid, \
             min(CASE WHEN {NOT_SERVER} THEN distinct_id END) AS vid, min(first_ts) AS first, \
             sum(n) AS n, \
             date_part('epoch', max(last_ts)) - date_part('epoch', min(first_ts)) AS secs, \
             sum(errors) AS errors, sum(tasks) AS tasks, {still} AS still \
             FROM {rows} WHERE release IS NOT NULL GROUP BY release, session_id",
            rows = self.rows(f, span)?,
            still = still("last_ts", self.now),
        );
        let people = format!(
            "SELECT release, as_user, person, min(first) AS first, max(first) AS last, \
             count(*) AS sessions, \
             sum(CASE WHEN n > 1 THEN secs END) AS secs, \
             sum(CASE WHEN n > 1 THEN 1 ELSE 0 END) AS stayed, \
             sum(CASE WHEN n <= 1 THEN 1 ELSE 0 END) AS bounced, \
             sum(CASE WHEN errors > 0 THEN 1 ELSE 0 END) AS errored, sum(tasks) AS tasks, \
             sum(CASE WHEN still = 0 THEN 1 ELSE 0 END) AS ended, \
             sum(CASE WHEN tasks > 0 AND still = 0 THEN 1 ELSE 0 END) AS with_task FROM \
             (SELECT release, as_user, \
              on_day(CASE WHEN as_user = 1 THEN uid ELSE vid END, first) AS person, \
              first, n, secs, errors, tasks, still FROM \
              (SELECT release, uid, vid, first, n, secs, errors, tasks, still, \
               unnest(make_array(0, 1)) AS as_user FROM ({sessions}) AS s) AS twice) AS p \
             GROUP BY release, as_user, person"
        );
        let once = |x: &str| format!("sum(CASE WHEN as_user = 0 THEN {x} END)");
        let share = |x: &str| format!("CAST({} AS DOUBLE) / {}", once(x), once("sessions"));
        // With anonymous users, the average of the days the release was in
        // use (D-322).
        let (first, last) = ("min(first)", "max(last)");
        let releases = format!(
            "SELECT release, CAST(min(first) AS VARCHAR) AS first_seen, min(first) AS first_at, \
             {users} AS users, {visitors} AS visitors, {sessions} AS sessions, \
             {secs} / nullif({stayed}, 0) AS avg_secs, {bounced} AS bounce_rate, \
             {errored} AS error_rate, {tasks} AS tasks_per_session, {ended} AS ended, \
             {with_task} AS with_task FROM ({people}) AS p \
             GROUP BY release ORDER BY min(first) DESC, release",
            users = crate::population::per_day_between(
                "count(CASE WHEN as_user = 1 THEN person END)",
                first,
                last
            ),
            visitors = crate::population::all_per_day_between(
                "count(CASE WHEN as_user = 0 THEN person END)",
                first,
                last
            ),
            sessions = once("sessions"),
            secs = once("secs"),
            stayed = once("stayed"),
            bounced = share("bounced"),
            errored = share("errored"),
            tasks = share("tasks"),
            ended = once("ended"),
            with_task = once("with_task"),
        );
        // Task completion per release (D-165), over the same days.
        Ok(match self.completion_rows(f, span)? {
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
                 ORDER BY a.first_at DESC, a.release"
            ),
        })
    }
}

/// The tests, in SQL, of a feature with a success event (`feature IN (…)`)
/// and of a success event (`event IN (…)`), for task completion (D-165);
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
    let (keys, events): (Vec<&str>, Vec<&str>) = m
        .features
        .iter()
        .filter(|x| Some(x.key.as_str()) != skip)
        .filter_map(|x| Some((x.key.as_str(), x.success.as_deref()?)))
        .unzip();
    if keys.is_empty() {
        return Ok(None);
    }
    Ok(Some((among("feature", keys)?, among("event", events)?)))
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

/// [`feature_rows`] for the people `who` only (a `SELECT on_day(distinct_id,
/// …) …`), filtered before grouping, on the events and the rollup alike
/// (#748).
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
                format!(" AND on_day(distinct_id, timestamp) IN ({w})"),
                format!(" AND on_day(person, first_ts) IN ({w})"),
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
