//! Event rows, breakdowns and the live view. Moved out of lib.rs as is (#307).

use super::*;
use crate::population::{
    ONE_DAY, all_per_day, all_per_day_between, per_day, per_day_between, user_days,
};

/// One row of the recent-events view.
#[derive(Debug, Clone, Serialize)]
pub struct EventRow {
    /// When.
    pub timestamp: String,
    /// Its id: where the next page starts ([`EventQuery::before_id`]).
    /// Empty in [`person_events`], which has no pages.
    #[serde(skip)]
    pub uuid: String,
    /// Event name.
    pub event: String,
    /// User.
    pub distinct_id: String,
    /// Raw role.
    pub role: Option<String>,
    /// Page path.
    pub path: Option<String>,
    /// Feature.
    pub feature: Option<String>,
    /// Release.
    pub release: Option<String>,
    /// Session (links to its replay).
    pub session_id: Option<String>,
    /// The browser the page views of its session name (#1402): in the event
    /// list only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser: Option<String>,
}

/// One value of a KPI breakdown.
#[derive(Debug, Clone, Serialize)]
pub struct BreakdownRow {
    /// The role, account, plan, page or feature (`null` when unset).
    pub value: Option<String>,
    /// Distinct users, last 30 days (identified people, else every
    /// visitor, D-191).
    pub users: i64,
    /// Everyone, users and anonymous visitors, last 30 days (#1168, D-193).
    pub all_visitors: i64,
    /// Distinct sessions.
    pub sessions: i64,
    /// Events.
    pub events: i64,
    /// Feature uses, not the completed tasks of the KPIs.
    pub tasks: i64,
    /// Error events.
    pub errors: i64,
}

/// KPIs split by one dimension (`role`, `account`, `plan`, `page` or
/// `feature`), last 30 days, most users first (at most 50 values). Roles
/// are the role each event was sent with ("role at event time").
pub async fn breakdown(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    by: &str,
) -> Result<Vec<BreakdownRow>> {
    let q = &q.with_params(&f.params()?);
    let col = match by {
        "role" => "role",
        "account" => "account",
        "plan" => "plan",
        "page" => "path",
        "feature" => "feature",
        "environment" => "environment",
        "release" => "release",
        // Audience (#225), from page views (other events carry none).
        "country" => "regexp_match(properties, '\"\\$country\":\"([A-Z]{2})\"')[1]",
        "device" => "regexp_match(properties, '\"\\$device\":\"([a-z]+)\"')[1]",
        "browser" => "regexp_match(properties, '\"\\$browser\":\"([A-Za-z ]+)\"')[1]",
        "os" => "regexp_match(properties, '\"\\$os\":\"([A-Za-z]+)\"')[1]",
        "channel" => "regexp_match(properties, '\"\\$channel\":\"([a-z]+)\"')[1]",
        _ => return Err(EngineError::InvalidFilter("by")),
    };
    let src = source(map);
    let mut w = f.clause(30)?;
    // By environment: every environment, side by side.
    if col == "environment" {
        // The clause binds it as `$env` (#310).
        w = w.replacen(" AND environment = $env", "", 1);
    }
    // A release is measured over its own days, everything else over the 30.
    let (first, last, month) = ("min(timestamp)", "max(timestamp)", Span::days(30));
    let users = user_days("timestamp", "");
    let visitors =
        format!("count(DISTINCT CASE WHEN {NOT_SERVER} THEN on_day(distinct_id, timestamp) END)");
    let (users, visitors) = if col == "release" {
        (
            per_day_between(&users, first, last),
            all_per_day_between(&visitors, first, last),
        )
    } else {
        (per_day(&users, month), all_per_day(&visitors, month))
    };
    let sql = format!(
        "SELECT {col} AS value, {users} AS users, \
         {visitors} AS visitors, count(DISTINCT session_id) AS sessions, \
         count(*) AS events, sum(CASE WHEN feature IS NOT NULL THEN 1 ELSE 0 END) AS tasks, \
         sum({ERROR_COUNT}) AS errors \
         FROM {src} WHERE {w} GROUP BY {col} ORDER BY users DESC, visitors DESC, events DESC LIMIT 50"
    );
    Ok(q.sql(project, &sql)
        .await?
        .rows
        .iter()
        .map(|r| BreakdownRow {
            value: text(r, "value"),
            users: int(r, "users"),
            all_visitors: int(r, "visitors"),
            sessions: int(r, "sessions"),
            events: int(r, "events"),
            tasks: int(r, "tasks"),
            errors: int(r, "errors"),
        })
        .collect())
}

/// The points of [`Live::minutes`].
const MINUTES: i64 = 30;
/// For how long [`Live::today`] is given again before it is read again: the
/// page reloads every 10 seconds, and a day is more to read than 30 minutes.
const TODAY_KEPT: std::time::Duration = std::time::Duration::from_secs(60);
/// Features that [`Live::errors_by_feature`] names at most.
const ERROR_FEATURES: usize = 10;

