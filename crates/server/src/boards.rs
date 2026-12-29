//! The board, computed once per data generation and shared (#291).
//!
//! Computing a board runs about twenty queries over up to 90 days of
//! rollups and events: seconds at a few million events. Every page that
//! shows part of it used to compute it again. Here:
//!
//! - a result (the board and the revenue shown on it, #480) is kept per
//!   (project, filters, map version) and reused until
//!   new data lands in that project (its generation, bumped by that
//!   project's flush, compaction, erasure and retention, #420) and for at
//!   most [`MAX_AGE`] in any case;
//! - after new data, the previous result is still served for [`STALE`] while
//!   one recomputation runs in the background, so a captured event shows on
//!   the board within about 20 s (10 s flush + [`STALE`]). A board that
//!   takes long to compute rests before that ([`rest_of`], D-264), is
//!   served meanwhile ([`served_for`]), and says when it was computed once
//!   that is over a minute ago ([`LIVE`]);
//! - after an erasure, nothing computed before it is served
//!   ([`BoardCache::forget`]);
//! - concurrent requests for the same key wait for the same computation;
//! - boards of different keys are computed side by side: none holds a
//!   copy of its events in memory any more (#502, D-051), so their number
//!   is not capped; only a background rollup pass waits for them, and
//!   they for it ([`BoardCache::exclusive`]);
//! - a date range entirely before today keeps its period blocks past new
//!   data, until a day it read is written ([`crate::closed_days`], #516);
//! - a board that failed is not kept, and the failure is logged (D-071):
//!   an intermittent failure (a query out of memory beside the others)
//!   looked like a cache that never served the second request. Its queries
//!   have two minutes each, and one that runs out of memory runs again
//!   alone before the board fails (D-267);
//! - a board that lacks a block (D-269) is served while it rests, and is
//!   never fresh: it is computed again as one that failed ([`Failure`]);
//! - the default board page of each project (production, the last 7 days,
//!   no role or release) is computed ahead in the background
//!   ([`prewarm`], D-072): after startup, and after new data while its
//!   boards were asked for in the last [`WATCHED`], so the page is served
//!   from the cache instead of computing for seconds. One that failed
//!   waits there before it is tried again ([`Failure`]). The background
//!   jobs ask for boards too, and do not count
//!   ([`BoardCache::for_jobs`], D-264);
//! - the numbers that take long to count are kept for longer than their
//!   board, in proportion to what they cost, and the board says when they
//!   were counted ([`openlens_engine::Long`], D-266);
//! - how long each key took to compute last is kept ([`ready`], D-073),
//!   so a cold board page can say how long it will wait;
//! - what the board page does not show is computed when the whole board is
//!   asked for ([`full`]), and kept beside its board (#1198, D-263).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use openlens_engine::{Board, Filters, Revenue};
use openlens_featuremap::FeatureMap;

use crate::AppState;

mod busy;
mod detail;

use busy::Busy;
pub(crate) use detail::{Parts, for_job, full, full_if_read};

/// How long a result outlives new data while it is recomputed, at least
/// ([`served_for`]). Also how often new data lands (the flush).
const STALE: Duration = Duration::from_secs(10);
/// Longest a result is reused, even with no new data (settings may change).
const MAX_AGE: Duration = Duration::from_secs(300);
/// Results kept, all projects and filters together.
const CAPACITY: usize = 64;
/// How long after a project's board was last asked for its default board
/// is still computed ahead of new data (D-072).
const WATCHED: Duration = Duration::from_secs(900);
/// How many times as long as its last attempt ran a board is left alone
/// before the server computes it again by itself (D-072, D-264): it then
/// takes at most a fifth of the time, whether it succeeds or fails. The rest
/// of one that succeeds stops at [`MAX_AGE`], which one of 75 s reaches.
const REST: u32 = 4;
/// The shortest such wait after a failure, for a board that failed at once.
const FAILED_FLOOR: Duration = Duration::from_secs(60);
/// Older than this and behind its data, a board says when it was computed
/// (D-264).
const LIVE: Duration = Duration::from_secs(60);

type Key = (String, String, i64);

