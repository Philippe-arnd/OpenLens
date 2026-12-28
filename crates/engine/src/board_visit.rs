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
    /// Of them, the newest when its finding says it regressed (0 or 1: the
    /// board reads the newest release's only).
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

/// One thing a board shows: its kind (`c` an insight card, `f` a
/// friction card, `r` a release, `g` a reached goal), its key and what
/// the line names it by (a release, a goal's label).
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

/// Stored when a view could not read the frictions and had none to
/// carry: the frictions of that visit are unknown.
const FRICTIONS_UNKNOWN: &str = "f?";

/// What `b` shows, in order (its focus cards, its releases, its reached
/// goals), at most [`MAX_KEYS`]: [`keys`] stores these and [`compare`]
/// reads these, so an item past the cap is neither stored nor new.
fn shown(b: &Board) -> Vec<Item> {
    let cards = b.focus_cards().into_iter().map(|c| Item {
        kind: match c {
            crate::board_focus::FocusCard::Insight(..) => 'c',
            crate::board_focus::FocusCard::Friction(_) => 'f',
        },
        key: c.key(),
        label: String::new(),
    });
    let releases = b.releases.iter().map(|r| Item {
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
    cards.chain(releases).chain(goals).take(MAX_KEYS).collect()
}

/// What `b` shows, stored ([`shown`]), comma-separated. When `b` could
/// not read the frictions, those of the `previous` view are carried, or
/// they are marked unknown: a friction is then never counted as new for
/// having been missed.
#[must_use]
pub fn keys(b: &Board, previous: Option<&str>) -> String {
    let mut out: Vec<String> = shown(b).iter().map(Item::stored).collect();
    if b.frictions.is_none() {
        let carried: Vec<String> = previous
            .unwrap_or_default()
            .split(',')
            .filter(|k| k.starts_with('f'))
            .map(str::to_owned)
            .collect();
        if carried.is_empty() {
            out.push(FRICTIONS_UNKNOWN.to_owned());
        } else {
            out.extend(carried);
        }
    }
    out.join(",")
}

/// What `b` shows that the visit at `at`, which stored `before`
/// ([`keys`]), did not. Frictions count only when both read them.
#[must_use]
pub fn compare(b: &Board, at: DateTime<Utc>, before: &str) -> SinceVisit {
    let seen: std::collections::BTreeSet<&str> = before.split(',').collect();
    let frictions_known = b.frictions.is_some() && !seen.contains(FRICTIONS_UNKNOWN);
    let mut out = SinceVisit {
        at,
        new_cards: 0,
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
            'c' => out.new_cards += 1,
            'f' if frictions_known => out.new_cards += 1,
            'r' => fresh.push(item.label),
            'g' => out.goals.push(item.label),
            _ => {}
        }
    }
    out.releases = fresh.len();
    out.worse = usize::from(b.release_lead().is_some_and(|l| fresh.contains(&l.release)));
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
    let seen_keys = keys(b, previous.as_ref().map(|v| v.seen_keys.as_str()));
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
                    app_outcomes: Vec::new(),
                    sessions: Vec::new(),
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

    /// A friction group of 10 sessions on /checkout.
    fn friction(element: &str) -> crate::frictions::Group {
        crate::frictions::Group {
            kind: crate::session_digest::Kind::DeadClick,
            page: Some("/checkout".into()),
            page_note: None,
            element: Some(element.into()),
            feature: None,
            feature_from: None,
            sessions: 10,
            users: 10,
            moments: 10,
            page_sessions: 20,
            share: 0.5,
            before: crate::frictions::Before {
                sessions: 0,
                share: None,
                page_sessions: 90,
            },
            difference: Some(0.2),
            interval: Some((0.1, 0.3)),
            p: Some(0.001),
            examples: Vec::new(),
        }
    }

    /// A visit that could not read the frictions keeps those it knew,
    /// and frictions never read before are not new for having been
    /// missed.
    #[test]
    fn frictions_not_read_are_never_new() {
        let t0 = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        let day = chrono::Duration::days(1);
        let mut read = board(&["a"], &[]);
        read.frictions = Some(vec![friction("Pay")]);
        let unread = board(&["a"], &[]);
        // Read, then not read, then read again: the same friction.
        let m = Meta::in_memory().unwrap();
        visit(&m, WHO, &read, t0).unwrap();
        assert_eq!(visit(&m, WHO, &unread, t0 + day).unwrap(), None);
        assert_eq!(visit(&m, WHO, &read, t0 + day * 2).unwrap(), None);
        // Never read, then read: not counted.
        let m = Meta::in_memory().unwrap();
        visit(&m, WHO, &unread, t0).unwrap();
        assert_eq!(visit(&m, WHO, &read, t0 + day).unwrap(), None);
        // Read both times: a new one counts.
        let mut more = read.clone();
        more.frictions = Some(vec![friction("Pay"), friction("Next")]);
        let s = visit(&m, WHO, &more, t0 + day * 2).unwrap().unwrap();
        assert_eq!(s.new_cards, 1);
    }

    /// Past the cap, an item is neither stored nor new: the same board
    /// says nothing, however much it shows.
    #[test]
    fn items_past_the_cap_are_never_new() {
        let names: Vec<String> = (0..MAX_KEYS + 10).map(|i| format!("v{i}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let b = board(&[], &refs);
        let at = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        let s = compare(&b, at, &keys(&b, None));
        assert!(s.is_empty(), "{s:?}");
    }
}
