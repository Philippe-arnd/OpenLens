//! The way to a first success (#1440): of the people who finished a feature
//! of the map in the last [`DAYS`] days, the features they started in the
//! day before the first time, and the paths they took most.
//!
//! The rule of the day before is that of the board's paths
//! (`insights::journeys`, D-059), with one path per person: the first success
//! counts, whatever its feature. With anonymous users, whose id lasts a day,
//! somebody is followed for one day (D-322).
//!
//! A closed day comes from `session_feature_day` and `success_day`.

use std::time::Duration;

use chrono::Utc;
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;
use serde_json::Value;

use crate::accounts::MIN_USERS;
use crate::board_success::SuccessRows;
use crate::keylist::among;
use crate::{Filters, Result, Span, USER, Window, board_people, board_sessions, int, source, text};

/// Days read: a first success is the first one in them.
pub const DAYS: i64 = 90;
/// Paths given, at most.
const WAYS: usize = 5;
/// Features given, at most.
const FEATURES: usize = 10;
/// Rows read of each, the most taken first.
const READ: usize = 50;
/// How long an answer is reused, as the board's paths are: 90 days hardly
/// move in an hour.
const KEPT_FOR: Duration = Duration::from_secs(3600);

/// The people who finished a feature, and what they did just before.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FirstSuccess {
    /// The days read, ending now.
    pub days: i64,
    /// People who finished a feature, each once. With anonymous users, those
    /// of an average day.
    pub reached: i64,
    /// The features they started in the day before, the most used first.
    pub features: Vec<Before>,
    /// The paths they took most, one per person.
    pub paths: Vec<Way>,
    /// Some features or paths are left out: fewer than 3 people.
    pub left_out: bool,
}

/// A feature started in the day before a first success.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Before {
    /// Its key.
    pub feature: String,
    /// People who started it.
    pub people: i64,
    /// Their share of those who finished a feature.
    pub share: f64,
}

/// A path to a first success.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Way {
    /// The last features started before it, 3 at most, oldest first.
    pub features: Vec<String>,
    /// People who took it.
    pub people: i64,
    /// Their share of those who finished a feature.
    pub share: f64,
}

/// [`FirstSuccess`] of `project` for the filters `f`, whatever their period.
/// `version`: the stored version of `map`. None when the map declares no
/// success event.
///
/// # Errors
/// A failed query, or a filter that is not acceptable.
pub async fn first_success(
    q: &QueryEngine,
    project: &str,
    (map, version): (&FeatureMap, i64),
    f: &Filters,
) -> Result<Option<FirstSuccess>> {
    let successes: Vec<&str> = map
        .features
        .iter()
        .filter_map(|x| x.success.as_deref())
        .collect();
    if successes.is_empty() {
        return Ok(None);
    }
    let f = &Filters {
        window: Window::Fixed,
        ..f.clone()
    };
    // The first identified person changes who is a user (D-191).
    let anyone = crate::any_person(q, project).await?;
    let key = format!("{anyone} {version} {f:?} {successes:?}");
    let (kept, started) = (q.kept(), Utc::now());
    let keep = |_| {
        if kept.forgotten_since(project, started) {
            Duration::ZERO
        } else {
            KEPT_FOR
        }
    };
    let now = Box::pin(read(q, project, (map, version), f, &successes));
    let answer = kept.get(project, "first success", key, keep, now).await?;
    Ok(Some(answer.value))
}

