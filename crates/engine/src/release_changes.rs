//! The better and worse counts of each release of the list (#1367, D-398):
//! each of the newest releases of an environment compared with the one
//! before it, as `releases.report` does with `with`.
//!
//! No page waits for them. The list shows those that are kept, and asks the
//! server to compare the others behind the pages, all in one read
//! ([`crate::verdict_read::counts_of_pairs`]).
//!
//! A release that is **over** (neither it nor the one before it had an event
//! since the last closed day) does not change any more: it is compared once.
//! The others are compared again after an hour, while somebody reads the
//! list. An erasure or an import drops them all ([`openlens_query::Kept`]);
//! another map version, or the first person identified, is another key.

use std::collections::HashMap;
use std::convert::Infallible;
use std::time::Duration;

use chrono::{DateTime, Utc};
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::releases::{Releases, local};
use crate::verdict_read::{Scope, counts_of_pairs, ordered};
use crate::{Result, any_person};

/// Releases of the list with counts, the newest ones: a protection of the
/// server. The others are compared when their report is opened.
pub const MOST: usize = 10;

/// The names they are kept under, and that a failure is.
const NAME: &str = "release changes";
const FAILED: &str = "release changes failed";

/// How often a release still in use is compared again.
const AGAIN: Duration = Duration::from_secs(3_600);
/// How long the counts of a release that is over are kept: the 90 days that
/// the list shows it.
const OVER: Duration = Duration::from_secs(90 * 86_400);
/// How long the server waits after a failure.
pub(crate) const RESTS: Duration = Duration::from_secs(600);

/// Whether a release of the list has its counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// It has.
    Compared,
    /// The server compares it now, for the next reader.
    NotComparedYet,
    /// Nothing to compare it with: no release came before it in the
    /// environment over the days read.
    NoReleaseBefore,
    /// The last attempt failed. The server tries again later.
    Failed,
}

/// The better and worse counts of one release of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReleaseChanges {
    /// Whether the counts are there, and if not, why.
    pub state: State,
    /// The release before it in the environment, that it is compared with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub with: Option<String>,
    /// Measures that are clearly better: the interval of the difference
    /// leaves out zero.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub better: Option<usize>,
    /// Measures that are clearly worse.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worse: Option<usize>,
    /// When it was compared (`YYYY-MM-DD HH:MM`, in the list's `timezone`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compared_at: Option<String>,
}

/// The counts of one release, as they are kept.
#[derive(Debug, Clone, Copy)]
struct Counted {
    better: usize,
    worse: usize,
    at: DateTime<Utc>,
}

/// A release of the list, and the one before it.
struct Pair {
    release: String,
    with: Option<String>,
    /// The keys its counts can be under, the one of now first. Empty without
    /// a release before it.
    keys: Vec<String>,
    /// How long they are kept.
    keep: Duration,
}

/// The newest [`MOST`] releases of `releases` with traffic in the scope's
/// environment, newest first, each with the one before it, and how many
/// older ones are left out.
async fn pairs(
    q: &QueryEngine,
    project: &str,
    scope: &Scope<'_>,
    releases: &Releases,
    now: DateTime<Utc>,
) -> Result<(Vec<Pair>, usize)> {
    let ours = ordered(&releases.releases, scope.environment, scope.tz);
    if ours.is_empty() {
        return Ok((Vec::new(), 0));
    }
    // Who counts as a user changes with the first person identified (D-191).
    let anyone = any_person(q, project).await?;
    let means = format!(
        "{:?} {:?} {anyone}",
        scope.environment,
        scope.map.map(|(_, v)| v)
    );
    let closed = openlens_query::last_closed(now);
    let hour = now.timestamp().div_euclid(3_600);
    let last = |x: &crate::releases::Release| {
        crate::board_window::parse_local(&x.last_seen, scope.tz).unwrap_or(now)
    };
    let out = (0..ours.len()).rev().take(MOST).filter_map(|i| {
        let (_, this) = ours.get(i)?;
        let Some((_, before)) = i.checked_sub(1).and_then(|i| ours.get(i)) else {
            return Some(Pair {
                release: this.release.clone(),
                with: None,
                keys: Vec::new(),
                keep: Duration::ZERO,
            });
        };
        let names = format!("{means} {:?} {:?}", this.release, before.release);
        // Those of this hour, else of the one before.
        let live = [hour, hour - 1].map(|h| format!("{names} hour {h}"));
        let (a, b) = (last(this), last(before));
        let over = a.max(b).date_naive() < closed;
        let once = over.then(|| format!("{names} over {} {}", a.timestamp(), b.timestamp()));
        Some(Pair {
            release: this.release.clone(),
            with: Some(before.release.clone()),
            keys: once.into_iter().chain(live).collect(),
            keep: if over { OVER } else { 2 * AGAIN },
        })
    });
    Ok((out.collect(), ours.len().saturating_sub(MOST)))
}

