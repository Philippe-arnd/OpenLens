//! Where the feature map's numbers read from (#483, D-054): its users,
//! uses and successes per feature, the users of one feature, the `requires` pairs, the roles of a
//! feature and the relations between features come from the daily
//! rollups for the closed days rolled up with the map in force, and from
//! the events for the other days, as the board's blocks do (D-040, D-047,
//! with the same per-day choice).
//!
//! - People rows (`person_day`, D-038): one per person, role, feature and
//!   day, with events and successes, over 60 days split at 30.
//! - Session rows (`session_feature_day`, D-054): one per session and
//!   feature, with the first use and the successes, over 30 days; the
//!   relations are added up in SQL from them, with no cap on sessions.
//!   A feature's health reads the sessions of one feature, over 60 days
//!   split at 30.
//!
//! The split, merge and step order suggestions, drift, coverage and the
//! pages, errors, sessions and flags of a feature's page still read the
//! events.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::{Daily, QueryEngine};

use crate::keylist::{among, recoded};
use crate::population::{FOLLOWED, per_day};
use crate::relations::{Counts, MAX_PAIRS, MAX_PER_SESSION, Pair, Relation};
use crate::unavailable::Table;
use crate::whole::MAX_KEYS;
use crate::{Filters, Result, Span, USER, board_people, int, lit, lookups, source, text};

/// The closed days the map's numbers can read from the rollups.
#[derive(Debug, Clone)]
pub(crate) struct MapDays {
    /// Days whose `person_day` was rolled with the map in force.
    person: Vec<NaiveDate>,
    /// Days whose `session_feature_day` was rolled with the map in force.
    sessions: Vec<NaiveDate>,
    /// The clock: windows and days are cut at this instant.
    now: DateTime<Utc>,
    /// How people are counted over several days (D-322).
    daily: Daily,
}

impl MapDays {
    /// The rolled-up days of `project` for the map version `version`; none
    /// (every day from the events) without a version.
    pub(crate) async fn load(q: &QueryEngine, project: &str, version: Option<i64>) -> Result<Self> {
        let now = Utc::now();
        let daily = q.daily(project).await?;
        let Some(v) = version else {
            return Ok(Self {
                person: Vec::new(),
                sessions: Vec::new(),
                now,
                daily,
            });
        };
        let (person, sessions) = futures::try_join!(
            board_people::rolled_days(q, project, "person_day", Some(v), now),
            board_people::rolled_days(q, project, "session_feature_day", Some(v), now),
        )?;
        Ok(Self {
            person,
            sessions,
            now,
            daily,
        })
    }

    /// The days of the 60 the map's numbers read that count nobody: no
    /// events left, and no rollups made with the map in force (#489, D-070).
    pub(crate) async fn unavailable(&self, q: &QueryEngine, project: &str) -> Result<Vec<String>> {
        let from = (self.now - Duration::days(59)).date_naive();
        let others = [Table::session_features(&self.sessions)];
        crate::unavailable::days(q, project, from, &self.person, &others, self.now).await
    }

    /// The clock of these rows, as SQL: the instant that splits the 60 days
    /// in two.
    pub(crate) fn cut(&self) -> String {
        crate::before(self.now, 30 * 86_400)
    }

    /// The WHERE clause of `f` over the same 60 days, for what no daily
    /// table holds.
    pub(crate) fn clause(&self, f: &Filters) -> Result<String> {
        f.clause_at(60, self.now)
    }