async fn read(
    q: &QueryEngine,
    project: &str,
    (map, version): (&FeatureMap, i64),
    f: &Filters,
    successes: &[&str],
) -> Result<FirstSuccess> {
    let q = &q.with_params(&f.params()?);
    let now = Utc::now();
    let daily = q.daily(project).await?;
    let (features, wins) = futures::try_join!(
        board_people::rolled_days(q, project, "session_feature_day", Some(version), now),
        board_people::rolled_days(q, project, "success_day", Some(version), now),
    )?;
    let (src, role) = (source(Some(map)), crate::lookups(map).0);
    // Only the features of the people who finished one.
    let who = Some("SELECT distinct_id FROM firsts");
    let sf = board_sessions::feature_rows_of(&src, &role, &features, now, f, DAYS, who)?;
    let firsts = SuccessRows {
        src: &src,
        role,
        rolled: wins,
        now,
    };
    let wanted = among("event", successes.iter().copied())?;
    let rows = firsts.rows_in(f, Span::days(DAYS), &wanted)?;
    let with = format!(
        "WITH firsts AS (SELECT on_day(distinct_id, first_ts) AS distinct_id, min(first_ts) AS t \
                    FROM {rows} WHERE {USER} GROUP BY on_day(distinct_id, first_ts)), \
         sf AS (SELECT on_day(distinct_id, first_ts) AS distinct_id, feature, first_ts FROM {sf}), \
         before AS (SELECT sf.distinct_id, sf.first_ts AS ts, sf.feature AS place FROM sf \
                    JOIN firsts f ON sf.distinct_id = f.distinct_id \
                    WHERE sf.first_ts < f.t AND sf.first_ts >= f.t - INTERVAL '1 day')"
    );
    let features_sql = format!(
        "{with} SELECT place, n, min(n) OVER () AS lowest FROM \
         (SELECT place, count(DISTINCT distinct_id) AS n FROM before GROUP BY place) g \
         ORDER BY n DESC, place LIMIT {READ}"
    );
    let paths_sql = format!(
        "{with}, \
         dedup AS (SELECT distinct_id, ts, place, \
                   lag(place) OVER (PARTITION BY distinct_id ORDER BY ts, place) AS prev FROM before), \
         ranked AS (SELECT distinct_id, place, \
                    row_number() OVER (PARTITION BY distinct_id ORDER BY ts DESC, place DESC) AS rn \
                    FROM dedup WHERE prev IS NULL OR prev <> place), \
         last3 AS (SELECT distinct_id, max(CASE WHEN rn = 3 THEN place END) AS a, \
                   max(CASE WHEN rn = 2 THEN place END) AS b, \
                   max(CASE WHEN rn = 1 THEN place END) AS c \
                   FROM ranked WHERE rn <= 3 GROUP BY distinct_id), \
         ways AS (SELECT l.a AS a, l.b AS b, l.c AS c, count(*) AS n FROM firsts f \
                  LEFT JOIN last3 l ON f.distinct_id = l.distinct_id GROUP BY l.a, l.b, l.c) \
         SELECT a, b, c, n, sum(n) OVER () AS reached, \
                min(CASE WHEN c IS NOT NULL THEN n END) OVER () AS lowest \
         FROM ways ORDER BY n DESC, c, b, a LIMIT {READ}"
    );
    let (features, paths) =
        futures::try_join!(q.sql(project, &features_sql), q.sql(project, &paths_sql))?;
    let reached = paths.rows.first().map_or(0, |r| int(r, "reached"));
    let people = |n: i64| Span::days(DAYS).mean(daily, n);
    let share = |n: i64| n as f64 / reached.max(1) as f64;
    let few = |rows: &[serde_json::Map<String, Value>]| {
        let lowest = rows.first().and_then(|r| r.get("lowest")?.as_i64());
        lowest.is_some_and(|n| people(n) < MIN_USERS)
    };
    Ok(FirstSuccess {
        days: DAYS,
        reached: people(reached),
        left_out: few(&features.rows) || few(&paths.rows),
        features: features
            .rows
            .iter()
            .filter_map(|r| {
                let n = int(r, "n");
                Some(Before {
                    feature: text(r, "place")?,
                    people: people(n),
                    share: share(n),
                })
            })
            .filter(|x| x.people >= MIN_USERS)
            .take(FEATURES)
            .collect(),
        paths: paths
            .rows
            .iter()
            .map(|r| Way {
                features: ["a", "b", "c"].iter().filter_map(|k| text(r, k)).collect(),
                people: people(int(r, "n")),
                share: share(int(r, "n")),
            })
            .filter(|w| !w.features.is_empty() && w.people >= MIN_USERS)
            .take(WAYS)
            .collect(),
    })
}
