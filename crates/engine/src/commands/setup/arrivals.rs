//! What arrives (#1334): over the last 24 hours and in every environment,
//! how many of each kind and when the last one came. It says whether an app
//! is wired, not how it is used: nothing here is a KPI.

use openlens_event::names;
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;
use serde_json::{Map, Value};

use super::{Access, Caller, Command, Error, Host};
use crate::commands::alerts::ProjectInput;
use crate::errors::SERVER_ERROR;
use crate::{OCCURRENCES, USER, int, lookups, population, routes};

/// The hours looked at.
pub const HOURS: i64 = 24;

/// One kind of what arrives.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Arrived {
    /// How many.
    pub count: i64,
    /// When the last one came (Unix seconds); none when none did.
    pub last_at: Option<i64>,
}

/// The features of the map that were used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FeaturesSeen {
    /// Features with an event.
    pub count: i64,
    /// Features in the map.
    pub of: usize,
    /// When the last of these events came (Unix seconds).
    pub last_at: Option<i64>,
}

/// What arrived over the last [`HOURS`], every environment together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Arrivals {
    /// The hours looked at.
    pub hours: i64,
    /// Events, without the counters the servers send.
    pub events: Arrived,
    /// Pages opened.
    pub pages: Arrived,
    /// Clicks.
    pub clicks: Arrived,
    /// Errors in the browser, the repeats counted.
    pub browser_errors: Arrived,
    /// Requests the servers answered: what their counters add up to.
    pub server_requests: Arrived,
    /// Different releases, and the last event that names one.
    pub releases: Arrived,
    /// Features of the map; none without a map.
    pub features: Option<FeaturesSeen>,
    /// Logins (`identify`).
    pub logins: Arrived,
    /// Events with a role.
    pub with_role: Arrived,
    /// Events of people signed in and measured anonymously: with some, no
    /// login and no role is not a gap (D-332).
    pub anonymous: Arrived,
    /// The version of the feature map; none when none was pushed.
    pub map_version: Option<i64>,
}

/// `setup.arrivals`: what arrived in the last 24 hours.
pub struct GetArrivals;

impl Command for GetArrivals {
    const NAME: &'static str = "setup.arrivals";
    const ACCESS: Access = Access::Read;
    type Input = ProjectInput;
    type Output = Arrivals;

    async fn run<H: Host>(host: &H, _: &Caller, i: ProjectInput) -> Result<Arrivals, Error> {
        let p = host.project(&i.project).await.ok_or(Error::NotFound)?;
        // A map that cannot be read is not a project without a map.
        let version = host
            .meta()
            .feature_map(&p.id)
            .map_err(|e| Error::Storage(e.to_string()))?
            .map(|(version, _)| version);
        let map = host.feature_map(&p.id).await.map(|(m, _)| m);
        let mut a = read(host.query(), &p.id, map.as_ref()).await?;
        a.map_version = version;
        Ok(a)
    }
}

async fn read(q: &QueryEngine, project: &str, map: Option<&FeatureMap>) -> Result<Arrivals, Error> {
    let unread = |why: String| Error::Unavailable(format!("what arrived could not be read{why}"));
    let r = q
        .sql(project, &sql(map))
        .await
        .map_err(|e| unread(format!(": {e}")))?;
    let row = r.rows.first().ok_or_else(|| unread(String::new()))?;
    Ok(arrivals(row, map))
}

fn arrivals(row: &Map<String, Value>, map: Option<&FeatureMap>) -> Arrivals {
    let of = |kind: &str| Arrived {
        count: int(row, kind),
        last_at: row.get(&format!("{kind}_last")).and_then(Value::as_i64),
    };
    let seen = of("features");
    Arrivals {
        hours: HOURS,
        events: of("events"),
        pages: of("pages"),
        clicks: of("clicks"),
        browser_errors: of("browser_errors"),
        server_requests: of("server_requests"),
        releases: of("releases"),
        features: map.map(|m| FeaturesSeen {
            count: seen.count,
            of: m.features.len(),
            last_at: seen.last_at,
        }),
        logins: of("identified"),
        with_role: of("with_role"),
        anonymous: of("anonymous"),
        map_version: None,
    }
}