/// The revenue of the same filters, or why it could not be computed.
pub(crate) type RevenueResult = Result<Option<Revenue>, String>;

#[derive(Clone)]
struct Entry {
    generation: u64,
    at: Instant,
    /// How long it took to compute: what it rests for ([`rest_of`]).
    took: Duration,
    board: Arc<Board>,
    /// Computed with the board, so a page that shows both is served from
    /// the cache as a whole (#480).
    revenue: Arc<RevenueResult>,
    /// What its page does not show, once asked for (#1198).
    parts: Parts,
}

impl Entry {
    /// How long new data still leaves it alone (D-264); zero once it can
    /// be computed again.
    fn rest_left(&self) -> Duration {
        rest_of(self.took).saturating_sub(self.at.elapsed())
    }

    fn rests(&self) -> bool {
        !self.rest_left().is_zero()
    }

    /// When its computation started, if newer data is not in it and that is
    /// longer ago than [`LIVE`]: the events that came while it ran are not
    /// in it either, and on a large app it runs for half a minute.
    fn behind_since(&self, generation: u64) -> Option<chrono::DateTime<chrono::Utc>> {
        let age = self.at.elapsed() + self.took;
        if self.generation == generation || age < LIVE {
            return None;
        }
        chrono::Utc::now().checked_sub_signed(chrono::Duration::from_std(age).ok()?)
    }
}

/// How long a board that took `took` to compute rests before new data has
/// it computed again (D-264). One light enough to be computed each time
/// new data lands does not rest.
fn rest_of(took: Duration) -> Duration {
    let rest = took.saturating_mul(REST);
    if rest <= STALE {
        Duration::ZERO
    } else {
        rest.min(MAX_AGE)
    }
}

/// How long it is served once new data landed: while it rests, and as long
/// again, for the computation that follows.
fn served_for(took: Duration) -> Duration {
    rest_of(took).saturating_mul(2).clamp(STALE, MAX_AGE)
}

/// The last attempt at a board, when it failed (D-072).
#[derive(Debug, Clone, Copy)]
struct Failure {
    /// When it ended.
    at: Instant,
    /// How long it ran.
    ran: Duration,
}

impl Failure {
    /// Whether it is too early at `now` to compute the board ahead again.
    /// A page that asks for it never waits.
    fn rests(&self, now: Instant) -> bool {
        let rest = self.ran.saturating_mul(REST).max(FAILED_FLOOR);
        now.saturating_duration_since(self.at) < rest
    }
}

/// Shared board results; cheap to clone.
#[derive(Clone)]
pub struct BoardCache {
    inner: Arc<Inner>,
    /// Held by the background jobs ([`BoardCache::for_jobs`]).
    jobs: bool,
}

/// How far the data of a project has moved.
#[derive(Debug, Clone, Copy, Default)]
struct Generation {
    /// Bumped each time new data lands or files are rewritten.
    now: u64,
    /// The oldest one whose boards may be kept: the last erasure.
    oldest: u64,
}

struct Inner {
    /// Data generation per project (#420); unknown projects are at 0.
    generations: Mutex<HashMap<String, Generation>>,
    computed: AtomicU64,
    entries: Mutex<HashMap<Key, Entry>>,
    /// One lock per key being computed: the others wait on it.
    flights: Mutex<HashMap<Key, Arc<tokio::sync::Mutex<()>>>>,
    /// Keys refreshed in the background right now.
    refreshing: Mutex<std::collections::HashSet<Key>>,
    /// Read by every board being computed, written by a rollup pass
    /// ([`BoardCache::exclusive`]).
    quiet: tokio::sync::RwLock<()>,
    /// Period blocks of windows of closed days (#516, D-064).
    closed: crate::closed_days::ClosedDays,
    /// When each project's boards were last asked for (D-072), and in
    /// which zone: the board computed ahead is read in it (D-137).
    viewed: Mutex<HashMap<String, (Instant, String)>>,
    /// Projects whose default board was computed ahead once (D-072).
    prewarmed: Mutex<std::collections::HashSet<String>>,
    /// How long each key took to compute last (D-073): kept past its
    /// entry, so a cold page can show the wait to expect.
    took: Mutex<HashMap<Key, Duration>>,
    /// Keys whose last attempt failed (D-072), until one succeeds.
    failed: Mutex<HashMap<Key, Failure>>,
    /// Boards whose recordings' frictions are being derived apart
    /// (#1060).
    deriving: Mutex<std::collections::HashSet<String>>,
}