    /// A table of people rows over the last 60 days: `distinct_id`, `who`
    /// (what to count people by: the id, or with anonymous users the person
    /// on that day, D-322), `role` (canonical), `feature`, `events`, `successes` and `cur` (the row is
    /// in the last 30 days). The day the 30 days start in is read from its
    /// events, so every row is on one side.
    pub(crate) fn people(&self, m: &FeatureMap, f: &Filters) -> Result<String> {
        let (src, role, task) = (source(Some(m)), lookups(m).0, task(m)?);
        let edge = (self.now - Duration::days(30)).date_naive();
        let rolled: Vec<NaiveDate> = self.person.iter().copied().filter(|d| *d != edge).collect();
        let (skip, rolled) = board_people::split(&rolled, self.now, 60, f, &role);
        let cur = "timestamp >= now() - INTERVAL '30 days'";
        // Grouped by one id, not two, when each person has one.
        let (who, by) = if self.daily.on() {
            let who = "on_day(distinct_id, timestamp)";
            (who, format!(", {who}"))
        } else {
            ("distinct_id", String::new())
        };
        let events = format!(
            "SELECT distinct_id, {who} AS who, role, feature, \
             count(*) AS events, \
             sum(CASE WHEN {task} THEN 1 ELSE 0 END) AS successes, {cur} AS cur \
             FROM {src} WHERE {w}{skip} \
             GROUP BY distinct_id{by}, role, feature, {cur}",
            w = f.clause_at(60, self.now)?,
        );
        let Some(w) = rolled else {
            return Ok(format!("({events}) AS people"));
        };
        Ok(format!(
            "({events} UNION ALL SELECT person AS distinct_id, on_day(person, date) AS who, \
             {role} AS role, feature, events, successes, date > '{edge}' AS cur FROM person_day WHERE {w}) AS people",
            edge = edge.format("%Y-%m-%d"),
        ))
    }

    /// A table of the sessions that used the feature `key` over the same 60
    /// days, one row or more per session: `session_id`, `last_ts` (its last
    /// use of it in the row) and `cur` (the row is in the last 30 days). A
    /// closed day comes from `session_feature_day`, but for the day the 30
    /// days start in, as in [`MapDays::people`].
    pub(crate) fn sessions_of(&self, m: &FeatureMap, f: &Filters, key: &str) -> Result<String> {
        let (src, role, k) = (source(Some(m)), lookups(m).0, lit(key)?);
        let edge = (self.now - Duration::days(30)).date_naive();
        let rolled = self.sessions.iter().copied().filter(|d| *d != edge);
        let rolled: Vec<NaiveDate> = rolled.collect();
        let (skip, rolled) = board_people::split(&rolled, self.now, 60, f, &role);
        let cur = format!("timestamp >= {}", self.cut());
        let mut rows = format!(
            "SELECT session_id, max(timestamp) AS last_ts, {cur} AS cur FROM {src} \
             WHERE {w}{skip} AND feature = {k} AND session_id IS NOT NULL \
             GROUP BY session_id, {cur}",
            w = self.clause(f)?,
        );
        if let Some(w) = rolled {
            rows.push_str(&format!(
                " UNION ALL SELECT session_id, last_ts, date > '{}' AS cur \
                 FROM session_feature_day WHERE {w} AND feature = {k}",
                edge.format("%Y-%m-%d")
            ));
        }
        Ok(format!("({rows}) AS used_in"))
    }

