//! Each scanned session's frictions, from the cache next to its recording
//! or derived again from the recording with the session digest's rules
//! (#961, D-155). Blocking file work: callers run it off the async
//! runtime.
//!
//! The cache is `frictions.derived.json` in the recording's own folder
//! ([`openlens_replay::write_derived`]): every way a recording goes
//! (retention, erasing a person, purging a project) takes it along. It is
//! used only while [`Derived::fresh`]: the same [`super::RULES`], chunk
//! count, stored bytes and feature map version. A recording still
//! receiving chunks is not cached until [`SETTLE_MINUTES`] after its last
//! one, since its events may still arrive.

use std::collections::BTreeMap;
use std::path::Path;

use chrono::{DateTime, Duration, Utc};
use openlens_replay::Summary;

use super::{Derived, Session, spots};
use crate::session_digest::story::Tally;
use crate::session_digest::{self, Tracked};

/// The name of the cache next to a recording.
pub(crate) const NAME: &str = "frictions";
/// A recording whose last chunk is younger than this is not cached yet.
pub const SETTLE_MINUTES: i64 = 30;

/// The recordings that started in `[since, until)`, most recent first:
/// the first [`super::MAX_SCAN`], and how many there are.
pub(crate) fn pick(
    all: &[Summary],
    since: DateTime<Utc>,
    until: DateTime<Utc>,
) -> (Vec<Summary>, usize) {
    let mut v: Vec<Summary> = all
        .iter()
        .filter(|s| s.started >= since && s.started < until)
        .cloned()
        .collect();
    v.sort_by_key(|s| std::cmp::Reverse(s.started));
    let n = v.len();
    v.truncate(super::MAX_SCAN);
    (v, n)
}

/// A session from its summary and what its recording gives.
fn session(s: &Summary, derived: Derived) -> Session {
    Session {
        id: s.session_id.clone(),
        person: s.distinct_id.clone(),
        started: s.started,
        derived,
    }
}

/// The sessions whose cache is fresh, and the summaries of those to
/// derive again.
pub(crate) fn cached(
    root: &Path,
    project: &str,
    list: Vec<Summary>,
    map: i64,
) -> (Vec<Session>, Vec<Summary>) {
    let mut found = Vec::new();
    let mut missing = Vec::new();
    for s in list {
        let hit = openlens_replay::read_derived(root, project, &s.session_id, NAME)
            .ok()
            .flatten()
            .and_then(|b| serde_json::from_slice::<Derived>(&b).ok())
            .filter(|d| d.fresh(s.chunks, s.bytes, map));
        match hit {
            Some(d) => found.push(session(&s, d)),
            None => missing.push(s),
        }
    }
    (found, missing)
}

/// What is kept of the recording `s`, whatever feature map it was derived
/// with; none when it was not read yet.
pub(crate) fn kept(root: &Path, project: &str, s: &Summary) -> Option<Derived> {
    openlens_replay::read_derived(root, project, &s.session_id, NAME)
        .ok()
        .flatten()
        .and_then(|b| serde_json::from_slice::<Derived>(&b).ok())
        .filter(|d| d.of(s.chunks, s.bytes))
}

/// The frictions and errors of each recording of `list` whose cache is
/// fresh (#1061), by session id; the others are left out, never derived
/// here. Their spots are the moments the digest counts in its tally.
pub(crate) fn tallies(
    root: &Path,
    project: &str,
    list: &[Summary],
    map: i64,
) -> BTreeMap<String, Tally> {
    let (found, _) = cached(root, project, list.to_vec(), map);
    found
        .into_iter()
        .map(|s| (s.id, tally(&s.derived)))
        .collect()
}

/// The frictions and errors among the moments kept.
pub(crate) fn tally(d: &Derived) -> Tally {
    let mut t = Tally::default();
    for spot in &d.spots {
        // Interrupted requests are never kept as spots.
        t.add(spot.kind, false);
    }
    t
}

/// What one session's recording and events give, keyed by the
/// recording as `s` describes it.
pub(crate) fn derive_one(
    s: &Summary,
    rec: &session_digest::Recording,
    events: &[Tracked],
    map: i64,
) -> Derived {
    let (moments, _) = session_digest::moments(rec, events);
    Derived {
        rules: super::RULES,
        chunks: s.chunks,
        bytes: s.bytes,
        map,
        release: events.iter().rev().find_map(|e| e.release.clone()),
        ..spots(&moments)
    }
}

/// Derive the sessions of `missing` from their recordings and `events`
/// (by session id), and cache those whose recording has settled. Also
/// how many recordings could not be read.
pub(crate) fn derive_all(
    root: &Path,
    project: &str,
    missing: &[Summary],
    events: &BTreeMap<String, Vec<Tracked>>,
    map: i64,
    now: DateTime<Utc>,
) -> (Vec<Session>, usize) {
    let mut out = Vec::new();
    let mut unread = 0;
    let settled = now - Duration::minutes(SETTLE_MINUTES);
    for s in missing {
        let json = match openlens_replay::load(root, project, &s.session_id) {
            Ok(Some(loaded)) => loaded.events,
            _ => {
                unread += 1;
                continue;
            }
        };
        let rec = session_digest::parse(&json);
        drop(json);
        let none = Vec::new();
        let ev = events.get(&s.session_id).unwrap_or(&none);
        let d = derive_one(s, &rec, ev, map);
        if s.updated < settled
            && let Ok(bytes) = serde_json::to_vec(&d)
        {
            // Best effort: without a cache, the next call derives again.
            let _ = openlens_replay::write_derived(root, project, &s.session_id, NAME, &bytes);
        }
        out.push(session(s, d));
    }
    (out, unread)
}