impl Default for BoardCache {
    fn default() -> Self {
        Self {
            inner: Arc::new(Inner {
                generations: Mutex::new(HashMap::new()),
                computed: AtomicU64::new(0),
                entries: Mutex::new(HashMap::new()),
                flights: Mutex::new(HashMap::new()),
                refreshing: Mutex::new(std::collections::HashSet::new()),
                quiet: tokio::sync::RwLock::new(()),
                closed: crate::closed_days::ClosedDays::default(),
                viewed: Mutex::new(HashMap::new()),
                prewarmed: Mutex::new(std::collections::HashSet::new()),
                took: Mutex::new(HashMap::new()),
                failed: Mutex::new(HashMap::new()),
                deriving: Mutex::new(std::collections::HashSet::new()),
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
                &self.inner.generations.lock().map_or(0, |m| m.len()),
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
        if let Ok(mut m) = self.inner.generations.lock() {
            m.entry(project.to_owned()).or_default().now += 1;
        }
    }

    /// Events of `project` were erased, or moved to another environment
    /// (D-264): none of its boards computed before now is served again,
    /// even one whose computation ends later.
    pub fn forget(&self, project: &str) {
        if let Ok(mut m) = self.inner.generations.lock() {
            let g = m.entry(project.to_owned()).or_default();
            g.now += 1;
            g.oldest = g.now;
        }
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
            .generations
            .lock()
            .map_or(0, |m| m.get(project).map_or(0, |g| g.now))
    }

    /// Whether what was computed at `generation` is from before the last
    /// erasure of `project`.
    pub(crate) fn erased_since(&self, project: &str, generation: u64) -> bool {
        self.inner
            .generations
            .lock()
            .is_ok_and(|m| m.get(project).is_some_and(|g| generation < g.oldest))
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

    fn get(&self, key: &Key) -> Option<Entry> {
        let e = self.inner.entries.lock().ok()?.get(key).cloned()?;
        // One from before an erasure is not served, even while
        // [`Self::forget`] is still removing it.
        (!self.erased_since(&key.0, e.generation)).then_some(e)
    }

    fn put(&self, key: Key, entry: Entry) {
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

    fn took(&self, key: &Key) -> Option<Duration> {
        self.inner.took.lock().ok()?.get(key).copied()
    }

    fn set_took(&self, key: Key, d: Duration) {
        let Ok(mut m) = self.inner.took.lock() else {
            return;
        };
        if m.len() >= CAPACITY * 4 && !m.contains_key(&key) {
            m.clear();
        }
        m.insert(key, d);
    }

    /// Whether [`prewarm`] leaves this board alone for now: it failed
    /// lately.
    fn rests(&self, key: &Key) -> bool {
        let now = Instant::now();
        self.inner
            .failed
            .lock()
            .is_ok_and(|m| m.get(key).is_some_and(|f| f.rests(now)))
    }

    /// Remember that the board of `key` failed after `ran`. At most as
    /// many as the compute times kept: the oldest failure makes room.
    fn set_failed(&self, key: Key, ran: Duration) {
        let Ok(mut m) = self.inner.failed.lock() else {
            return;
        };
        if m.len() >= CAPACITY * 4
            && !m.contains_key(&key)
            && let Some(oldest) = m.iter().min_by_key(|(_, f)| f.at).map(|(k, _)| k.clone())
        {
            m.remove(&oldest);
        }
        let at = Instant::now();
        m.insert(key, Failure { at, ran });
    }

    fn clear_failed(&self, key: &Key) {
        if let Ok(mut m) = self.inner.failed.lock() {
            m.remove(key);
        }
    }

    fn flight(&self, key: &Key) -> Arc<tokio::sync::Mutex<()>> {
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
fn fresh(e: &Entry, generation: u64) -> bool {
    e.board.unread.is_empty() && e.at.elapsed() < MAX_AGE && e.generation == generation
}

fn servable(e: &Entry, generation: u64) -> bool {
    fresh(e, generation) || e.at.elapsed() < served_for(e.took)
}

/// The cache key of a board.
fn key_of(project: &str, f: &Filters, map: Option<(&FeatureMap, i64)>) -> Key {
    (
        project.to_owned(),
        format!("{f:?}"),
        map.map_or(0, |(_, v)| v),
    )
}

/// Compute the default board page of each project ahead (#452, D-072):
/// production, the last 7 days (D-161), no role or release, as
/// `GET /p/{id}` asks for it. A project's board is computed once after
/// startup, in UTC, then after new data only while its boards were asked
/// for in the last [`WATCHED`], in the zone of the last reader who asked
/// (D-137: a project owns no zone). It is skipped while a rollup
/// pass runs ([`BoardCache::exclusive`]) or while that board is already
/// being computed, and when it is fresh; the next call tries again. A
/// board that takes long, or that failed, waits longer ([`Entry::rests`],
/// [`Failure::rests`]), since each attempt takes the processor and the
/// query memory from the other pages.
/// Projects are taken one at a time. Run every few seconds by the
/// background jobs.
pub(crate) async fn prewarm(state: &AppState) {
    let meta = state.meta.clone();
    let projects = match tokio::task::spawn_blocking(move || meta.projects()).await {
        Ok(Ok(p)) => p,
        Ok(Err(err)) => {
            tracing::warn!(%err, "default boards not computed ahead");
            return;
        }
        Err(err) => {
            tracing::warn!(%err, "default boards not computed ahead");
            return;
        }
    };
    let cache = &state.boards;
    for p in projects {
        let once = cache
            .inner
            .prewarmed
            .lock()
            .is_ok_and(|s| s.contains(&p.id));
        // The zone of the last reader of its boards, while they watch;
        // UTC otherwise: a project owns no zone (D-137).
        let watched = cache
            .inner
            .viewed
            .lock()
            .ok()
            .and_then(|m| m.get(&p.id).cloned())
            .filter(|(t, _)| t.elapsed() < WATCHED)
            .map(|(_, zone)| zone);
        if once && watched.is_none() {
            continue;
        }
        let zone = watched.as_deref().unwrap_or("UTC");
        let Ok(f) = crate::board_query::BoardQuery::default().filters(zone) else {
            continue;
        };
        let map = crate::load_map(state, &p.id).await;
        let m = map.as_ref().map(|(m, v)| (m, *v));
        let key = key_of(&p.id, &f, m);
        let generation = cache.generation(&p.id);
        let done = |cache: &BoardCache| {
            if let Ok(mut s) = cache.inner.prewarmed.lock() {
                s.insert(p.id.clone());
            }
        };
        if cache
            .get(&key)
            .is_some_and(|e| fresh(&e, generation) || e.rests())
        {
            done(cache);
            continue;
        }
        // It failed lately: a page may still ask for it.
        if cache.rests(&key) {
            continue;
        }
        // Never beside a rollup pass: it has the lock, or waits for it.
        if cache.inner.quiet.try_read().is_err() {
            continue;
        }
        // Already being computed (a page, a refresh): nothing to add.
        let lock = cache.flight(&key);
        let Ok(_computing) = lock.try_lock() else {
            continue;
        };
        if let Err(err) = compute(state, &p.id, &f, m, generation, key).await {
            tracing::warn!(project = %p.id, %err, "default board not computed ahead");
        }
        done(cache);
    }
}

/// Whether a board page is served from the cache, and if not, how long
/// its board took to compute last time (D-073).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ready {
    /// Served from the cache now, without computing.
    pub hit: bool,
    /// The last compute time of this board, when it was computed before.
    pub estimate: Option<Duration>,
}

/// Whether the board for these filters can be served from the cache now,
/// and the last time it took to compute (#301: a cold one streams the page
/// shell first; D-073: with a waiting panel when it may last).
pub(crate) fn ready(
    state: &AppState,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
) -> Ready {
    let key = key_of(project, f, map);
    let generation = state.boards.generation(project);
    Ready {
        hit: state
            .boards
            .get(&key)
            .is_some_and(|e| servable(&e, generation)),
        estimate: state.boards.took(&key),
    }
}

/// The default board of `p` (as `GET /p/{id}` asks for it) when the
/// cache keeps it, whatever its age, with that age and the last compute
/// time (#717, D-118): read in the reader's zone first (the board page's
/// key), else in UTC (the board computed ahead after startup, D-137). Never computes,
/// and does not count as asking for the board ([`WATCHED`]): the
/// portfolio reads boards, it does not keep them warm. One that lacks a
/// block counts as not computed yet, as one that failed (D-269).
pub(crate) async fn kept_default(
    state: &AppState,
    p: &openlens_meta::Project,
    tz: Option<&str>,
) -> openlens_engine::commands::portfolio::CachedBoard {
    let map = crate::load_map(state, &p.id).await;
    let m = map.as_ref().map(|(m, v)| (m, *v));
    let zones = tz
        .filter(|t| *t != "UTC" && t.parse::<chrono_tz::Tz>().is_ok())
        .into_iter()
        .chain(["UTC"]);
    let mut took = None;
    for zone in zones {
        let Ok(f) = crate::board_query::BoardQuery::default().filters(zone) else {
            continue;
        };
        let key = key_of(&p.id, &f, m);
        let kept = state.boards.get(&key);
        if let Some(e) = kept.filter(|e| e.board.unread.is_empty()) {
            return openlens_engine::commands::portfolio::CachedBoard {
                board: Some((e.board.clone(), e.at.elapsed())),
                took: state.boards.took(&key),
            };
        }
        took = took.or_else(|| state.boards.took(&key));
    }
    openlens_engine::commands::portfolio::CachedBoard { board: None, took }
}

/// Whether the board for these filters can be served from the cache now,
/// without computing.
pub(crate) fn warm(
    state: &AppState,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
) -> bool {
    ready(state, project, f, map).hit
}

/// The board of `project` for these filters, from the cache when possible,
/// with the environments the project hides left out of its selector. It may
/// lack a block, which it names ([`Board::unread`], D-269): what decides
/// something reads it through [`openlens_engine::commands::Host`].
pub(crate) async fn board(
    state: &AppState,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
) -> openlens_engine::Result<Board> {
    Ok(with_revenue(state, project, f, map).await?.0)
}

/// [`board`] and the revenue of the same filters (#231), from the cache
/// when possible: the revenue query reads 30 days of properties, so
/// running it on every board page made a cached board page as slow as a
/// cold one (#480).
pub(crate) async fn with_revenue(
    state: &AppState,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
) -> openlens_engine::Result<(Board, RevenueResult)> {
    let e = cached(state, project, f, map).await?;
    let b = served(state, project, f, &e).await;
    Ok((b, (*e.revenue).clone()))
}

/// The kept board `e` as it is served now: when it was computed if that
/// matters, the environments the project offers and the findings.
async fn served(state: &AppState, project: &str, f: &Filters, e: &Entry) -> Board {
    let mut b = (*e.board).clone();
    b.computed_at = e.behind_since(state.boards.generation(project));
    let old = |at: &chrono::DateTime<chrono::Utc>| {
        let age = chrono::Utc::now().signed_duration_since(*at);
        age.to_std().is_ok_and(|age| age >= LIVE)
    };
    b.long_computed_at = b.long_computed_at.filter(old);
    crate::environments::offer(state, project, &mut b, &f.environment).await;
    // The finding on the newest release (#1145), as it stands now: it may
    // be newer than the kept board.
    if let Some(l) = &mut b.latest_release {
        openlens_engine::commands::releases::attach_finding(&state.meta, project, l);
    }
    // And every finding of the environment (#1148, D-212).
    b.read_findings(&state.meta, project, &f.environment, &f.tz);
    b
}

async fn cached(
    state: &AppState,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
) -> openlens_engine::Result<Entry> {
    let cache = &state.boards;
    let key = key_of(project, f, map);
    if !cache.jobs
        && let Ok(mut m) = cache.inner.viewed.lock()
    {
        if m.len() > CAPACITY * 4 {
            m.retain(|_, (t, _)| t.elapsed() < WATCHED);
        }
        m.insert(project.to_owned(), (Instant::now(), f.tz.clone()));
    }
    let generation = cache.generation(project);
    if let Some(e) = cache.get(&key)
        && servable(&e, generation)
    {
        // Behind the page of a reader: a job has no next page.
        if !cache.jobs && !fresh(&e, generation) && !cache.rests(&key) {
            let map = map.map(|(m, v)| (m.clone(), v));
            refresh_later(state, key, f.clone(), map, e.rest_left());
        }
        return Ok(e);
    }
    let lock = cache.flight(&key);
    let _computing = lock.lock().await;
    // Someone else may have computed it while we waited.
    let generation = cache.generation(project);
    if let Some(e) = cache.get(&key)
        && servable(&e, generation)
    {
        return Ok(e);
    }
    compute(state, project, f, map, generation, key).await
}

async fn compute(
    state: &AppState,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
    generation: u64,
    key: Key,
) -> openlens_engine::Result<Entry> {
    let cache = &state.boards;
    let _quiet = cache.inner.quiet.read().await;
    // Computed once and kept for everyone, so its queries may take longer
    // than those of a page (D-267).
    let state = &AppState {
        query: state.query.patient(),
        ..state.clone()
    };
    // A date range before today: its period blocks may be kept (#516).
    let closed = f.window.closed_utc_days(&f.tz, chrono::Utc::now());
    let kept = closed.and_then(|days| cache.inner.closed.get(&key, days));
    let since = cache.inner.closed.mark();
    let started = Instant::now();
    // The frictions and the accounts (#1060): read with the
    // board, so the page reads them from the cache too. They read the
    // last 14 and 30 days from now, so only for the default board page
    // (the rolling window, no role: neither is split by role); a range, a
    // release or the fixed window of alerts, the digest and share links
    // get none. Frictions come from the cached ones only: reading
    // recordings never holds the board back (they are derived apart,
    // below).
    let page = matches!(f.window, openlens_engine::Window::Rolling) && f.role.is_none();
    let frictions = async {
        if !page {
            return None;
        }
        openlens_engine::commands::frictions::board_groups(
            state,
            project,
            &f.environment,
            f.release.as_deref(),
        )
        .await
    };
    let long = openlens_engine::Long::of(&state.query, project, f, map.map(|(_, v)| v)).await;
    // The newest release compared, for the status strip and the lead (#614,
    // #615): read with the board, so the page reads it from the cache too.
    // The app's status too, for its last event: read on every page, it cost
    // a cached board page a query over the day's events, as the feedback
    // did (#791). The page reads the rest of the status again.
    let (board, revenue, latest, frictions, accounts, status) = tokio::join!(
        Box::pin(openlens_engine::board_reusing(
            &state.query,
            project,
            f,
            map,
            kept.as_deref(),
            &long,
        )),
        long.read(
            "revenue",
            openlens_engine::revenue(&state.query, project, map.map(|(m, _)| m), f),
        ),
        Box::pin(openlens_engine::commands::releases::latest(
            state,
            project,
            &f.environment,
            &long
        )),
        Box::pin(frictions),
        Box::pin(async {
            if !page {
                return Ok(None);
            }
            let tile = openlens_engine::commands::accounts::tile(state, project, &f.environment);
            long.read("accounts", tile).await
        }),
        Box::pin(openlens_engine::commands::alerts::status_now(
            state, project
        ))
    );
    let revenue = revenue.map_err(|err| {
        tracing::warn!(project, %err, "revenue not computed");
        err.to_string()
    });
    // Neither makes the board one that lacks a block: nothing concludes
    // from them. Their tiles say it (D-281).
    let unread_beside = openlens_engine::UnreadBeside {
        revenue: revenue.is_err(),
        accounts: accounts.is_err(),
    };
    let accounts = accounts.unwrap_or_else(|err| {
        tracing::warn!(project, %err, "accounts not read");
        None
    });
    if kept.is_none()
        && let (Some(days), Ok(b)) = (closed, &board)
        && b.unread.is_empty()
    {
        let blocks = openlens_engine::PeriodBlocks::of(b);
        cache.inner.closed.put(key.clone(), days, since, blocks);
    }
    // A board that failed is not kept: the next page computes it again.
    // Said in the log, since the page alone shows it (D-071).
    let mut board = board.inspect_err(|err| {
        tracing::warn!(project, %err, "board not computed; not cached");
        cache.set_failed(key.clone(), started.elapsed());
    })?;
    if let openlens_engine::board_verdict::LatestRelease::Unavailable { reason } = &latest {
        tracing::warn!(project, %reason, "latest release not compared");
    }
    board.latest_release = Some(latest);
    if let Some(fr) = &frictions
        && fr.underived > 0
    {
        derive_frictions(state, project, f);
    }
    board.frictions = frictions.map(|fr| fr.groups);
    board.accounts = accounts;
    board.unread_beside = unread_beside;
    board.long_computed_at = long.oldest();
    board.alerts = Some(status);
    // The week's feedback per feature for the findings (#718), read only
    // when a map names features. Kept with the board, as the
    // revenue is (#480): read on every page, it made a cached board page
    // as slow as a query (#791).
    if map.is_some() {
        board.feedback_week = crate::feedback::week(state, project, f).await;
    }
    let took = started.elapsed();
    let entry = Entry {
        generation,
        at: Instant::now(),
        took,
        board: Arc::new(board),
        revenue: Arc::new(revenue),
        parts: Parts::default(),
    };
    cache.inner.computed.fetch_add(1, Ordering::Relaxed);
    cache.set_took(key.clone(), took);
    if entry.board.unread.is_empty() {
        cache.clear_failed(&key);
    } else {
        for u in &entry.board.unread {
            tracing::warn!(project, block = u.block.key(), err = %u.error, "board block not read");
        }
        cache.set_failed(key.clone(), took);
    }
    // How long a board took, computed for a page or ahead (D-072): the
    // `scale` job reads it, since the page may be served from the cache.
    tracing::info!(
        project,
        ms = u64::try_from(took.as_millis()).unwrap_or(u64::MAX),
        key = ?key,
        "board computed"
    );
    cache.put(key, entry.clone());
    Ok(entry)
}

/// Derive the recordings' frictions a board left out (#1060), in the
/// background and once at a time per project and filters: the next board
/// reads them from the cache.
fn derive_frictions(state: &AppState, project: &str, f: &Filters) {
    let key = format!(
        "{project}\n{}\n{}",
        f.environment,
        f.release.as_deref().unwrap_or_default()
    );
    let Some(busy) = Busy::with(&state.boards, |b| &b.deriving, key) else {
        return;
    };
    let (state, project, env, release) = (
        state.behind_pages(),
        project.to_owned(),
        f.environment.clone(),
        f.release.clone(),
    );
    tokio::spawn(async move {
        let _busy = busy;
        openlens_engine::commands::frictions::derive_board(
            &state,
            &project,
            &env,
            release.as_deref(),
        )
        .await;
    });
}

/// Recompute a stale result in the background once it has rested for
/// `rest` more (D-264), once per key at a time.
fn refresh_later(
    state: &AppState,
    key: Key,
    f: Filters,
    map: Option<(FeatureMap, i64)>,
    rest: Duration,
) {
    let Some(busy) = Busy::with(&state.boards, |b| &b.refreshing, key.clone()) else {
        return;
    };
    let state = state.behind_pages();
    tokio::spawn(async move {
        let _busy = busy;
        tokio::time::sleep(rest).await;
        let lock = state.boards.flight(&key);
        let _computing = lock.lock().await;
        let project = key.0.clone();
        let generation = state.boards.generation(&project);
        let done = match state.boards.get(&key) {
            Some(e) if fresh(&e, generation) || e.rests() => Ok(()),
            _ => compute(
                &state,
                &project,
                &f,
                map.as_ref().map(|(m, v)| (m, *v)),
                generation,
                key.clone(),
            )
            .await
            .map(|_| ()),
        };
        if let Err(err) = done {
            tracing::warn!(project, %err, "board refresh failed");
        }
    });
}

#[cfg(test)]
#[path = "boards_tests.rs"]
mod tests;
