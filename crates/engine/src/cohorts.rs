//! The people a follow-up question asks (#1131, D-186): one cohort chosen
//! by behaviour over the last [`DAYS`] days of production events. The
//! team's own people are left out, and so is anyone who already answered
//! or dismissed the survey, over the events' whole retention. The server
//! keeps the members in memory only, refreshed in the background, and
//! offers the survey to them alone.
//!
//! - `abandoned`: their last attempt has no success event since it began,
//!   and it is more than 30 minutes old: a task lasts 30 minutes at most
//!   (docs/kpis.md). An attempt begins at the step event or, without a
//!   step, at the first use of the feature in a session (D-279): the
//!   clicks that follow a success in its session, such as closing the
//!   dialog, are not another attempt.
//! - `at_risk`: every person seen on an account that passes the limits the
//!   question's author chose, days without activity and points of active
//!   users lost (D-217). A question stored before it had limits asks
//!   nobody, and says why.
//! - `churned`: sent the map's `churn_event`.
//! - `not_great`: their latest answer to the mood check is *Not great*.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use openlens_event::names::MOOD;
use openlens_featuremap::FeatureMap;
use openlens_flags::survey::Target;
use openlens_query::QueryEngine;

use crate::accounts::{self, Keep};
use crate::commands::Host;
use crate::{Filters, INTERACTION, NOT_SERVER, Result, before, bind, board_people, text};

/// The window the cohorts are read over: the 30 days of the unhappy
/// sessions (D-181).
pub const DAYS: i64 = crate::unhappy::DAYS;
/// The most people a cohort holds: the query engine's row limit.
pub const MAX_MEMBERS: usize = 10_000;
/// A task lasts 30 minutes at most (docs/kpis.md).
const TASK_SECS: i64 = 30 * 60;

/// A cohort read now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Members {
    /// Their distinct ids.
    pub ids: HashSet<String>,
    /// More people than [`MAX_MEMBERS`]: the others are not asked.
    pub capped: bool,
    /// Why nobody can be in it, when the map lacks what it needs.
    pub note: Option<String>,
}

impl Members {
    fn none(note: String) -> Self {
        Self {
            note: Some(note),
            ..Self::default()
        }
    }

    /// Its size, without the ids: what people see.
    #[must_use]
    pub fn size(&self) -> Size {
        Size {
            people: self.ids.len(),
            capped: self.capped,
            note: self.note.clone(),
        }
    }
}

/// How many people a cohort holds now.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct Size {
    /// People in it.
    pub people: usize,
    /// More than [`MAX_MEMBERS`]: the others are not asked.
    pub capped: bool,
    /// Why nobody can be in it, when the map lacks what it needs.
    pub note: Option<String>,
}

/// Where a cohort reads the days that are over, as [`board_people::split`]
/// gives them: what keeps the events to the other days, and the days read
/// from the daily tables. By default, everything comes from the events.
type Days = (String, Option<String>);

