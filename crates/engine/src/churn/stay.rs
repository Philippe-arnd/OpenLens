//! How long users stay (#619): the survival curve of People › Retention.
//!
//! It is the curve of the churn report, without the rest of the report,
//! which reads the events of 90 days eight times. The curve needs two days
//! per user, their first and their last, and the daily tables have both
//! (#937, D-267).

use chrono::Utc;
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;

use super::line::{life_sql, user_rows};
use super::{SURVIVAL_AT, median_days, survival};
use crate::board_detail::role_of;
use crate::{Filters, Result, int, source};

/// How long the users who arrived in the last 90 days stay (D-275).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stay {
    /// The churn window used (days).
    pub window: i64,
    /// Users counted: those whose first visit ever is in the 90 days.
    pub users: i64,
    /// (days since the first visit, share still active), Kaplan–Meier.
    pub survival: Vec<(i64, f64)>,
    /// Median lifetime in days, when the curve crosses one half.
    pub median_days: Option<i64>,
}

/// [`Stay`] for the users `f` keeps, with the numbers of the churn report
/// ([`super::churn`]). Closed days come from `person_day`, whatever the map
/// they were rolled with: it has nothing to do with what an interaction is,
/// and the map in force names the role here.
///
/// # Errors
/// A failed query, or a filter that is not acceptable.
pub async fn stay(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
) -> Result<Stay> {
    let q = &q.with_params(&f.params()?);
    let now = Utc::now();
    let window = map.map_or(14, |m| i64::from(m.churn_days()));
    let cancel = match map.and_then(|m| m.churn_event.as_deref()) {
        Some(ev) => format!("event = {}", crate::lit(ev)?),
        None => "FALSE".to_owned(),
    };
    let (src, role) = (source(map), role_of(map));
    let days = crate::releases::rolled_days(q, project, now).await?;
    let rolled = crate::board_people::with_interactions(q, project, &days).await?;
    let rows = user_rows((&src, &role), &rolled, f, now, &cancel)?;
    let today = now.timestamp().div_euclid(86_400);
    // At most 90 lifetimes, gone or not. Someone who only cancelled has none.
    let sql = format!(
        "SELECT life, gone, count(*) AS n FROM \
         (SELECT {life} AS life, \
          CASE WHEN {today} - u.ld > {window} OR u.cancelled > 0 THEN 1 ELSE 0 END AS gone \
          FROM persons p RIGHT JOIN \
          (SELECT distinct_id, min(fd) AS fd, max(ld) AS ld, max(cancelled) AS cancelled \
           FROM ({rows}) AS d GROUP BY distinct_id) AS u ON p.person = u.distinct_id) AS l \
         WHERE life IS NOT NULL GROUP BY life, gone",
        life = life_sql(today),
    );
    let mut lives: Vec<(i64, bool)> = Vec::new();
    for r in &q.sql(project, &sql).await?.rows {
        let users = usize::try_from(int(r, "n")).unwrap_or(0);
        lives.extend(std::iter::repeat_n(
            (int(r, "life"), int(r, "gone") > 0),
            users,
        ));
    }
    Ok(Stay {
        window,
        users: lives.len() as i64,
        survival: survival(&lives, &SURVIVAL_AT),
        median_days: median_days(&lives),
    })
}
