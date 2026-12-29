//! The days each person used the app, as rows (#1098, #1105): one per
//! person, role, feature and UTC day with an interaction. A closed day
//! comes from its `person_day` rollup when it was rolled up with the map
//! in force (D-040, D-148), every other day from its events, so nobody is
//! counted twice. Read by [`crate::use_shape`] for one feature or account, and
//! by [`crate::spans`] for the features.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;

use crate::population::FOLLOWED;
use crate::weeks::micros;
use crate::{Filters, INTERACTION, Result, board_people, lookups, source};

/// Where the days of a project are read from.
pub(crate) struct PersonDays {
    /// The event source: the events, with the map's roles and features.
    src: String,
    /// The canonical role of `person_day`'s raw `role`.
    role: String,
    /// Closed days read from `person_day`.
    rolled: Vec<NaiveDate>,
    /// The clock: windows and days are cut at this instant.
    now: DateTime<Utc>,
    /// Days of the window that cannot be counted: their events are gone
    /// and their rollups were made with another map (D-070).
    pub unavailable: Vec<String>,
}

impl PersonDays {
    /// The days of the last `back` days of `project`, at `now`.
    pub(crate) async fn open(
        q: &QueryEngine,
        project: &str,
        map: Option<(&FeatureMap, i64)>,
        now: DateTime<Utc>,
        back: i64,
    ) -> Result<Self> {
        let version = map.map(|(_, v)| v);
        // The first day of the window too, which is cut at the clock's time:
        // its table still gives who came after it ([`PersonDays::uses`]).
        let rolled =
            board_people::interaction_days_back(q, project, version, now, back + 1).await?;
        let from = (now - Duration::days(back)).date_naive();
        let unavailable = crate::unavailable::days(q, project, from, &rolled, &[], now).await?;
        Ok(Self {
            src: source(map.map(|(m, _)| m)),
            role: map.map_or_else(|| "role".to_owned(), |(m, _)| lookups(m).0),
            rolled,
            now,
            unavailable,
        })
    }

    /// Today, in days since 1970 (UTC).
    pub(crate) fn today(&self) -> i64 {
        self.now.timestamp().div_euclid(86_400)
    }

    /// The rows of [`PersonDays::rows`] with an `account` column, from the
    /// events alone: `person_day` holds no account. `only` is a further
    /// condition on the events.
    pub(crate) fn account_rows(&self, f: &Filters, back: i64, only: &str) -> Result<String> {
        Ok(format!(
            "SELECT distinct_id, account, role, feature, {day} AS day FROM {src} \
             WHERE {w} AND {FOLLOWED} AND {INTERACTION} AND account IS NOT NULL \
             AND account <> ''{only} \
             GROUP BY distinct_id, account, role, feature, date",
            day = epoch_day("min(timestamp)"),
            src = self.src,
            w = f.clause_at(back, self.now)?,
        ))
    }

    /// The rows of the last `back` days with the filters `f`, as a query:
    /// `distinct_id`, `role`, `feature` and `day` (days since 1970, UTC).
    /// The first day of the window is cut at the clock's time of day.
    pub(crate) fn rows(&self, f: &Filters, back: i64) -> Result<String> {
        let (skip, rolled) = board_people::split(&self.rolled, self.now, back, f, &self.role);
        let mut sql = format!(
            "SELECT distinct_id, role, feature, {day} AS day FROM {src} \
             WHERE {w} AND {FOLLOWED} AND {INTERACTION}{skip} \
             GROUP BY distinct_id, role, feature, date",
            day = epoch_day("min(timestamp)"),
            src = self.src,
            w = f.clause_at(back, self.now)?,
        );
        if let Some(w) = rolled {
            sql.push_str(&format!(
                " UNION ALL SELECT distinct_id, role, feature, day FROM \
                 (SELECT person AS distinct_id, {role} AS role, feature, {day} AS day \
                  FROM person_day WHERE {w} AND first_interaction_ts IS NOT NULL) p \
                 WHERE {FOLLOWED}",
                role = self.role,
                day = epoch_day("first_interaction_ts"),
            ));
        }
        Ok(sql)
    }

    /// The uses of the features over the last `back` days with the filters
    /// `f`, as a query: `distinct_id`, `feature` and `t`, the time of an
    /// interaction (µs since 1970). For everyone the filters keep, whether
    /// they are a user or not: who groups the rows asks it once per person.
    ///
    /// The first day of the window comes from `person_day` as the others do,
    /// for the uses after the clock's time: its events can be gone.
    pub(crate) fn uses(&self, f: &Filters, back: i64) -> Result<String> {
        let (skip, rolled) = board_people::split(&self.rolled, self.now, back + 1, f, &self.role);
        let mut sql = format!(
            "SELECT distinct_id, feature, {t} AS t FROM {src} \
             WHERE {w} AND {INTERACTION} AND feature IS NOT NULL{skip}",
            t = micros("timestamp"),
            src = self.src,
            w = f.clause_at(back, self.now)?,
        );
        if let Some(w) = rolled {
            sql.push_str(&format!(
                " UNION ALL SELECT person AS distinct_id, feature, {t} AS t FROM person_day \
                 WHERE {w} AND feature IS NOT NULL AND {t} >= {cut}",
                t = micros("last_interaction_ts"),
                cut = (self.now - Duration::days(back)).timestamp_micros(),
            ));
        }
        Ok(sql)
    }
}

/// The UTC day (days since 1970) of the timestamp `t`.
pub(crate) fn epoch_day(t: &str) -> String {
    format!("CAST(floor(date_part('epoch', {t}) / 86400) AS BIGINT)")
}

/// The date of a day since 1970, as `YYYY-MM-DD`.
pub(crate) fn date(day: i64) -> String {
    DateTime::from_timestamp(day.saturating_mul(86_400), 0)
        .map_or_else(String::new, |t| t.format("%Y-%m-%d").to_string())
}