/// The people who left the feature `k` unfinished, its success event being
/// `ok` (both bound): each session's first use of it, compared with the
/// person's last success (D-279).
///
/// The days that are over come from their daily tables (D-314). Only their
/// success events are read as events: `success_day` holds the first of a
/// day, and the last one is needed. `session_feature_day` also holds the
/// sessions with a web vital or a scroll of the feature and no use of it:
/// one that starts after the last use is not an attempt.
///
/// A use without a session is in `person_day` alone, which has the first and
/// the last use of the day (#1277). It is told by a row without a session, or
/// by a use before the day's first session on the feature, or after its last
/// one. Between two sessions of one day, it cannot be told.
fn unfinished_sql(
    src: &str,
    w: &str,
    (skip, rolled): &Days,
    (k, ok): (&str, &str),
    cut: &str,
) -> String {
    let none = "CAST(NULL AS TIMESTAMP)";
    let mut rows = format!(
        "SELECT distinct_id, session_id, min(timestamp) AS began, max(timestamp) AS used, \
           {none} AS ok FROM {src} \
         WHERE {w}{skip} AND {NOT_SERVER} AND feature = {k} AND {INTERACTION} \
         GROUP BY distinct_id, session_id \
         UNION ALL SELECT distinct_id, session_id, min(timestamp) AS began, {none} AS used, \
           max(timestamp) AS ok FROM events \
         WHERE {w} AND {NOT_SERVER} AND event = {ok} GROUP BY distinct_id, session_id"
    );
    if let Some(rolled) = rolled {
        let of = format!("WHERE {rolled} AND person <> '$server' AND feature = {k}");
        rows.push_str(&format!(
            " UNION ALL SELECT distinct_id, CAST(NULL AS VARCHAR) AS session_id, \
               least(bare, CASE WHEN first_use < opened THEN first_use END, \
                 CASE WHEN used > closed THEN used END) AS began, used, {none} AS ok FROM \
               (SELECT distinct_id, min(bare) AS bare, min(first_use) AS first_use, max(used) AS used, \
                  min(opened) AS opened, max(closed) AS closed FROM \
                 (SELECT person AS distinct_id, date, \
                    CASE WHEN sessions = 0 THEN first_interaction_ts END AS bare, \
                    first_interaction_ts AS first_use, last_interaction_ts AS used, \
                    {none} AS opened, {none} AS closed FROM person_day \
                  {of} AND first_interaction_ts IS NOT NULL \
                  UNION ALL SELECT person AS distinct_id, date, {none} AS bare, {none} AS first_use, \
                    {none} AS used, first_ts AS opened, last_ts AS closed \
                  FROM session_feature_day {of}) AS e \
                GROUP BY distinct_id, date) AS d WHERE used IS NOT NULL \
             UNION ALL SELECT person AS distinct_id, session_id, first_ts AS began, \
               {none} AS used, {none} AS ok FROM session_feature_day {of}"
        ));
    }
    format!(
        "SELECT DISTINCT distinct_id FROM (SELECT distinct_id, used, ok, unnest(starts) AS began \
           FROM (SELECT distinct_id, max(used) AS used, max(ok) AS ok, array_agg(began) AS starts \
             FROM (SELECT distinct_id, session_id, min(began) AS began, max(used) AS used, \
                     max(ok) AS ok FROM ({rows}) r GROUP BY distinct_id, session_id) s \
             GROUP BY distinct_id) p \
           WHERE used IS NOT NULL AND used < {cut}) u \
         WHERE ok IS NULL OR (ok < began AND began <= used)"
    )
}

/// The SQL of the people in `target`'s cohort (one `distinct_id` column)
/// over `w`, its values bound in `params`; or why nobody can be.
fn cohort_sql(
    map: Option<&FeatureMap>,
    target: &Target,
    w: &str,
    days: &Days,
    params: &mut openlens_sqlgen::Params,
    now: DateTime<Utc>,
    at_risk: &[String],
) -> Result<std::result::Result<String, String>> {
    Ok(Ok(match target.cohort.as_str() {
        "abandoned" => {
            let Some(key) = target.feature.as_deref() else {
                return Ok(Err("No feature is named.".into()));
            };
            let Some(feature) = map.and_then(|m| m.features.iter().find(|x| x.key == key)) else {
                return Ok(Err(format!("The feature map has no feature {key}.")));
            };
            let Some(success) = feature.success.as_deref() else {
                return Ok(Err(format!(
                    "{} has no success event in the feature map, so nobody can be said to have left it unfinished.",
                    feature.name
                )));
            };
            let ok = bind(params, success)?;
            let cut = before(now, TASK_SECS);
            let Some(step) = target.step.as_deref() else {
                let k = bind(params, key)?;
                let src = crate::source(map);
                return Ok(Ok(unfinished_sql(&src, w, days, (&k, &ok), &cut)));
            };
            let s = bind(params, step)?;
            // Per person: when they last came to the step, and the last
            // success.
            format!(
                "SELECT distinct_id FROM (SELECT distinct_id, \
                   max(CASE WHEN event = {s} THEN timestamp END) AS used, \
                   max(CASE WHEN event = {ok} THEN timestamp END) AS ok \
                   FROM events WHERE {w} AND {NOT_SERVER} AND event IN ({s}, {ok}) \
                   GROUP BY distinct_id) u \
                 WHERE used IS NOT NULL AND used < {cut} AND (ok IS NULL OR ok < used)"
            )
        }
        "at_risk" => {
            if target.idle_days.is_none() && target.min_drop.is_none() {
                return Ok(Err(
                    "It does not say what makes an account at risk: edit the question and choose the days without activity, the points of active people lost, or both.".into(),
                ));
            }
            // An account name a query cannot carry is left out.
            let accounts: Vec<String> = at_risk
                .iter()
                .filter_map(|a| bind(params, a).ok())
                .collect();
            if accounts.is_empty() {
                return Ok(Err(String::new()));
            }
            format!(
                "SELECT DISTINCT distinct_id FROM events WHERE {w} AND {NOT_SERVER} AND {INTERACTION} \
                 AND account IN ({})",
                accounts.join(", ")
            )
        }
        "churned" => {
            let Some(event) = map.and_then(|m| m.churn_event.as_deref()) else {
                return Ok(Err(
                    "The feature map names no churn event (churn_event).".into()
                ));
            };
            let e = bind(params, event)?;
            format!(
                "SELECT DISTINCT distinct_id FROM events WHERE {w} AND {NOT_SERVER} AND event = {e}"
            )
        }
        "not_great" => {
            let level = crate::mood_score::level();
            format!(
                "SELECT distinct_id FROM (SELECT distinct_id, last_value(l ORDER BY timestamp) AS l \
                   FROM (SELECT distinct_id, timestamp, {level} AS l FROM events \
                         WHERE {w} AND event = '{MOOD}' AND {NOT_SERVER}) a \
                   WHERE l IS NOT NULL GROUP BY distinct_id) m WHERE l = 1"
            )
        }
        other => return Ok(Err(format!("No cohort is called {other}."))),
    }))
}