/// Who was there in one minute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveMinute {
    /// Its start (Unix seconds), at a whole minute.
    pub start: i64,
    /// Distinct users.
    pub users: i64,
    /// Everyone, users and anonymous visitors.
    pub all_visitors: i64,
    /// It is over. The last one is not: more people can still come in it.
    pub over: bool,
}

/// Who came since midnight.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveToday {
    /// The day, `YYYY-MM-DD`, in the reader's time zone; of UTC once some
    /// users are measured anonymously (D-322).
    pub day: String,
    /// Distinct users.
    pub users: i64,
    /// Everyone, users and anonymous visitors.
    pub all_visitors: i64,
}

/// The errors of one feature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FeatureErrors {
    /// The feature; none for the errors on no feature.
    pub feature: Option<String>,
    /// Its errors.
    pub errors: i64,
    /// Distinct sessions that met one: a session can meet some on several
    /// features, so these do not add up.
    pub sessions: i64,
}

/// Who is using the app right now (#228): the users and all visitors of
/// the last 5 and 30 minutes (#1168, D-193), and over 30 minutes the
/// roles, releases, features, pages and errors, plus the latest events of
/// these 30 minutes. When nobody came in them, the latest of the last 24
/// hours, which say since when.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Live {
    /// Distinct users, last 5 minutes.
    pub users_5m: i64,
    /// Distinct users, last 30 minutes.
    pub users_30m: i64,
    /// Everyone, users and anonymous visitors, last 5 minutes.
    pub all_visitors_5m: i64,
    /// Everyone, users and anonymous visitors, last 30 minutes.
    pub all_visitors_30m: i64,
    /// Errors, last 30 minutes.
    pub errors_30m: i64,
    /// Distinct sessions with an error, last 30 minutes.
    pub error_sessions_30m: i64,
    /// The errors of the last 30 minutes per feature, those with the most
    /// sessions first (10 at most), then those on no feature.
    pub errors_by_feature: Vec<FeatureErrors>,
    /// Who was there in each of the last 30 minutes, the oldest first, with
    /// the current one. Somebody there for several minutes is in each of
    /// them: the sum is not a number of people.
    pub minutes: Vec<LiveMinute>,
    /// Who came today, at most a minute old; none when it cannot be read.
    pub today: Option<LiveToday>,
    /// (role, users, all visitors), last 30 minutes, most visitors first.
    pub roles: Vec<(String, i64, i64)>,
    /// (release, users, all visitors), last 30 minutes, most visitors first.
    pub releases: Vec<(String, i64, i64)>,
    /// (feature, users, all visitors), last 30 minutes, most visitors first.
    pub features: Vec<(String, i64, i64)>,
    /// (page, users, all visitors), last 30 minutes, most visitors first.
    pub pages: Vec<(String, i64, i64)>,
    /// The latest events of the 30 minutes, newest first; of the last 24
    /// hours when nobody came in the 30 minutes.
    pub events: Vec<EventRow>,
}

