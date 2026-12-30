//! What is kept of the boards, and for how long: see [`super`].

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use openlens_engine::{Board, Revenue, UnreadReason};

use super::{Parts, Work};

/// How long a result outlives new data while it is recomputed, at least
/// ([`served_for`]). Also how often new data lands (the flush).
pub(super) const STALE: Duration = Duration::from_secs(10);
/// A page that takes longer shows that it waits
/// (`crate::streamed`).
const NOTICED: Duration = Duration::from_millis(500);
/// Longest a result is reused, even with no new data (settings may change).
pub(super) const MAX_AGE: Duration = Duration::from_secs(300);
/// Results kept, all projects and filters together.
pub(super) const CAPACITY: usize = 64;
/// How long after a project's board was last asked for its default board
/// is still computed ahead of new data (D-072).
const WATCHED: Duration = Duration::from_secs(900);
/// How many times as long as its last attempt ran a board is left alone
/// before the server computes it again by itself (D-072, D-264): it then
/// takes at most a fifth of the time, whether it succeeds or fails. The rest
/// of one that succeeds stops at [`MAX_AGE`], which one of 75 s reaches.
pub(super) const REST: u32 = 4;
/// The shortest such wait after a failure, for a board that failed at once.
pub(super) const FAILED_FLOOR: Duration = Duration::from_secs(60);
/// Older than this and behind its data, a board says when it was computed
/// (D-264).
pub(super) const LIVE: Duration = Duration::from_secs(60);

pub(super) type Key = (String, String, i64);

/// The revenue of the same filters, or why it could not be computed.
pub(crate) type RevenueResult = Result<Option<Revenue>, String>;

#[derive(Clone)]
pub(super) struct Entry {
    pub(super) generation: u64,
    pub(super) at: Instant,
    /// How long it took to compute.
    pub(super) took: Duration,
    /// What it rests for ([`rest_of`]): what a computation costs, without
    /// what slowed down this one ([`cost_of`]) nor what it counted for the
    /// next ones too ([`own_part`]).
    pub(super) cost: Duration,
    pub(super) board: Arc<Board>,
    /// Computed with the board, so a page that shows both is served from
    /// the cache as a whole (#480).
    pub(super) revenue: Arc<RevenueResult>,
    /// What its page does not show, once asked for (#1198).
    pub(super) parts: Parts,
}

impl Entry {
    /// How long new data still leaves it alone (D-264); zero once it can
    /// be computed again.
    pub(super) fn rest_left(&self) -> Duration {
        rest_of(self.cost).saturating_sub(self.at.elapsed())
    }

    pub(super) fn rests(&self) -> bool {
        !self.rest_left().is_zero()
    }

    /// When its computation started, if newer data is not in it and that is
    /// longer ago than [`LIVE`]: the events that came while it ran are not
    /// in it either, and on a large app it runs for half a minute.
    pub(super) fn behind_since(&self, generation: u64) -> Option<chrono::DateTime<chrono::Utc>> {
        let age = self.at.elapsed() + self.took;
        if self.generation == generation || age < LIVE {
            return None;
        }
        chrono::Utc::now().checked_sub_signed(chrono::Duration::from_std(age).ok()?)
    }
}

/// The part of `took` that a board spent on its own queries, which ran for
/// `own`, and not on the numbers it counted for the next boards too, whose
/// queries ran for `kept` (D-360). These rest by themselves, for a hundred
/// times what they cost (D-266). Queries run side by side: each side takes
/// its share of the time.
pub(super) fn own_part(took: Duration, own: Duration, kept: Duration) -> Duration {
    let all = own.saturating_add(kept);
    if kept.is_zero() || all.is_zero() {
        return took;
    }
    took.mul_f64(own.as_secs_f64() / all.as_secs_f64())
}

/// What computing a board costs, when it took `took` this time and `last`
/// the time before (D-316): the shorter one. What a board reads changes
/// slowly, so one that takes much longer waited for the work beside it.
pub(super) fn cost_of(last: Option<Duration>, took: Duration) -> Duration {
    last.map_or(took, |last| last.min(took))
}