    /// The numbers [`crate::maphealth::assess`] takes per feature: uses (on
    /// all traffic) and users ([`USER`], #1167) (`by_feature`), users who succeeded (`success`), the
    /// users of a feature and of one it `requires` (`both`), and the users
    /// per area (`areas`). Every count is made in SQL: the rows follow the
    /// map, not the people (#1184). With anonymous users a person counts
    /// once a day: `daily` turns that into the average that is shown. `both`
    /// is then about the people measured in detail, once each over the 30
    /// days, and `followed` gives how many of them used each feature (D-340).
    pub(crate) async fn usage(
        &self,
        q: &QueryEngine,
        project: &str,
        m: &FeatureMap,
        f: &Filters,
        u: &mut crate::maphealth::Usage,
    ) -> Result<()> {
        u.daily = self.daily;
        let people = self.people(m, f)?;
        // Two features of one person: of somebody anonymous, they are known on
        // the same day only.
        let (person, known) = if self.daily.on() {
            ("distinct_id", FOLLOWED)
        } else {
            ("who", USER)
        };
        let by_feature = format!(
            "SELECT feature, cur, sum(events) AS n, \
             count(DISTINCT CASE WHEN {USER} THEN who END) AS u \
             FROM {people} GROUP BY feature, cur"
        );
        let with_success: Vec<&str> = m
            .features
            .iter()
            .filter(|x| x.success.is_some())
            .map(|x| x.key.as_str())
            .collect();
        let any_success = !with_success.is_empty();
        let success = format!(
            "SELECT feature, cur, count(DISTINCT CASE WHEN successes > 0 THEN who END) AS u \
             FROM {people} WHERE {USER} AND {} GROUP BY feature, cur",
            among("feature", with_success)?
        );
        let both = |pairs: String| {
            format!(
                "WITH p AS (SELECT DISTINCT {person} AS who, feature FROM {people} \
                 WHERE cur AND {known} AND feature IS NOT NULL) \
                 SELECT e.f, e.r, count(*) AS n FROM (VALUES {pairs}) AS e(f, r) \
                 JOIN p a ON a.feature = e.f \
                 JOIN p b ON b.feature = e.r AND b.who = a.who \
                 GROUP BY e.f, e.r ORDER BY e.f, e.r"
            )
        };
        let both: Vec<String> = rungs(m)?.into_iter().map(both).collect();
        // Apart from `by_feature`: a query that counts two kinds of people
        // holds every one of them in memory, where one kind is grouped first.
        let followed = (self.daily.on() && !both.is_empty()).then(|| {
            format!(
                "SELECT feature, count(DISTINCT distinct_id) AS n FROM {people} \
                 WHERE cur AND {FOLLOWED} AND feature IS NOT NULL GROUP BY feature"
            )
        });
        let areas = areas_sql(m, &people)?;
        // A query left out (no feature to ask about) has no rows.
        let run = |sql: Option<String>| async move {
            match sql {
                Some(s) => q.sql(project, &s).await.map(|r| r.rows),
                None => Ok(Vec::new()),
            }
        };
        let (a, b, c, d, e) = futures::join!(
            run(Some(by_feature)),
            run(any_success.then_some(success)),
            futures::future::try_join_all(both.into_iter().map(|sql| run(Some(sql)))),
            run(areas),
            run(followed),
        );
        let cur = |r: &serde_json::Map<String, serde_json::Value>| {
            r.get("cur")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false)
        };
        for r in &a? {
            u.by_feature
                .push((text(r, "feature"), cur(r), int(r, "n"), int(r, "u")));
        }
        for r in &b? {
            if let Some(k) = text(r, "feature") {
                u.success.push((k, cur(r), int(r, "u")));
            }
        }
        for r in c?.iter().flatten() {
            if let (Some(k), Some(r_key)) = (text(r, "f"), text(r, "r")) {
                u.both.push((k, r_key, int(r, "n")));
            }
        }
        for r in &d? {
            if let Some(k) = text(r, "area") {
                u.areas.insert(k, int(r, "n"));
            }
        }
        for r in &e? {
            if let Some(k) = text(r, "feature") {
                u.followed.insert(k, int(r, "n"));
            }
        }
        Ok(())
    }

    /// The users of the feature `key` over the last 30 days, as
    /// [`MapDays::usage`] counts them for every feature: with anonymous users,
    /// each once a day.
    pub(crate) async fn users_of(
        &self,
        q: &QueryEngine,
        project: &str,
        m: &FeatureMap,
        f: &Filters,
        key: &str,
    ) -> Result<i64> {
        let sql = format!(
            "SELECT count(DISTINCT who) AS n FROM {people} WHERE cur AND {USER} AND feature = {key}",
            people = self.people(m, f)?,
            key = lit(key)?,
        );
        let rows = q.sql(project, &sql).await?.rows;
        Ok(rows.first().map_or(0, |r| int(r, "n")))
    }

    /// Users and users who succeeded (when `success`: it declares a
    /// success event) per canonical role of the feature `key`, last 30
    /// days, most users first.
    pub(crate) fn roles_sql(
        &self,
        m: &FeatureMap,
        f: &Filters,
        key: &str,
        success: bool,
    ) -> Result<String> {
        let key = lit(key)?;
        let s = if success {
            "count(DISTINCT CASE WHEN successes > 0 THEN who END)"
        } else {
            "0"
        };
        let month = |n: &str| per_day(n, Span::days(30));
        let (u, s) = (month("count(DISTINCT who)"), month(s));
        Ok(format!(
            "SELECT coalesce(role, '(no role)') AS role, {u} AS u, {s} AS s \
             FROM {people} WHERE cur AND {USER} AND feature = {key} GROUP BY 1 ORDER BY u DESC LIMIT 20",
            people = self.people(m, f)?
        ))
    }

    /// The relations' counts over the last 30 days: per session, its first
    /// [`MAX_PER_SESSION`] declared features, added up in SQL.
    pub(crate) async fn relations(
        &self,
        q: &QueryEngine,
        project: &str,
        m: &FeatureMap,
        f: &Filters,
    ) -> Result<Counts> {
        if m.features.is_empty() {
            return Ok(Counts::default());
        }
        let declared = among("feature", m.features.iter().map(|x| x.key.as_str()))?;
        let (src, role, task) = (source(Some(m)), lookups(m).0, task(m)?);
        let (skip, rolled) = board_people::split(&self.sessions, self.now, 30, f, &role);
        let mut rows = format!(
            "SELECT session_id, feature, min(timestamp) AS first_ts, \
             sum(CASE WHEN {task} THEN 1 ELSE 0 END) AS successes \
             FROM {src} WHERE {w}{skip} AND session_id IS NOT NULL AND feature IS NOT NULL \
             GROUP BY session_id, feature",
            w = f.clause_at(30, self.now)?,
        );
        if let Some(w) = rolled {
            rows.push_str(&format!(
                " UNION ALL SELECT session_id, feature, first_ts, successes \
                 FROM session_feature_day WHERE {w}"
            ));
        }
        let with = format!(
            "WITH r AS ({rows}), \
             s AS (SELECT session_id, feature, min(first_ts) AS t, \
                   max(CASE WHEN successes > 0 THEN 1 ELSE 0 END) AS ok \
                   FROM r WHERE {declared} GROUP BY session_id, feature), \
             k AS (SELECT session_id, feature, t, ok FROM \
                   (SELECT session_id, feature, t, ok, \
                    row_number() OVER (PARTITION BY session_id ORDER BY t, feature) AS rk FROM s) x \
                   WHERE rk <= {MAX_PER_SESSION}) "
        );
        let total = format!("{with}SELECT count(DISTINCT session_id) AS n FROM r");
        let per =
            format!("{with}SELECT feature, count(*) AS n, sum(ok) AS ok FROM k GROUP BY feature");
        let pairs = format!(
            "{with}SELECT a.feature AS x, b.feature AS y, count(*) AS n, \
             sum(CASE WHEN a.t <= b.t THEN 1 ELSE 0 END) AS xf, \
             sum(CASE WHEN b.t <= a.t THEN 1 ELSE 0 END) AS yf, \
             sum(CASE WHEN a.t <= b.t THEN b.ok ELSE 0 END) AS y_after, \
             sum(CASE WHEN b.t <= a.t THEN a.ok ELSE 0 END) AS x_after, \
             sum(a.ok) AS x_ok, sum(b.ok) AS y_ok \
             FROM k a JOIN k b ON a.session_id = b.session_id AND a.feature < b.feature \
             GROUP BY a.feature, b.feature \
             ORDER BY n DESC, x, y LIMIT {MAX_PAIRS}"
        );
        let (t, p, x) = futures::join!(
            q.sql(project, &total),
            q.sql(project, &per),
            q.sql(project, &pairs)
        );
        let mut c = Counts {
            sessions: t?.rows.first().map_or(0, |r| int(r, "n")),
            ..Counts::default()
        };
        for r in &p?.rows {
            if let Some(k) = text(r, "feature") {
                c.features.insert(k, (int(r, "n"), int(r, "ok")));
            }
        }
        for r in &x?.rows {
            if let (Some(a), Some(b)) = (text(r, "x"), text(r, "y")) {
                let pair = Pair {
                    both: int(r, "n"),
                    x_first: int(r, "xf"),
                    y_first: int(r, "yf"),
                    y_ok_after: int(r, "y_after"),
                    x_ok_after: int(r, "x_after"),
                    x_ok: int(r, "x_ok"),
                    y_ok: int(r, "y_ok"),
                };
                c.pairs.insert((a, b), pair);
            }
        }
        Ok(c)
    }
}

