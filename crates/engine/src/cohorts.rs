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

use crate::accounts::{self, Keep};
use crate::commands::Host;
use crate::{Filters, INTERACTION, NOT_SERVER, Result, before, bind, text};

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

/// The SQL of the people in `target`'s cohort (one `distinct_id` column)
/// over `w`, its values bound in `params`; or why nobody can be.
fn cohort_sql(
    map: Option<&FeatureMap>,
    target: &Target,
    w: &str,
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
            // Per person, and per session without a step: when the attempt
            // began, the last use and the last success.
            let (src, used, keep, began, per) = match target.step.as_deref() {
                Some(step) => {
                    let s = bind(params, step)?;
                    (
                        "events".to_owned(),
                        format!("event = {s}"),
                        format!("event IN ({s}, {ok})"),
                        format!("max(CASE WHEN event = {s} THEN timestamp END)"),
                        "distinct_id",
                    )
                }
                None => {
                    let k = bind(params, key)?;
                    let used = format!("(feature = {k} AND {INTERACTION})");
                    (
                        crate::source(map),
                        used.clone(),
                        format!("({used} OR event = {ok})"),
                        "min(timestamp)".to_owned(),
                        "distinct_id, session_id",
                    )
                }
            };
            let cut = before(now, TASK_SECS);
            format!(
                "SELECT distinct_id FROM (SELECT distinct_id, max(began) AS began, max(used) AS used, max(ok) AS ok \
                   FROM (SELECT distinct_id, {began} AS began, \
                         max(CASE WHEN {used} THEN timestamp END) AS used, \
                         max(CASE WHEN event = {ok} THEN timestamp END) AS ok \
                         FROM {src} WHERE {w} AND {NOT_SERVER} AND {keep} GROUP BY {per}) a \
                   GROUP BY distinct_id) u \
                 WHERE used IS NOT NULL AND used < {cut} AND (ok IS NULL OR ok < began)"
            )
        }
        "at_risk" => {
            if target.idle_days.is_none() && target.min_drop.is_none() {
                return Ok(Err(
                    "It does not say what makes an account at risk: edit the question and choose the days without activity, the points of active users lost, or both.".into(),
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

/// The members, at `now`, of the cohort the survey `key` targets: the
/// team and the people who already answered or dismissed it left out.
///
/// # Errors
/// When the events or the people table cannot be read.
pub async fn members<H: Host>(
    host: &H,
    project: &str,
    map: Option<&FeatureMap>,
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
        let (activity, _) = accounts::activity(host.query(), project, &f, now, None).await?;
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
    let who = match cohort_sql(map, target, &w, &mut params, now, &at_risk)? {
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
          AND distinct_id IS NOT NULL AND strpos(properties, {said}) > 0)"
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
        cohort_sql(map, t, "true", &mut p, Utc::now(), &["acme".into()]).unwrap()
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
        let sql = cohort_sql(Some(&map), &t, &w, &mut p, now, &[]);
        let sql = sql.unwrap().unwrap();
        let rows = q.with_params(&p).sql("p", &sql).await.unwrap().rows;
        let mut left: Vec<String> = rows.iter().filter_map(|r| text(r, "distinct_id")).collect();
        left.sort();
        assert_eq!(left, ["again", "stuck"]);
    }
}
