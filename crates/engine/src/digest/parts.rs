//! The parts of a digest that each view reads over its last days: the same
//! reads, over the digest's own week (#1444).

use std::collections::BTreeMap;

use chrono::Duration;

use super::Week;
use crate::commands::{Error, Host};
use crate::digest_week::{FeedbackWeek, clean};
use crate::feedback::{Source, items_where};
use crate::frictions::Group;
use crate::{Filters, Result};

/// How long recordings are kept: a week before that has none is not a week
/// without frictions.
const RECORDINGS: Duration = Duration::days(30);

/// The friction groups of the week's recorded sessions, against the week
/// before; none when the recordings of these two weeks are gone.
///
/// # Errors
/// The recordings cannot be read.
pub(crate) async fn frictions<H: Host>(
    host: &H,
    project: &str,
    week: &Week,
) -> std::result::Result<Option<Vec<Group>>, Error> {
    if Duration::seconds(week.before().start) > RECORDINGS {
        return Ok(None);
    }
    let p = host.project(project).await.ok_or(Error::NotFound)?;
    crate::commands::frictions::of_week(host, &p, week.whole_end())
        .await
        .map(Some)
}

/// The week's feedback, in numbers; none when there was none.
///
/// # Errors
/// The events cannot be read.
pub(crate) async fn feedback<H: Host>(
    host: &H,
    project: &str,
    week: &Week,
) -> Result<Option<FeedbackWeek>> {
    let f = Filters::default();
    let map = host.feature_map(project).await.map(|(m, _)| m);
    let w = f.clause_span(week.span(), week.now())?;
    let (items, _) = items_where(host.query(), project, map.as_ref(), &f, &w).await?;
    let said: Vec<_> = items
        .into_iter()
        .filter(|i| i.source == Source::Feedback)
        .collect();
    if said.is_empty() {
        return Ok(None);
    }
    let ratings: Vec<i64> = said.iter().filter_map(|i| i.rating).collect();
    let mut features: BTreeMap<&str, i64> = BTreeMap::new();
    for key in said.iter().filter_map(|i| i.feature.as_deref()) {
        *features.entry(key).or_default() += 1;
    }
    Ok(Some(FeedbackWeek {
        total: said.len() as i64,
        mean: (!ratings.is_empty())
            .then(|| ratings.iter().sum::<i64>() as f64 / ratings.len() as f64),
        low: ratings.iter().filter(|r| **r <= 2).count() as i64,
        // The first of two equal ones.
        top: features
            .into_iter()
            .reduce(|a, b| if b.1 > a.1 { b } else { a })
            .map(|(key, n)| (clean(key), n)),
    }))
}