/// The feature of the map an event belongs to, or NULL.
fn mapped_sql(map: Option<&FeatureMap>) -> String {
    let keys: Vec<String> = map
        .into_iter()
        .flat_map(|m| &m.features)
        .map(|f| openlens_sqlgen::quote(&f.key))
        .collect();
    match map {
        Some(m) if !keys.is_empty() => {
            let (_, feature) = lookups(m);
            format!(
                "CASE WHEN {feature} IN ({}) THEN {feature} END",
                keys.join(", ")
            )
        }
        _ => "CAST(NULL AS VARCHAR)".to_owned(),
    }
}

/// One read of the last day, in `raw_events`: the `events` view leaves the
/// servers' counters out. What a person told an agent, and the trace
/// filters, did not come from the app.
fn sql(map: Option<&FeatureMap>) -> String {
    let rows = |when: &str| format!("count(CASE WHEN {when} THEN 1 END)");
    let sum = |when: &str, n: &str| format!("sum(CASE WHEN {when} THEN {n} ELSE 0 END)");
    let distinct = |what: &str| format!("count(DISTINCT {what})");
    let event = |name: &str| format!("event = '{name}'");
    let activity = format!(
        "event NOT IN ('{}', '{}', '{}')",
        names::REQUEST_STATS,
        names::RUNTIME_STATS,
        names::CLIENT_STATS
    );
    let errors = format!("{} AND {SERVER_ERROR} = 0", event(names::ERROR));
    let requests = event(names::REQUEST_STATS);
    let with_role = format!("{activity} AND role IS NOT NULL");
    // A user who is not known the next day is an anonymous one (D-322).
    let anonymous = format!("{activity} AND {USER} AND NOT {}", population::FOLLOWED);
    // Each kind: its count, and the rows whose last time is its own.
    let kinds = [
        ("events", rows(&activity), activity.clone()),
        (
            "pages",
            rows(&event(names::PAGEVIEW)),
            event(names::PAGEVIEW),
        ),
        ("clicks", rows(&event(names::CLICK)), event(names::CLICK)),
        ("browser_errors", sum(&errors, OCCURRENCES), errors),
        (
            "server_requests",
            sum(&requests, &routes::int_sql("count")),
            requests,
        ),
        (
            "releases",
            distinct("release"),
            "release IS NOT NULL".to_owned(),
        ),
        (
            "features",
            distinct("mapped"),
            "mapped IS NOT NULL".to_owned(),
        ),
        (
            "identified",
            rows(&event(names::IDENTIFY)),
            event(names::IDENTIFY),
        ),
        ("with_role", rows(&with_role), with_role),
        ("anonymous", rows(&anonymous), anonymous),
    ];
    let columns: Vec<String> = kinds
        .iter()
        .map(|(name, count, when)| {
            format!(
                "{count} AS {name}, CAST(date_part('epoch', \
                 max(CASE WHEN {when} THEN timestamp END)) AS BIGINT) AS {name}_last"
            )
        })
        .collect();
    let since = chrono::Utc::now() - chrono::Duration::hours(HOURS);
    format!(
        "SELECT {columns} FROM (SELECT event, distinct_id, timestamp, release, role, properties, \
         {mapped} AS mapped FROM raw_events WHERE date >= '{day}' \
         AND timestamp >= now() - INTERVAL '{HOURS} hours' AND event NOT IN ('{told}', '{filters}')) x",
        columns = columns.join(", "),
        mapped = mapped_sql(map),
        day = since.format("%Y-%m-%d"),
        told = names::FEEDBACK_RECORDED,
        filters = names::TRACE_FILTER,
    )
}