/// Whether an event (feature resolved) is a task, as the rollups count
/// them (D-038): the map's success events, or any event with a feature
/// when it declares none.
fn task(m: &FeatureMap) -> Result<String> {
    let success = crate::board_sessions::success_features(Some(m), None)?;
    Ok(success.map_or_else(|| "feature IS NOT NULL".to_owned(), |(_, event)| event))
}

/// The distinct users per area of the map over the last 30 days of
/// `people`, `(none)` for the features without one; none when no feature
/// has an area.
fn areas_sql(m: &FeatureMap, people: &str) -> Result<Option<String>> {
    if m.features.iter().all(|x| x.area.is_none()) {
        return Ok(None);
    }
    let areas: Vec<(&str, &str)> = m
        .features
        .iter()
        .map(|x| (x.key.as_str(), x.area.as_deref().unwrap_or("(none)")))
        .collect();
    Ok(Some(format!(
        "SELECT area, count(DISTINCT who) AS n FROM \
         (SELECT who, {} AS area FROM {people} WHERE cur AND {USER}) a \
         WHERE area IS NOT NULL GROUP BY area",
        recoded("feature", &areas)?
    )))
}

/// The map's (feature, one it `requires`) pairs as rows of SQL `VALUES`:
/// one list, or on a large map several, each of which fits in a query. Far
/// fewer pairs fit than the rows one read returns.
fn rungs(m: &FeatureMap) -> Result<Vec<String>> {
    let pairs: std::collections::BTreeSet<(&str, &str)> = m
        .features
        .iter()
        .flat_map(|x| x.requires.iter().map(|r| (x.key.as_str(), r.as_str())))
        .collect();
    let mut lists: Vec<String> = Vec::new();
    for (to, from) in pairs {
        let row = format!("({}, {})", lit(to)?, lit(from)?);
        match lists.last_mut() {
            Some(l) if l.len() + row.len() + 2 <= MAX_KEYS => {
                l.push_str(", ");
                l.push_str(&row);
            }
            _ => lists.push(row),
        }
    }
    Ok(lists)
}

