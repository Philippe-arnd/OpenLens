//! How long users stay (#619): the survival curve of People › Retention.
//!
//! It is the curve of the churn report, without the rest of the report,
//! which reads the events of 90 days eight times. The curve needs two days
//! per user, their first and their last, and the daily tables have both
//! (#937, D-267, D-328).

use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;

use super::{curve, followed, median_days};
use crate::{Filters, Result, spans};

/// How long the users who arrived in the last 90 days stay (D-275).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stay {
    /// The churn window used (days).
    pub window: i64,
    /// Users counted: those whose first visit ever is in the 90 days.
    pub users: i64,
    /// (days since the first visit, share still active), Kaplan–Meier, up to
    /// `followed_days`.
    pub survival: Vec<(i64, f64)>,
    /// The longest time that one of them was followed, in days since their
    /// first visit; none without anyone.
    pub followed_days: Option<i64>,
    /// Median lifetime in days, when the curve crosses one half.
    pub median_days: Option<i64>,
}

/// [`Stay`] for the users `f` keeps, with the numbers of the churn report
/// ([`super::churn`]), from the scan of the people that the other blocks of
/// the page share (D-328).
///
/// # Errors
/// A failed query, or a filter that is not acceptable.
pub async fn stay(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
) -> Result<Stay> {
    let window = map.map_or(14, |m| i64::from(m.churn_days()));
    let people = spans::people(q, project, map, f, spans::BACK).await?;
    let gone = |life: &spans::Life| life.cancelled || life.since > window;
    let lives: Vec<(i64, bool)> = people
        .lives
        .iter()
        .flat_map(|(life, n)| std::iter::repeat_n((life.days, gone(life)), *n))
        .collect();
    let longest = people.lives.keys();
    let longest = longest.map(|l| followed(l.days, l.since, gone(l))).max();
    Ok(Stay {
        window,
        users: lives.len() as i64,
        survival: curve(&lives, longest),
        followed_days: longest,
        median_days: median_days(&lives),
    })
}