/// How long a board whose computation costs `cost` rests before new data
/// has it computed again (D-264). One light enough to be computed each time
/// new data lands does not rest.
pub(super) fn rest_of(cost: Duration) -> Duration {
    let rest = cost.saturating_mul(REST);
    if rest <= STALE {
        Duration::ZERO
    } else {
        rest.min(MAX_AGE)
    }
}

/// How long it is served once new data landed, from how long it took: while
/// it rests, and as long again, for the computation that follows. One that a
/// reader would see computing ([`NOTICED`]) is served for as long as its
/// numbers are live: it does not rest, but new data lands a little less often
/// than every [`STALE`], and a page opened then waited for it (D-483). Not
/// when it lacks a block: a page has it read again as soon as before.
pub(super) fn served_for(took: Duration, whole: bool) -> Duration {
    let least = if whole && took >= NOTICED {
        LIVE
    } else {
        STALE
    };
    rest_of(took).saturating_mul(2).clamp(least, MAX_AGE)
}

/// How an attempt at a board ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum End {
    /// With every block.
    Whole,
    /// With a board that lacks a block, and why (D-269).
    Lacks(UnreadReason),
    /// Without a board, and why.
    Failed(UnreadReason),
}

impl End {
    /// The end of the attempt that gave `board`.
    pub(super) fn with(board: &Board) -> Self {
        let first = board.unread.first();
        first.map_or(Self::Whole, |u| Self::Lacks(u.reason))
    }

    /// Why it did not give a whole board, when it did not.
    pub(super) fn why(self) -> Option<UnreadReason> {
        match self {
            Self::Whole => None,
            Self::Lacks(why) | Self::Failed(why) => Some(why),
        }
    }
}

/// The last attempt at a board, remembered past the board itself.
#[derive(Debug, Clone, Copy)]
pub(super) struct Attempt {
    /// When it ended.
    pub(super) at: Instant,
    /// How long it ran.
    pub(super) ran: Duration,
    pub(super) end: End,
    /// How long the last one that gave a board ran (D-073), so a cold page
    /// can show the wait to expect.
    pub(super) took: Option<Duration>,
    /// The part of it that every board pays ([`own_part`]).
    pub(super) own: Option<Duration>,
}

impl Attempt {
    /// Whether it is too early at `now` for the server to compute the board
    /// again by itself, since this did not give a whole one (D-072). A page
    /// that has none never waits.
    pub(super) fn rests(&self, now: Instant) -> bool {
        let rest = self.ran.saturating_mul(REST).max(FAILED_FLOOR);
        self.end != End::Whole && now.saturating_duration_since(self.at) < rest
    }
}

/// Shared board results; cheap to clone.
#[derive(Clone)]
pub struct BoardCache {
    pub(super) inner: Arc<Inner>,
    /// Held by the background jobs ([`BoardCache::for_jobs`]).
    pub(super) jobs: bool,
}

/// What is known of a project, whichever of its boards are kept.
#[derive(Debug, Default)]
pub(super) struct Project {
    /// Its data generation (#420): bumped each time new data lands or files
    /// are rewritten.
    now: u64,
    /// The oldest one whose boards may be kept: the last erasure.
    oldest: u64,
    /// When its boards were last asked for (D-072), and in which zone: the
    /// board computed ahead is read in it (D-137).
    pub(super) viewed: Option<(Instant, String)>,
    /// Its default board was computed ahead once (D-072).
    ahead: bool,
}

pub(super) struct Inner {
    /// Per project id; one that is not there is at generation 0.
    pub(super) projects: Mutex<HashMap<String, Project>>,
    pub(super) computed: AtomicU64,
    pub(super) entries: Mutex<HashMap<Key, Entry>>,
    /// One lock per key being computed: the others wait on it.
    pub(super) flights: Mutex<HashMap<Key, Arc<tokio::sync::Mutex<()>>>>,
    /// What the background tasks work on right now.
    pub(super) busy: Mutex<HashSet<Work>>,
    /// Read by every board being computed, written by a rollup pass
    /// ([`BoardCache::exclusive`]).
    pub(super) quiet: tokio::sync::RwLock<()>,
    /// Period blocks of windows of closed days (#516, D-064).
    pub(super) closed: crate::closed_days::ClosedDays,
    /// The last attempt at each key, kept past its entry.
    pub(super) attempts: Mutex<HashMap<Key, Attempt>>,
}