/// The relations between the map's features (#283, #483), alone: from the
/// session rollup for the closed days rolled up with the map version
/// `version` (none: every day from the events), and the events for the
/// rest. Most shared sessions first.
pub async fn feature_relations(
    q: &QueryEngine,
    project: &str,
    m: &FeatureMap,
    version: Option<i64>,
    f: &Filters,
) -> Result<Vec<Relation>> {
    let q = &q.with_params(&f.params()?);
    let days = MapDays::load(q, project, version).await?;
    let c = days.relations(q, project, m, f).await?;
    Ok(crate::relations::from_counts(m, &c))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::whole::tests::{engine, event};

    /// The queries on the `requires` fit in what one query may be, on the
    /// largest map, where each feature requires the one before.
    #[tokio::test]
    async fn a_large_map_has_its_ladder() {
        let key = |i: usize| format!("feature-with-a-long-name-{i:03}");
        let mut yaml = String::from("features:\n");
        for i in 0..openlens_featuremap::MAX_FEATURES {
            yaml.push_str(&format!(
                "  - key: {}\n    name: F{i}\n    entry: {{ routes: ['/f{i}'] }}\n",
                key(i)
            ));
            if i > 0 {
                yaml.push_str(&format!("    requires: [{}]\n", key(i - 1)));
            }
        }
        let map = openlens_featuremap::parse(&yaml).map.unwrap();
        // Two people use the second feature, one of them the first too.
        let all: Vec<_> = [("u1", "/f0"), ("u1", "/f1"), ("u2", "/f1")]
            .into_iter()
            .map(|(user, path)| {
                let mut e = event(user, &format!("s{path}"), "$pageview");
                e.path = Some(path.into());
                e
            })
            .collect();
        let (_dir, q) = engine(&all, 100);
        let f = Filters::default();
        let q = q.with_params(&f.params().unwrap());
        let days = MapDays::load(&q, "p", None).await.unwrap();
        let mut u = crate::maphealth::Usage::default();
        days.usage(&q, "p", &map, &f, &mut u).await.unwrap();
        assert_eq!(u.both, [(key(1), key(0), 1)]);
    }
}
