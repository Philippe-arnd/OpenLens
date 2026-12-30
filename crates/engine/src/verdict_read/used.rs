//! What a comparison reads of each feature of the map (#1366, D-397): one
//! row per session and feature, from `session_feature_day` for the closed
//! days and the events for the others, with the errors on it beside.

use chrono::{DateTime, NaiveDate, Utc};
use serde_json::{Map, Value};

use crate::session_over::still;
use crate::verdict::{FeatureUse, Side, UsedFeature};
use crate::{Filters, OCCURRENCES, Result, board_people, int, text};

/// What the rows are read with.
pub(super) struct Rows<'a> {
    /// The events, with the map's roles and features.
    pub src: &'a str,
    /// The canonical role of a raw `role`.
    pub role: &'a str,
    /// Whether an event is a completed task.
    pub task: &'a str,
    /// The closed days that `session_feature_day` gives.
    pub rolled: &'a [NaiveDate],
}

impl Rows<'_> {
    /// Per session, person, release, feature and day over the last `days`
    /// days: `t0`, its first time there, `ok` (its success events), `bad`
    /// (its errors on the feature) and `still` (1 when it may go on). The
    /// daily table has no errors, so those are read from the `$error` events
    /// of every day: they are few, and the files are sorted by event.
    pub(super) fn sql(&self, f: &Filters, days: i64, now: DateTime<Utc>) -> Result<String> {
        let (skip, rolled) = board_people::split(self.rolled, now, days, f, self.role);
        let (src, w) = (self.src, f.clause_at(days, now)?);
        let mut rows = format!(
            "SELECT session_id, distinct_id, release, feature, min(timestamp) AS t0, \
             sum(CASE WHEN {task} THEN 1 ELSE 0 END) AS ok, 0 AS bad, {still} AS still \
             FROM {src} WHERE {w}{skip} AND session_id IS NOT NULL AND feature IS NOT NULL \
             GROUP BY session_id, distinct_id, release, feature, date \
             UNION ALL SELECT session_id, distinct_id, release, feature, min(timestamp) AS t0, \
             0 AS ok, sum({OCCURRENCES}) AS bad, 0 AS still \
             FROM {src} WHERE {w} AND event = '$error' AND session_id IS NOT NULL \
             AND feature IS NOT NULL GROUP BY session_id, distinct_id, release, feature, date",
            task = self.task,
            still = still("timestamp", now),
        );
        if let Some(w) = rolled {
            rows.push_str(&format!(
                " UNION ALL SELECT session_id, person AS distinct_id, release, feature, \
                 first_ts AS t0, successes AS ok, 0 AS bad, 0 AS still \
                 FROM session_feature_day WHERE {w}"
            ));
        }
        Ok(rows)
    }
}

/// The counts of a feature, over rows `x` with one row per session: a
/// session still open is in the use and the errors, and in no task yet.
pub(super) const COUNTS: &str = "count(*) AS used, \
     sum(CASE WHEN x.bad > 0 THEN 1 ELSE 0 END) AS errored, \
     sum(CASE WHEN x.still = 0 THEN 1 ELSE 0 END) AS sessions, \
     sum(CASE WHEN x.still = 0 AND x.ok > 0 THEN 1 ELSE 0 END) AS succeeded";

/// Put a row of [`COUNTS`], with its `feature` and `users`, on `side`: the
/// features with a success event (`successes`) also have a success rate.
pub(super) fn put(side: &mut Side, r: &Map<String, Value>, features: &Features<'_>) {
    let Some(feature) = text(r, "feature").filter(|k| features.map.contains(&k.as_str())) else {
        return;
    };
    side.used.push(UsedFeature {
        feature: feature.clone(),
        users: int(r, "users"),
        sessions: int(r, "used"),
        error_sessions: int(r, "errored"),
    });
    let sessions = int(r, "sessions");
    if sessions > 0 && features.successes.iter().any(|(k, _)| *k == feature) {
        side.features.push(FeatureUse {
            feature,
            sessions,
            succeeded: int(r, "succeeded"),
        });
    }
}

/// The features of the map, and those with a success event.
pub(super) struct Features<'a> {
    /// Every key.
    pub map: std::collections::HashSet<&'a str>,
    /// Key and success event.
    pub successes: &'a [(String, String)],
}

impl<'a> Features<'a> {
    /// Those of `map`.
    pub(super) fn of(
        map: &'a openlens_featuremap::FeatureMap,
        successes: &'a [(String, String)],
    ) -> Self {
        Self {
            map: map.features.iter().map(|f| f.key.as_str()).collect(),
            successes,
        }
    }
}

#[cfg(test)]
mod tests;
