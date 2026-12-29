//! *Since your visit* (#1060, D-168): what changed on the board since a
//! dashboard user last looked at it. Each view of the board page stores
//! what it showed (its releases, the goals reached), as short hashes, per
//! user, project and environment. A view [`GAP_SECS`] or more after the
//! last one starts a new visit: the last one becomes the visit compared
//! with. The strip then counts the releases and reached goals that visit
//! did not show, and the findings written or revised since it (#1148,
//! D-212). Share links and the API record nothing.

use chrono::{DateTime, Utc};
use openlens_meta::{BoardVisit, Meta};

use crate::Board;
use crate::commands::short_hash;
use crate::findings::{Finding, Kind};

/// A view this long after the last one is a new visit (30 minutes).
pub const GAP_SECS: i64 = 30 * 60;
/// The most hashes kept per visit.
pub const MAX_KEYS: usize = 64;

/// What changed since the visit compared with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SinceVisit {
    /// When that visit was (its last view).
    pub at: DateTime<Utc>,
    /// Open findings written or revised since.
    pub findings: usize,
    /// Releases first listed since.
    pub releases: usize,
    /// Of them, those an open finding says regressed.
    pub worse: usize,
    /// Goals reached since (their KPI labels).
    pub goals: Vec<String>,
}

impl SinceVisit {
    /// Nothing to say: the strip is left out.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.findings == 0 && self.releases == 0 && self.goals.is_empty()
    }
}

/// One thing a board shows: its kind (`r` a release, `g` a reached goal),
/// its key and what the line names it by (a release, a goal's label).
struct Item {
    kind: char,
    key: String,
    label: String,
}

impl Item {
    /// What is stored: the kind and a short hash of the key.
    fn stored(&self) -> String {
        format!("{}{}", self.kind, short_hash(&self.key))
    }
}

/// What `b` shows, in order (its releases, its reached goals), at most
/// [`MAX_KEYS`]: [`keys`] stores these and [`compare`] reads these, so an
/// item past the cap is neither stored nor new.
fn shown(b: &Board) -> Vec<Item> {
    let releases = b.newest_releases.iter().map(|r| Item {
        kind: 'r',
        key: format!("release:{}", r.release),
        label: r.release.clone(),
    });
    let goals = b
        .in_flight
        .goals
        .iter()
        .filter(|g| g.status.as_deref() == Some("reached"))
        .map(|g| Item {
            kind: 'g',
            key: format!("goal:{}:{}", g.label, g.target),
            label: g.label.clone(),
        });
    releases.chain(goals).take(MAX_KEYS).collect()
}

/// What `b` shows, stored ([`shown`]), comma-separated.
#[must_use]
pub fn keys(b: &Board) -> String {
    let out: Vec<String> = shown(b).iter().map(Item::stored).collect();
    out.join(",")
}

/// Whether a finding was written or revised after `at`.
fn written_after(f: &Finding, at: DateTime<Utc>) -> bool {
    DateTime::parse_from_rfc3339(&f.latest.at).is_ok_and(|w| w > at)
}

/// What `b` shows that the visit at `at`, which stored `before`
/// ([`keys`]), did not.
#[must_use]
pub fn compare(b: &Board, at: DateTime<Utc>, before: &str) -> SinceVisit {
    let seen: std::collections::BTreeSet<&str> = before.split(',').collect();
    let mut out = SinceVisit {
        at,
        findings: b
            .analysed
            .findings
            .iter()
            .filter(|f| written_after(f, at))
            .count(),
        releases: 0,
        worse: 0,
        goals: Vec::new(),
    };
    let mut fresh: Vec<String> = Vec::new();
    for item in shown(b) {
        if seen.contains(item.stored().as_str()) {
            continue;
        }
        match item.kind {
            'r' => fresh.push(item.label),
            'g' => out.goals.push(item.label),
            _ => {}
        }
    }
    out.releases = fresh.len();
    let regressed = |r: &String| {
        b.analysed.findings.iter().any(|f| {
            f.kind == Kind::Release && f.subject == *r && f.latest.said.conclusion == "regressed"
        })
    };
    out.worse = fresh.iter().filter(|r| regressed(r)).count();
    out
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
    let previous = meta.board_visit(user, project, environment)?;
    let seen_keys = keys(b);
    let row = match previous {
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
    use crate::ReleaseMarker;
    use crate::findings::tests::on_release;

    fn board(releases: &[&str]) -> Board {
        Board {
            newest_releases: releases
                .iter()
                .map(|r| ReleaseMarker {
                    release: (*r).into(),
                    ..ReleaseMarker::default()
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
        let first = board(&["v1"]);
        assert_eq!(visit(&m, WHO, &first, t0).unwrap(), None);
        // A minute later, the same board: same visit, nothing new.
        let soon = t0 + chrono::Duration::minutes(1);
        assert_eq!(visit(&m, WHO, &first, soon).unwrap(), None);
        // The next day: a finding written since, one older, a new release.
        let mut next = board(&["v2", "v1"]);
        for hours in [-1, 1] {
            let mut f = on_release("v1", "healthy", None);
            f.latest.at = (soon + chrono::Duration::hours(hours)).to_rfc3339();
            next.analysed.findings.push(f);
        }
        let later = t0 + chrono::Duration::days(1);
        let s = visit(&m, WHO, &next, later).unwrap().unwrap();
        assert_eq!((s.findings, s.releases), (1, 1));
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

    /// A new release counts as worse once its finding says it regressed,
    /// the newest or not; one seen before does not.
    #[test]
    fn the_new_releases_found_regressed_are_counted() {
        let mut b = board(&["v4", "v3", "v2", "v1"]);
        let seen = keys(&board(&["v1"]));
        for (release, conclusion) in [("v1", "regressed"), ("v3", "regressed"), ("v4", "healthy")] {
            let f = on_release(release, conclusion, None);
            b.analysed.findings.push(f);
        }
        let s = compare(&b, Utc::now(), &seen);
        assert_eq!((s.releases, s.worse), (3, 1));
    }

    /// Past the cap, an item is neither stored nor new: the same board
    /// says nothing, however much it shows.
    #[test]
    fn items_past_the_cap_are_never_new() {
        let names: Vec<String> = (0..MAX_KEYS + 10).map(|i| format!("v{i}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let b = board(&refs);
        let at = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        let s = compare(&b, at, &keys(&b));
        assert!(s.is_empty(), "{s:?}");
    }
}
