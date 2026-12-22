//! *Since your visit* (#1060, D-168): what changed on the board since a
//! dashboard user last looked at it. Each view of the board page stores
//! what it showed (its focus cards, its releases, the goals reached), as
//! short hashes, per user, project and environment. A view
//! [`GAP_SECS`] or more after the last one starts a new visit: the last
//! one becomes the visit compared with. The strip then counts the cards,
//! releases and reached goals that visit did not show. Share links and
//! the API record nothing.

use chrono::{DateTime, Utc};
use openlens_meta::{BoardVisit, Meta};

use crate::Board;
use crate::commands::short_hash;

/// A view this long after the last one is a new visit (30 minutes).
pub const GAP_SECS: i64 = 30 * 60;
/// The most hashes kept per visit.
pub const MAX_KEYS: usize = 64;

/// What changed since the visit compared with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SinceVisit {
    /// When that visit was (its last view).
    pub at: DateTime<Utc>,
    /// Focus cards it did not show.
    pub new_cards: usize,
    /// Releases first listed since.
    pub releases: usize,
    /// Of them, the newest when its verdict is worse (0 or 1: only the
    /// newest release is judged on the board).
    pub worse: usize,
    /// Goals reached since (their KPI labels).
    pub goals: Vec<String>,
}

impl SinceVisit {
    /// Nothing to say: the strip is left out.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.new_cards == 0 && self.releases == 0 && self.goals.is_empty()
    }
}

/// What a board shows, keyed: its focus cards, its releases and its
/// reached goals, unhashed.
fn shown(b: &Board) -> Vec<String> {
    let mut out: Vec<String> = b.focus_cards().iter().map(|c| c.key()).collect();
    out.extend(b.releases.iter().map(|r| format!("release:{}", r.release)));
    out.extend(
        b.in_flight
            .goals
            .iter()
            .filter(|g| g.status.as_deref() == Some("reached"))
            .map(|g| format!("goal:{}:{}", g.label, g.target)),
    );
    out
}

/// The hashes of what `b` shows, comma-separated, at most [`MAX_KEYS`].
#[must_use]
pub fn keys(b: &Board) -> String {
    shown(b)
        .iter()
        .take(MAX_KEYS)
        .map(|k| short_hash(k))
        .collect::<Vec<_>>()
        .join(",")
}

/// What `b` shows that the visit at `at`, which showed `before`
/// ([`keys`]), did not.
#[must_use]
pub fn compare(b: &Board, at: DateTime<Utc>, before: &str) -> SinceVisit {
    let seen: std::collections::BTreeSet<&str> = before.split(',').collect();
    let new = |k: &str| !seen.contains(short_hash(k).as_str());
    let new_cards = b.focus_cards().iter().filter(|c| new(&c.key())).count();
    let fresh: Vec<&str> = b
        .releases
        .iter()
        .map(|r| r.release.as_str())
        .filter(|r| new(&format!("release:{r}")))
        .collect();
    let worse = usize::from(
        b.release_lead()
            .is_some_and(|l| fresh.contains(&l.release.as_str())),
    );
    let goals = b
        .in_flight
        .goals
        .iter()
        .filter(|g| g.status.as_deref() == Some("reached"))
        .filter(|g| new(&format!("goal:{}:{}", g.label, g.target)))
        .map(|g| g.label.clone())
        .collect();
    SinceVisit {
        at,
        new_cards,
        releases: fresh.len(),
        worse,
        goals,
    }
}

/// Record that `user` viewed board `b` of `project` in `environment` at
/// `now`, and say what changed since their previous visit; none on a
/// first visit or when nothing changed.
///
/// # Errors
/// When the metadata store cannot be read or written.
pub fn visit(
    meta: &Meta,
    (user, project, environment): (&str, &str, &str),
    b: &Board,
    now: DateTime<Utc>,
) -> openlens_meta::Result<Option<SinceVisit>> {
    let t = now.timestamp();
    let seen_keys = keys(b);
    let row = match meta.board_visit(user, project, environment)? {
        None => BoardVisit {
            seen_at: t,
            seen_keys,
            since_at: None,
            since_keys: None,
        },
        Some(v) if t - v.seen_at >= GAP_SECS => BoardVisit {
            seen_at: t,
            seen_keys,
            since_at: Some(v.seen_at),
            since_keys: Some(v.seen_keys),
        },
        Some(v) => BoardVisit {
            seen_at: t,
            seen_keys,
            ..v
        },
    };
    meta.set_board_visit(user, project, environment, &row)?;
    let since = match (row.since_at, row.since_keys.as_deref()) {
        (Some(at), Some(before)) => DateTime::from_timestamp(at, 0)
            .map(|at| compare(b, at, before))
            .filter(|s| !s.is_empty()),
        _ => None,
    };
    Ok(since)
}

/// `user` has read the strip: their last view becomes the visit
/// compared with, so it says nothing until the board changes.
///
/// # Errors
/// When the metadata store cannot be read or written.
pub fn dismiss(
    meta: &Meta,
    (user, project, environment): (&str, &str, &str),
) -> openlens_meta::Result<()> {
    if let Some(v) = meta.board_visit(user, project, environment)? {
        let row = BoardVisit {
            since_at: Some(v.seen_at),
            since_keys: Some(v.seen_keys.clone()),
            ..v
        };
        meta.set_board_visit(user, project, environment, &row)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Insight, ReleaseRow};

    fn board(cards: &[&str], releases: &[&str]) -> Board {
        Board {
            insights: cards
                .iter()
                .map(|s| Insight {
                    kind: "stick_driver",
                    title: (*s).into(),
                    evidence: String::new(),
                    next_step: String::new(),
                    score: 1.0,
                    subject: (*s).into(),
                    figure: None,
                })
                .collect(),
            releases: releases
                .iter()
                .map(|r| ReleaseRow {
                    release: (*r).into(),
                    ..ReleaseRow::default()
                })
                .collect(),
            ..Board::default()
        }
    }

    const WHO: (&str, &str, &str) = ("u1", "p", "production");

    /// The first visit says nothing; a view within the same visit keeps
    /// the visit compared with; a later visit counts what is new since
    /// the last view; reading the strip clears it.
    #[test]
    fn a_new_visit_counts_what_the_last_one_did_not_show() {
        let m = Meta::in_memory().unwrap();
        let t0 = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        let first = board(&["a"], &["v1"]);
        assert_eq!(visit(&m, WHO, &first, t0).unwrap(), None);
        // A minute later, the same board: same visit, nothing new.
        let soon = t0 + chrono::Duration::minutes(1);
        assert_eq!(visit(&m, WHO, &first, soon).unwrap(), None);
        // The next day: one more card and a new release.
        let next = board(&["a", "b"], &["v2", "v1"]);
        let later = t0 + chrono::Duration::days(1);
        let s = visit(&m, WHO, &next, later).unwrap().unwrap();
        assert_eq!((s.new_cards, s.releases), (1, 1));
        assert_eq!(s.at, soon, "compared with the last view of that visit");
        // Viewed again within the visit: still said.
        let again = later + chrono::Duration::minutes(5);
        assert!(visit(&m, WHO, &next, again).unwrap().is_some());
        // Read: cleared, until the board changes.
        dismiss(&m, WHO).unwrap();
        let after = again + chrono::Duration::minutes(1);
        assert_eq!(visit(&m, WHO, &next, after).unwrap(), None);
        // Another user's visits are their own.
        let other = ("u2", "p", "production");
        assert_eq!(visit(&m, other, &next, after).unwrap(), None);
    }
}
