//! Audiences and the events of one person. Moved out of lib.rs as is (#307).

use super::*;

/// Who comes, from page views of the last 30 days (#225): every visitor,
/// logged in or not (#1168, D-193), per country, device class, browser,
/// OS, language and screen width bucket. A visitor seen in two countries
/// counts in both.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Audience {
    /// (ISO country code, all visitors).
    pub countries: Vec<(String, i64)>,
    /// (phone / tablet / desktop, all visitors).
    pub devices: Vec<(String, i64)>,
    /// (browser, all visitors).
    pub browsers: Vec<(String, i64)>,
    /// (OS, all visitors).
    pub os: Vec<(String, i64)>,
    /// (language, all visitors), the first part of `$lang` (`fr`, `en`).
    pub languages: Vec<(String, i64)>,
    /// (screen bucket, all visitors).
    pub screens: Vec<(String, i64)>,
    /// Everyone with at least one page view in the window, users and
    /// anonymous visitors: what the lists above split.
    pub all_visitors: i64,
    /// Of them, the users (identified people, else every visitor, D-191).
    pub users: i64,
}

/// [`Audience`] for a project.
pub async fn audience(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
) -> Result<Audience> {
    let q = &q.with_params(&f.params()?);
    let src = source(map);
    let w = format!("{} AND {NOT_SERVER}", f.clause(30)?);
    let prop = |k: &str, re: &str| format!("regexp_match(properties, '\"\\${k}\":\"({re})\"')[1]");
    // Everybody: the rows hold no server event.
    let everybody = crate::population::people_days("timestamp");
    let n = crate::population::all_per_day(&everybody, Span::days(30));
    let one = |expr: String| {
        format!(
            "SELECT v, {n} AS n FROM (SELECT {expr} AS v, distinct_id, timestamp FROM {src} \
             WHERE {w} AND event = '$pageview') WHERE v IS NOT NULL GROUP BY v ORDER BY n DESC LIMIT 60"
        )
    };
    let screen = "CASE WHEN w < 600 THEN 'phone (< 600 px)' WHEN w < 1024 THEN 'tablet (600–1023)' \
                  WHEN w < 1440 THEN 'laptop (1024–1439)' ELSE 'wide (≥ 1440)' END";
    let screens = format!(
        "SELECT v, {n} AS n FROM (SELECT {screen} AS v, distinct_id, timestamp FROM \
         (SELECT TRY_CAST(regexp_match(properties, '\"\\$sw\":([0-9]+)')[1] AS BIGINT) AS w, distinct_id, timestamp \
          FROM {src} WHERE {w} AND event = '$pageview') WHERE w IS NOT NULL) GROUP BY v ORDER BY n DESC"
    );
    let total = format!(
        "SELECT {n} AS n, {users} AS u FROM {src} WHERE {w} AND event = '$pageview'",
        users = crate::population::users_over("timestamp", Span::days(30)),
    );
    let langs = format!(
        "lower(substr({}, 1, 2))",
        prop("lang", "[A-Za-z]{2}[A-Za-z-]*")
    );
    let (qc, qd, qb, qo, ql) = (
        one(prop("country", "[A-Z]{2}")),
        one(prop("device", "[a-z]+")),
        one(prop("browser", "[A-Za-z ]+")),
        one(prop("os", "[A-Za-z]+")),
        one(langs),
    );
    let (c, d, b, o, l, sc, t) = futures::join!(
        q.sql(project, &qc),
        q.sql(project, &qd),
        q.sql(project, &qb),
        q.sql(project, &qo),
        q.sql(project, &ql),
        q.sql(project, &screens),
        q.sql(project, &total),
    );
    let rows = |r: openlens_query::QueryResult| -> Vec<(String, i64)> {
        r.rows
            .iter()
            .filter_map(|x| Some((text(x, "v")?, int(x, "n"))))
            .collect()
    };
    let t = t?;
    let total = |k: &str| t.rows.first().map_or(0, |r| int(r, k));
    Ok(Audience {
        countries: rows(c?),
        devices: rows(d?),
        browsers: rows(b?),
        os: rows(o?),
        languages: rows(l?),
        screens: rows(sc?),
        all_visitors: total("n"),
        users: total("u"),
    })
}

/// One person's latest events across every environment (at most 200),
/// newest first: the raw material of a user timeline. Their `uuid` is empty:
/// no reader needs it, and it is a wide column to read over 90 days.
pub async fn person_events(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    distinct_id: &str,
    limit: usize,
) -> Result<Vec<EventRow>> {
    let src = source(map);
    let since = (Utc::now() - Duration::days(90)).format("%Y-%m-%d");
    let mut params = openlens_sqlgen::Params::new();
    let sql = format!(
        "SELECT CAST(timestamp AS VARCHAR) AS ts, event, distinct_id, role, path, feature, release, session_id \
         FROM {src} WHERE date >= '{since}' AND distinct_id = {} ORDER BY timestamp DESC LIMIT {}",
        crate::bind(&mut params, distinct_id)?,
        limit.min(200)
    );
    let q = &q.with_params(&params);
    Ok(q.sql(project, &sql)
        .await?
        .rows
        .iter()
        .map(|r| EventRow {
            timestamp: text(r, "ts").unwrap_or_default(),
            uuid: String::new(),
            event: text(r, "event").unwrap_or_default(),
            distinct_id: text(r, "distinct_id").unwrap_or_default(),
            role: text(r, "role"),
            path: text(r, "path"),
            feature: text(r, "feature"),
            release: text(r, "release"),
            session_id: text(r, "session_id"),
        })
        .collect())
}

/// The latest events, newest first (at most 200).
pub async fn recent_events(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    map: Option<&FeatureMap>,
    event: Option<&str>,
    limit: usize,
) -> Result<Vec<EventRow>> {
    let eq = EventQuery {
        event: event.map(str::to_owned),
        limit,
        ..EventQuery::default()
    };
    event_list(q, project, f, map, &eq).await
}