impl Default for BoardCache {
    fn default() -> Self {
        Self {
            inner: Arc::new(Inner {
                projects: Mutex::new(HashMap::new()),
                computed: AtomicU64::new(0),
                entries: Mutex::new(HashMap::new()),
                flights: Mutex::new(HashMap::new()),
                busy: Mutex::new(HashSet::new()),
                quiet: tokio::sync::RwLock::new(()),
                closed: crate::closed_days::ClosedDays::default(),
                attempts: Mutex::new(HashMap::new()),
            }),
            jobs: false,
        }
    }
}

impl std::fmt::Debug for BoardCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BoardCache")
            .field(
                "projects",
                &self.inner.projects.lock().map_or(0, |m| m.len()),
            )
            .field("computed", &self.computed())
            .finish_non_exhaustive()
    }
}

impl BoardCache {
    /// The same cache, for the background jobs: a board that a job asks for
    /// is nobody looking at it, so it is not computed ahead afterwards
    /// (D-264). The goals read every hour used to keep the default board of
    /// every project computed for a quarter of each hour, with no reader.
    pub(crate) fn for_jobs(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
            jobs: true,
        }
    }

    /// New data landed in `project` (flush, compaction, retention): only
    /// its cached boards go stale.
    pub fn bump(&self, project: &str) {
        self.note(project, |p| p.now += 1);
    }

    fn note(&self, project: &str, what: impl FnOnce(&mut Project)) {
        if let Ok(mut m) = self.inner.projects.lock() {
            what(m.entry(project.to_owned()).or_default());
        }
    }

    /// Somebody looks at a board of `project`, in the zone `tz`.
    pub(super) fn look_at(&self, project: &str, tz: &str) {
        let now = Instant::now();
        self.note(project, |p| p.viewed = Some((now, tz.to_owned())));
    }

    /// The default board of `project` was computed ahead.
    pub(super) fn set_ahead(&self, project: &str) {
        self.note(project, |p| p.ahead = true);
    }

    /// The zone in which the default board of `project` is computed ahead:
    /// that of the last reader of its boards while they watch, else UTC
    /// once after startup, since a project owns no zone (D-137). None when
    /// it was, and nobody watches.
    pub(super) fn ahead_in(&self, project: &str) -> Option<String> {
        let m = self.inner.projects.lock().ok()?;
        let p = m.get(project);
        let watched = p
            .and_then(|p| p.viewed.as_ref())
            .filter(|(at, _)| at.elapsed() < WATCHED);
        match watched {
            Some((_, tz)) => Some(tz.clone()),
            None => (!p.is_some_and(|p| p.ahead)).then(|| "UTC".to_owned()),
        }
    }

    /// Events of `project` were erased, or moved to another environment
    /// (D-264): none of its boards computed before now is served again,
    /// even one whose computation ends later.
    pub fn forget(&self, project: &str) {
        self.note(project, |p| {
            p.now += 1;
            p.oldest = p.now;
        });
        // Marked first: a board put just before is still removed here, and
        // one put after is refused ([`Self::put`]).
        if let Ok(mut m) = self.inner.entries.lock() {
            m.retain(|(p, ..), _| p != project);
        }
    }

    /// The period blocks kept for windows of closed days, and the marks of
    /// the days written since (#516).
    pub fn closed(&self) -> &crate::closed_days::ClosedDays {
        &self.inner.closed
    }

    /// The current data generation of `project`.
    pub fn generation(&self, project: &str) -> u64 {
        self.inner
            .projects
            .lock()
            .map_or(0, |m| m.get(project).map_or(0, |p| p.now))
    }

    /// Whether what was computed at `generation` is from before the last
    /// erasure of `project`.
    pub(crate) fn erased_since(&self, project: &str, generation: u64) -> bool {
        self.inner
            .projects
            .lock()
            .is_ok_and(|m| m.get(project).is_some_and(|p| generation < p.oldest))
    }

    /// Results kept now.
    pub fn len(&self) -> usize {
        self.inner.entries.lock().map_or(0, |m| m.len())
    }

    /// Whether no result is kept.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Wait until no board is being computed, and keep boards from
    /// starting until the returned guard drops. Background rollups run
    /// under it, so a rollup pass and a board never split the query memory
    /// pool between them (#444). The lock is fair: boards asked for after
    /// this call wait for the guard to drop, and this call is never
    /// starved by a stream of boards.
    pub async fn exclusive(&self) -> tokio::sync::RwLockWriteGuard<'_, ()> {
        self.inner.quiet.write().await
    }

    /// How many boards were actually computed since the start.
    pub fn computed(&self) -> u64 {
        self.inner.computed.load(Ordering::Relaxed)
    }

    pub(super) fn get(&self, key: &Key) -> Option<Entry> {
        let e = self.inner.entries.lock().ok()?.get(key).cloned()?;
        // One from before an erasure is not served, even while
        // [`Self::forget`] is still removing it.
        (!self.erased_since(&key.0, e.generation)).then_some(e)
    }

    pub(super) fn put(&self, key: Key, entry: Entry) {
        let Ok(mut map) = self.inner.entries.lock() else {
            return;
        };
        // Its computation started before an erasure ([`Self::forget`]).
        if self.erased_since(&key.0, entry.generation) {
            return;
        }
        if map.len() >= CAPACITY
            && !map.contains_key(&key)
            && let Some(oldest) = map.iter().min_by_key(|(_, e)| e.at).map(|(k, _)| k.clone())
        {
            map.remove(&oldest);
        }
        map.insert(key, entry);
    }

    pub(super) fn attempt(&self, key: &Key) -> Option<Attempt> {
        self.inner.attempts.lock().ok()?.get(key).copied()
    }

    /// Why the last attempt at the board of `key` gave none, when it did
    /// not: a board still kept is from before it (D-313).
    pub(super) fn refresh_failed(&self, key: &Key) -> Option<UnreadReason> {
        match self.attempt(key)?.end {
            End::Failed(why) => Some(why),
            End::Whole | End::Lacks(_) => None,
        }
    }

    /// How long the board of `key` took to compute last time, if it was.
    pub(super) fn took(&self, key: &Key) -> Option<Duration> {
        self.attempt(key)?.took
    }

    /// Whether the server leaves this board alone for now
    /// ([`Attempt::rests`]).
    pub(super) fn rests(&self, key: &Key) -> bool {
        self.attempt(key).is_some_and(|a| a.rests(Instant::now()))
    }

    /// The part of [`Self::took`] that every board pays ([`own_part`]).
    pub(super) fn own(&self, key: &Key) -> Option<Duration> {
        self.attempt(key)?.own
    }

    /// Remember that an attempt at the board of `key` ended now, after
    /// `ran`, of which `own` is the part that every board pays. The oldest
    /// one makes room.
    pub(super) fn attempted(&self, key: Key, (ran, own): (Duration, Duration), end: End) {
        let Ok(mut m) = self.inner.attempts.lock() else {
            return;
        };
        let (took, own) = match end {
            End::Whole | End::Lacks(_) => (Some(ran), Some(own)),
            End::Failed(_) => m.get(&key).map_or((None, None), |a| (a.took, a.own)),
        };
        if m.len() >= CAPACITY * 4
            && !m.contains_key(&key)
            && let Some(oldest) = m.iter().min_by_key(|(_, a)| a.at).map(|(k, _)| k.clone())
        {
            m.remove(&oldest);
        }
        let at = Instant::now();
        let attempt = Attempt {
            at,
            ran,
            end,
            took,
            own,
        };
        m.insert(key, attempt);
    }

    pub(super) fn flight(&self, key: &Key) -> Arc<tokio::sync::Mutex<()>> {
        match self.inner.flights.lock() {
            Ok(mut m) => {
                if m.len() > CAPACITY * 4 {
                    m.retain(|_, l| Arc::strong_count(l) > 1);
                }
                m.entry(key.clone()).or_default().clone()
            }
            Err(_) => Arc::default(),
        }
    }
}

/// Up to date and whole: a board that lacks a block is computed again, even
/// with no new data (D-269).
pub(super) fn fresh(e: &Entry, generation: u64) -> bool {
    e.board.unread.is_empty() && e.at.elapsed() < MAX_AGE && e.generation == generation
}

pub(super) fn servable(e: &Entry, generation: u64) -> bool {
    fresh(e, generation) || e.at.elapsed() < served_for(e.took, e.board.unread.is_empty())
}