/// Put the counts that are kept on `releases`. Says whether the server has
/// some to compare. Nothing is compared here.
///
/// # Errors
/// A failed query.
pub(crate) async fn put(
    q: &QueryEngine,
    project: &str,
    scope: &Scope<'_>,
    releases: &mut Releases,
    now: DateTime<Utc>,
) -> Result<bool> {
    let (pairs, left_out) = pairs(q, project, scope, releases, now).await?;
    let failed = q
        .kept()
        .peek::<()>(project, FAILED, scope.environment.to_owned())
        .is_some();
    let mut to_compare = false;
    let mut changes: HashMap<String, ReleaseChanges> = HashMap::new();
    for pair in pairs {
        let kept = pair.keys.iter().enumerate().find_map(|(i, key)| {
            let kept = q.kept().peek::<Counted>(project, NAME, key.clone())?;
            Some((i, kept.value))
        });
        // Those of an earlier hour are shown, and compared again.
        to_compare |= pair.with.is_some() && kept.is_none_or(|(i, _)| i > 0);
        let counted = kept.map(|(_, counted)| counted);
        let state = match (&pair.with, counted) {
            (None, _) => State::NoReleaseBefore,
            (_, Some(_)) => State::Compared,
            _ if failed => State::Failed,
            _ => State::NotComparedYet,
        };
        let shown = ReleaseChanges {
            state,
            with: pair.with,
            better: counted.map(|c| c.better),
            worse: counted.map(|c| c.worse),
            compared_at: counted.map(|c| local(c.at.timestamp() as f64, scope.tz)),
        };
        changes.insert(pair.release, shown);
    }
    for x in &mut releases.releases {
        if x.environment == scope.environment && x.events > 0 {
            x.changes = changes.remove(&x.release);
        }
    }
    releases.changes_left_out = left_out;
    Ok(to_compare && !failed && q.keeps_long())
}

/// Compare the releases of the list whose counts are not kept, in one read,
/// and keep them. Returns how many were compared.
///
/// # Errors
/// A failed query: nothing is kept, and the list says so for a while.
pub(crate) async fn compare(
    q: &QueryEngine,
    project: &str,
    scope: Scope<'_>,
    releases: &Releases,
    now: DateTime<Utc>,
) -> Result<usize> {
    let done = compare_now(q, project, scope, releases, now).await;
    if done.is_err() {
        let key = scope.environment.to_owned();
        let failed = async { Ok::<_, Infallible>(()) };
        let _ = q.kept().get(project, FAILED, key, |_| RESTS, failed).await;
    }
    done
}

async fn compare_now(
    q: &QueryEngine,
    project: &str,
    scope: Scope<'_>,
    releases: &Releases,
    now: DateTime<Utc>,
) -> Result<usize> {
    let (pairs, _) = pairs(q, project, &scope, releases, now).await?;
    let kept = q.kept();
    let missing: Vec<(&Pair, &str, &String)> = pairs
        .iter()
        .filter_map(|p| Some((p, p.with.as_deref()?, p.keys.first()?)))
        .filter(|(_, _, key)| {
            let key = (*key).clone();
            kept.peek::<Counted>(project, NAME, key).is_none()
        })
        .collect();
    if missing.is_empty() {
        return Ok(0);
    }
    let asked: Vec<(&str, &str)> = missing
        .iter()
        .map(|(p, with, _)| (p.release.as_str(), *with))
        .collect();
    let read = counts_of_pairs(q, project, scope, &releases.releases, &asked, now);
    let counts = Box::pin(read).await?;
    let mut compared = 0;
    for ((pair, _, key), counts) in missing.into_iter().zip(counts) {
        let Some((better, worse)) = counts else {
            continue;
        };
        let counted = Counted {
            better,
            worse,
            at: now,
        };
        // Read before an erasure or an import: not to be kept.
        let on = q.keeps_long() && !kept.forgotten_since(project, now);
        let keep = if on { pair.keep } else { Duration::ZERO };
        let value = async { Ok::<_, Infallible>(counted) };
        let _ = kept.get(project, NAME, key.clone(), |_| keep, value).await;
        compared += 1;
    }
    Ok(compared)
}

#[cfg(test)]
mod tests;