/// [`Live`] for a project (the environment and team filters apply).
pub async fn live(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
) -> Result<Live> {
    let q = &q.with_params(&f.params()?);
    let src = source(map);
    let half_hour = Span {
        start: 30 * 60,
        end: 0,
    };
    let now = Utc::now();
    let w = f.clause_span(half_hour, now)?;
    let five = "timestamp >= now() - INTERVAL '5 minutes'";
    let head = format!(
        "SELECT count(DISTINCT CASE WHEN {five} AND {USER} THEN distinct_id END) AS u5, {USERS} AS u30, \
         count(DISTINCT CASE WHEN {five} AND {NOT_SERVER} THEN {ONE_DAY} END) AS v5, \
         count(DISTINCT CASE WHEN {NOT_SERVER} THEN {ONE_DAY} END) AS v30, sum({ERROR_COUNT}) AS errors, \
         count(DISTINCT CASE WHEN event = '$error' AND session_id <> '' THEN session_id END) AS bad \
         FROM {src} WHERE {w}"
    );
    let minute = "CAST(floor(date_part('epoch', timestamp) / 60.0) AS BIGINT)";
    let by_minute = format!(
        "SELECT {minute} AS minute, {USERS} AS u, \
         count(DISTINCT {ONE_DAY}) AS n FROM {src} WHERE {w} AND {NOT_SERVER} GROUP BY {minute} LIMIT 100"
    );
    // The errors on no feature come first, so that the limit keeps them.
    let by_error = format!(
        "SELECT feature AS v, feature IS NULL AS nowhere, sum({ERROR_COUNT}) AS e, \
         count(DISTINCT CASE WHEN session_id <> '' THEN session_id END) AS s FROM {src} \
         WHERE {w} AND event = '$error' GROUP BY feature \
         ORDER BY nowhere DESC, s DESC, e DESC, v LIMIT {}",
        ERROR_FEATURES + 1
    );
    let by = |col: &str| {
        format!(
            "SELECT {col} AS v, {USERS} AS u, count(DISTINCT {ONE_DAY}) AS n FROM {src} \
             WHERE {w} AND {NOT_SERVER} AND {col} IS NOT NULL \
             GROUP BY {col} ORDER BY n DESC, u DESC, v LIMIT 10"
        )
    };
    let (qr, ql, qf, qp) = (by("role"), by("release"), by("feature"), by("path"));
    let eq = EventQuery {
        limit: 30,
        ..EventQuery::default()
    };
    let (h, r, l, fe, pa, ev, mi, er, today) = futures::join!(
        q.sql(project, &head),
        q.sql(project, &qr),
        q.sql(project, &ql),
        q.sql(project, &qf),
        q.sql(project, &qp),
        events_in(q, project, f, map, &eq, w.clone()),
        q.sql(project, &by_minute),
        q.sql(project, &by_error),
        today(q, project, &src, f, now),
    );
    let rows = |r: openlens_query::QueryResult| -> Vec<(String, i64, i64)> {
        r.rows
            .iter()
            .filter_map(|x| Some((text(x, "v")?, int(x, "u"), int(x, "n"))))
            .collect()
    };
    let h = h?;
    let top = h.rows.first();
    let all_visitors_30m = top.map_or(0, |r| int(r, "v30"));
    // The page refreshes every 10 seconds: a whole day of events is read
    // only when nobody came, to say since when.
    let events = if all_visitors_30m == 0 {
        events_in(q, project, f, map, &eq, f.clause(1)?).await?
    } else {
        ev?
    };
    let (mut errors_by_feature, no_feature): (Vec<_>, Vec<_>) = er?
        .rows
        .iter()
        .map(|r| FeatureErrors {
            feature: text(r, "v"),
            errors: int(r, "e"),
            sessions: int(r, "s"),
        })
        .partition(|e| e.feature.is_some());
    errors_by_feature.truncate(ERROR_FEATURES);
    errors_by_feature.extend(no_feature);
    Ok(Live {
        error_sessions_30m: top.map_or(0, |r| int(r, "bad")),
        errors_by_feature,
        minutes: minutes(&mi?.rows, now),
        // The day costs the most: the rest of the page does without it.
        today: today.ok(),
        users_5m: top.map_or(0, |r| int(r, "u5")),
        users_30m: top.map_or(0, |r| int(r, "u30")),
        all_visitors_5m: top.map_or(0, |r| int(r, "v5")),
        all_visitors_30m,
        errors_30m: top.map_or(0, |r| int(r, "errors")),
        roles: rows(r?),
        releases: rows(l?),
        features: rows(fe?),
        pages: rows(pa?),
        events,
    })
}

/// The points of the last [`MINUTES`] minutes at `now`, with a zero where
/// nobody came.
fn minutes(rows: &[Map<String, Value>], now: chrono::DateTime<Utc>) -> Vec<LiveMinute> {
    let current = now.timestamp().div_euclid(60);
    (current + 1 - MINUTES..=current)
        .map(|minute| {
            let row = rows.iter().find(|r| int(r, "minute") == minute);
            LiveMinute {
                start: minute * 60,
                users: row.map_or(0, |r| int(r, "u")),
                all_visitors: row.map_or(0, |r| int(r, "n")),
                over: minute < current,
            }
        })
        .collect()
}

/// Who came since midnight, as the board counts a day: read once a minute
/// for all who ask with the same filters and the same map (`src` names it).
async fn today(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    now: chrono::DateTime<Utc>,
) -> Result<LiveToday> {
    use chrono::SubsecRound;
    // Somebody anonymous has another id from midnight UTC on.
    let f = f.on_days_of(q.daily(project).await?);
    let zone = crate::board_range::zone(&f.tz)?;
    // Whole seconds, so that the span starts at midnight exactly.
    let now = now.trunc_subsecs(0);
    let day = now.with_timezone(&zone).date_naive();
    let read = async {
        let start = (now - crate::board_range::start_of(zone, day)).num_seconds();
        let w = f.clause_span(Span { start, end: 0 }, now)?;
        let sql = format!(
            "SELECT {USERS} AS u, count(DISTINCT CASE WHEN {NOT_SERVER} THEN {ONE_DAY} END) AS n \
             FROM {src} WHERE {w}"
        );
        let rows = q.sql(project, &sql).await?.rows;
        let n = |k| rows.first().map_or(0, |r| int(r, k));
        Ok::<_, EngineError>(LiveToday {
            day: day.to_string(),
            users: n("u"),
            all_visitors: n("n"),
        })
    };
    let key = format!("{day}\n{f:?}\n{src}");
    let kept = q.kept();
    let today = kept.get(project, "live today", key, |_| TODAY_KEPT, read);
    Ok(today.await?.value)
}
