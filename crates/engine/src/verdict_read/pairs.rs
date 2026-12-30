//! Several releases, each compared with another one, in one read (#1367):
//! the better and worse counts of the list. [`super::sides`] reads every
//! release it is given at once, so ten comparisons cost the daily tables and
//! the events one pass, not ten.

use chrono::{DateTime, Utc};
use openlens_query::QueryEngine;

use super::{DAYS, Scope, measured, ordered, sides, visits};
use crate::Result;
use crate::audience::Audience;
use crate::releases::Release;
use crate::verdict::{self, Side};

/// How many measures are clearly better and clearly worse for each of
/// `pairs` (a release, and the one it is compared with), in their order:
/// the counts of [`super::compare_release`] with
/// [`super::Against::Release`]. None for a pair with a release that has no
/// traffic in the scope's environment.
///
/// The goals change neither: one on a measure compared anyway is not counted
/// twice, and the others (a mean) have no interval.
///
/// # Errors
/// A failed query.
pub(crate) async fn counts_of_pairs(
    q: &QueryEngine,
    project: &str,
    scope: Scope<'_>,
    releases: &[Release],
    pairs: &[(&str, &str)],
    now: DateTime<Utc>,
) -> Result<Vec<Option<(usize, usize)>>> {
    let Scope {
        environment,
        tz,
        map,
        ..
    } = scope;
    let ours: Vec<(DateTime<Utc>, &Release)> = ordered(releases, environment, tz)
        .into_iter()
        .filter(|(_, r)| {
            pairs
                .iter()
                .any(|(a, b)| r.release == *a || r.release == *b)
        })
        .collect();
    let names: Vec<&str> = ours.iter().map(|(_, r)| r.release.as_str()).collect();
    let Some((first, others)) = names.split_first() else {
        return Ok(vec![None; pairs.len()]);
    };
    let read = (now, DAYS);
    let mut all = sides(q, project, environment, map, read, (*first, others)).await?;
    let parts: Vec<visits::Part<'_>> = ours
        .iter()
        .map(|(start, r)| visits::Part {
            release: Some(&r.release),
            from: *start,
            to: crate::board_window::parse_local(&r.last_seen, tz).unwrap_or(now),
        })
        .collect();
    let performance = visits::read(q, project, environment, now, &parts).await?;
    let sides: Vec<Side> = names
        .iter()
        .zip(performance)
        .map(|(name, performance)| {
            let mut side = all.remove(*name).unwrap_or_else(|| Side {
                release: (*name).to_owned(),
                ..Side::default()
            });
            side.performance = performance;
            if let Some((m, _)) = map {
                verdict::set_stages(&mut side, m);
            }
            side
        })
        .collect();
    let side = |name: &str| sides.iter().find(|s| s.release == name);
    Ok(pairs
        .iter()
        .map(|(this, with)| {
            let (this, with) = (side(this)?, side(with)?);
            let with = measured(with).then_some(with);
            // Neither who makes the numbers nor the age changes a count.
            let report = verdict::compare(Audience::default(), environment, this, with, 0, &[]);
            Some((report.better, report.worse))
        })
        .collect())
}