/// The [`Days`] of the cohort of `target`: the daily tables serve the one
/// that reads every use of a feature, for the days rolled up with the map
/// in force. The others read a few named events, or none.
async fn days(
    q: &QueryEngine,
    project: &str,
    map: Option<(&FeatureMap, i64)>,
    f: &Filters,
    target: &Target,
    now: DateTime<Utc>,
) -> Result<Days> {
    if target.cohort != "abandoned" || target.step.is_some() || map.is_none() {
        return Ok(Days::default());
    }
    let version = map.map(|(_, v)| v);
    let (people, sessions) = futures::try_join!(
        board_people::interaction_days_back(q, project, version, now, DAYS),
        board_people::rolled_days_back(q, project, "session_feature_day", version, now, DAYS),
    )?;
    let both: Vec<_> = people
        .into_iter()
        .filter(|d| sessions.contains(d))
        .collect();
    Ok(board_people::split(&both, now, DAYS, f, "role"))
}

/// The members, at `now`, of the cohort the survey `key` targets, with the
/// map in force and its version: the team and the people who already
/// answered or dismissed it left out.
///
/// # Errors
/// When the events or the people table cannot be read.
pub async fn members<H: Host>(
    host: &H,
    project: &str,
    map: Option<(&FeatureMap, i64)>,
    key: &str,
    target: &Target,
    now: DateTime<Utc>,
) -> Result<Members> {
    let f = Filters::default();
    let at_risk = if target.cohort == "at_risk" {
        let known = host
            .meta()
            .account_plans(project)
            .map_err(|e| openlens_query::QueryError::Storage(e.to_string()))?;
        let (activity, cut) = accounts::activity(host.query(), project, &f, now, None).await?;
        // An account the read was cut before is not one at risk.
        let (known, _) = accounts::readable(known, &activity, cut);
        let keep = Keep {
            idle_days: target.idle_days.map(i64::from),
            min_drop: target.min_drop.map(f64::from),
        };
        accounts::assemble(&known, &activity, now.date_naive())
            .0
            .into_iter()
            .filter(|a| keep.keeps(a))
            .map(|a| a.account)
            .collect()
    } else {
        Vec::new()
    };
    let mut params = f.params()?;
    let w = f.clause_at(DAYS, now)?;
    let days = days(host.query(), project, map, &f, target, now).await?;
    let map = map.map(|(m, _)| m);
    let who = match cohort_sql(map, target, &w, &days, &mut params, now, &at_risk)? {
        Ok(sql) => sql,
        Err(why) if why.is_empty() => return Ok(Members::default()),
        Err(why) => return Ok(Members::none(why)),
    };
    // Whoever answered or dismissed it, ever: once per person.
    let ever = f.clause_at(crate::capacity::EVENT_RETENTION_DAYS, now)?;
    // A literal, as in tracking.rs: a placeholder in a function's
    // arguments has no type to infer.
    let said = crate::lit(&format!("\"$survey\":\"{key}\""))?;
    let sql = format!(
        "SELECT distinct_id FROM ({who}) c WHERE distinct_id NOT IN \
         (SELECT distinct_id FROM events WHERE {ever} AND event = '$survey' \
          AND distinct_id IS NOT NULL AND strpos(properties, {said}) > 0){lasting}",
        // An id of one day cannot be asked anything the day after.
        lasting = crate::population::lasting(host.query().daily(project).await?),
    );
    let r = host.query().with_params(&params).sql(project, &sql).await?;
    Ok(Members {
        ids: r
            .rows
            .iter()
            .filter_map(|row| text(row, "distinct_id"))
            .collect(),
        capped: r.truncated,
        note: None,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn target(cohort: &str, feature: Option<&str>, step: Option<&str>) -> Target {
        Target {
            cohort: cohort.into(),
            feature: feature.map(Into::into),
            step: step.map(Into::into),
            idle_days: None,
            min_drop: None,
        }
    }

    fn sql(map: Option<&FeatureMap>, t: &Target) -> std::result::Result<String, String> {
        let mut p = Filters::default().params().unwrap();
        let (now, days) = (Utc::now(), Days::default());
        cohort_sql(map, t, "true", &days, &mut p, now, &["acme".into()]).unwrap()
    }

    #[test]
    fn a_cohort_the_map_cannot_tell_says_why() {
        let map = openlens_featuremap::parse(
            "features:\n  - key: export\n    name: Export\n    entry: {routes: ['/export']}\n  - key: share\n    name: Share\n    success: shared\n    entry: {routes: ['/share']}\n",
        )
        .map
        .unwrap();
        let why = sql(Some(&map), &target("abandoned", Some("export"), None)).unwrap_err();
        assert!(why.contains("Export has no success event"), "{why}");
        let why = sql(Some(&map), &target("abandoned", Some("nope"), None)).unwrap_err();
        assert!(why.contains("no feature nope"), "{why}");
        let why = sql(Some(&map), &target("churned", None, None)).unwrap_err();
        assert!(why.contains("no churn event"), "{why}");
        // A step reads that event alone; no step, the whole feature.
        let step = sql(
            Some(&map),
            &target("abandoned", Some("share"), Some("share_opened")),
        )
        .unwrap();
        assert!(
            step.contains("FROM events") && step.contains("event IN"),
            "{step}"
        );
        let any = sql(Some(&map), &target("abandoned", Some("share"), None)).unwrap();
        assert!(any.contains("feature = "), "{any}");
        assert!(
            sql(None, &target("not_great", None, None))
                .unwrap()
                .contains("l = 1")
        );
        // At risk needs its author's limits (#1147).
        let mut at_risk = target("at_risk", None, None);
        let why = sql(None, &at_risk).unwrap_err();
        assert!(why.contains("what makes an account at risk"), "{why}");
        at_risk.min_drop = Some(30);
        assert!(sql(None, &at_risk).unwrap().contains("account IN"));
    }
    /// Closing the dialog after the export is no new export: only an
    /// attempt that began after the last success can be an unfinished one.
    #[tokio::test]
    async fn a_click_after_the_success_does_not_leave_the_task_unfinished() {
        use crate::whole::tests::{engine, event};
        let map = openlens_featuremap::parse(
            "features:\n  - key: share\n    name: Share\n    success: shared\n    entry: {routes: ['/share']}\n",
        )
        .map
        .unwrap();
        // One event of the feature, `at` seconds after an hour ago.
        let on = |who: &str, session: &str, name: &str, at: i64| {
            let mut e = event(who, session, name);
            e.uuid = format!("{who}-{session}-{name}-{at}");
            e.path = Some("/share".into());
            e.timestamp += chrono::Duration::seconds(at);
            e
        };
        let done = |who: &str| {
            vec![
                on(who, "s1", "$pageview", 0),
                on(who, "s1", "shared", 10),
                on(who, "s1", "$click", 12),
            ]
        };
        // Done; done, then tried again; done, then at it now; never done.
        let mut all: Vec<_> = ["done", "again", "busy"]
            .into_iter()
            .flat_map(done)
            .collect();
        all.push(on("again", "s2", "$pageview", 1_200));
        all.push(on("busy", "s2", "$pageview", 3_500));
        all.push(on("stuck", "s1", "$pageview", 0));
        // Done, says the server, which knows no session.
        let mut told = done("told");
        told[1].session_id = None;
        all.extend(told);
        let (_dir, q) = engine(&all, 100);

        let f = Filters::default();
        let (mut p, now) = (f.params().unwrap(), Utc::now());
        let w = f.clause_at(DAYS, now).unwrap();
        let t = target("abandoned", Some("share"), None);
        let sql = cohort_sql(Some(&map), &t, &w, &Days::default(), &mut p, now, &[]);
        let sql = sql.unwrap().unwrap();
        let rows = q.with_params(&p).sql("p", &sql).await.unwrap().rows;
        let mut left: Vec<String> = rows.iter().filter_map(|r| text(r, "distinct_id")).collect();
        left.sort();
        assert_eq!(left, ["again", "stuck"]);
    }
}
