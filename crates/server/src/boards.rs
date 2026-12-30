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
//!   takes long to compute rests before that ([`rest_of`], D-264, D-316),
//!   but not for the numbers it counts for the next boards too
//!   (`own_part`, D-360). It is served meanwhile ([`served_for`]), and says when it was computed once
//!   that is over a minute ago ([`LIVE`]);
//! - after an erasure, nothing computed before it is served
//!   ([`BoardCache::forget`]);
//! - concurrent requests for the same key wait for the same computation;
//! - boards of different keys are computed side by side: none holds a
//!   copy of its events in memory any more (#502, D-051), so their number
//!   is not capped; only a background rollup pass waits for them, and
//!   they for it ([`BoardCache::exclusive`]);
//! - a date range entirely before today, as the default 28 whole days are,
//!   keeps its period blocks past new data, until a day it read is written ([`crate::closed_days`], #516);
//! - a board that failed is not kept, and the failure is logged (D-071):
//!   an intermittent failure (a query out of memory beside the others)
//!   looked like a cache that never served the second request. Its queries
//!   have two minutes each, and one that runs out of memory runs again
//!   alone before the board fails (D-267);
//! - a board that lacks a block (D-269) is served while it rests, and is
//!   never fresh: it is computed again as one that failed ([`Attempt`]);
//! - a board served while the last attempt at it failed says why
//!   ([`BoardCache::refresh_failed`], D-313);
//! - the default board page of each project (production, the last 28 days,
//!   no role or release) is computed ahead in the background
//!   ([`prewarm`], D-072): after startup, and after new data while its
//!   boards were asked for in the last quarter of an hour, so the page is
//!   served from the cache instead of computing for seconds. One that
//!   failed waits there before it is tried again ([`Attempt`]). The
//!   background jobs ask for boards too, and do not count
//!   ([`BoardCache::for_jobs`], D-264);
//! - the numbers that take long to count are kept for longer than their
//!   board, in proportion to what they cost, and the board says when they
//!   were counted ([`openlens_engine::Long`], D-266);
//! - how long each key took to compute last is kept ([`ready`], D-073),
//!   so a cold board page can say how long it will wait;
//! - what the board page does not show is read when another page
//!   ([`aside_from_home`], #1318) or the whole board ([`full`]) is asked for,
//!   and kept beside its board (#1198, D-263).

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use openlens_engine::{Board, Filters, Window, WithAside};
use openlens_featuremap::FeatureMap;
use openlens_ui::FromHome;

use crate::AppState;

mod busy;
mod cache;
mod detail;

use busy::{Busy, Work};
pub use cache::BoardCache;
pub(crate) use cache::RevenueResult;
#[cfg(test)]
use cache::{Attempt, CAPACITY, MAX_AGE, STALE, rest_of, served_for};
use cache::{End, Entry, Key, LIVE, cost_of, fresh, own_part, servable};
pub(crate) use detail::{Parts, for_job, full, full_if_read};

/// The cache key of a board.
fn key_of(project: &str, f: &Filters, map: Option<(&FeatureMap, i64)>) -> Key {
    (
        project.to_owned(),
        format!("{f:?}"),
        map.map_or(0, |(_, v)| v),
    )
}

/// Compute the default board page of each project ahead (#452, D-072):
/// production, the last 28 days (D-373), no role or release, as
/// `GET /p/{id}` asks for it. A project's board is computed once after
/// startup, then after new data only while somebody watches its boards
/// ([`BoardCache::ahead_in`]). It is skipped while a rollup
/// pass runs ([`BoardCache::exclusive`]) or while that board is already
/// being computed, and when it is fresh; the next call tries again. A
/// board that takes long, or that failed, waits longer ([`Entry::rests`],
/// [`Attempt::rests`]), since each attempt takes the processor and the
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
        let Some(zone) = cache.ahead_in(&p.id) else {
            continue;
        };
        let Ok(f) = crate::board_query::BoardQuery::default().filters(&zone) else {
            continue;
        };
        let map = crate::load_map(state, &p.id).await;
        let m = map.as_ref().map(|(m, v)| (m, *v));
        let key = key_of(&p.id, &f, m);
        let generation = cache.generation(&p.id);
        if cache
            .get(&key)
            .is_some_and(|e| fresh(&e, generation) || e.rests())
        {
            cache.set_ahead(&p.id);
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
        cache.set_ahead(&p.id);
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
/// cache keeps it, whatever its age, with that age and how the last attempt
/// at it went (#717, D-118, D-313): read in the reader's zone first (the
/// board page's key), else in UTC (the board computed ahead after startup,
/// D-137). Never computes, and does not count as asking for the board
/// ([`BoardCache::look_at`]): the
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
    let (mut took, mut failed) = (None, None);
    for zone in zones {
        let Ok(f) = crate::board_query::BoardQuery::default().filters(zone) else {
            continue;
        };
        let key = key_of(&p.id, &f, m);
        let last = state.boards.attempt(&key);
        let last = (last.and_then(|a| a.took), last.and_then(|a| a.end.why()));
        let kept = state.boards.get(&key);
        if let Some(e) = kept.filter(|e| e.board.unread.is_empty()) {
            return openlens_engine::commands::portfolio::CachedBoard {
                board: Some((e.board.clone(), e.at.elapsed())),
                took: last.0,
                failed: last.1,
            };
        }
        (took, failed) = (took.or(last.0), failed.or(last.1));
    }
    openlens_engine::commands::portfolio::CachedBoard {
        board: None,
        took,
        failed,
    }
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
    let e = cached(state, project, f, map).await?;
    Ok(served(state, project, f, map, &e).await)
}

/// [`board`] and the blocks of it that Home does not show (#1318): read now
/// when nothing asked for them since this board was computed.
async fn with_aside(
    state: &AppState,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
) -> openlens_engine::Result<WithAside> {
    let e = cached(state, project, f, map).await?;
    let b = served(state, project, f, map, &e).await;
    e.parts.beside(state, project, f, map, b).await
}

/// How long a page waits for the board of Home before it shows the rest.
const SOON: Duration = Duration::from_millis(800);

/// The board of Home for the environment, the role and the release of `f`,
/// for a page that shows a block of it beside its own numbers (#1317). It is
/// the kept one when Home has the same filters. A page does not wait for a
/// cold one: it goes on in the background, for the next time.
pub(crate) async fn from_home(
    state: &AppState,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
) -> FromHome<Board> {
    let (state, id, f, map) = owned(state, project, f, map);
    soon(project, async move {
        board(&state, &id, &f, map.as_ref().map(|(m, v)| (m, *v))).await
    })
    .await
}

/// [`from_home`], for a page that shows a block that Home does not.
pub(crate) async fn aside_from_home(
    state: &AppState,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
) -> FromHome<WithAside> {
    let (state, id, f, map) = owned(state, project, f, map);
    soon(project, async move {
        with_aside(&state, &id, &f, map.as_ref().map(|(m, v)| (m, *v))).await
    })
    .await
}

/// What a read of the board of Home keeps when its page does not wait. Each
/// role, release and environment has a board of its own: a reader who goes
/// through them starts one after the other, so these leave a slot to the
/// queries of the pages (D-310).
fn owned(
    state: &AppState,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
) -> (AppState, String, Filters, Option<(FeatureMap, i64)>) {
    let f = Filters {
        window: Window::DEFAULT_PAGE,
        ..f.clone()
    };
    let map = map.map(|(m, v)| (m.clone(), v));
    (state.behind_pages(), project.to_owned(), f, map)
}

/// What `read` gives within [`SOON`]; after that it goes on alone.
async fn soon<T: Send + 'static>(
    project: &str,
    read: impl Future<Output = openlens_engine::Result<T>> + Send + 'static,
) -> FromHome<T> {
    match tokio::time::timeout(SOON, tokio::spawn(read)).await {
        Ok(Ok(Ok(b))) => FromHome::Read(Box::new(b)),
        Ok(Ok(Err(err))) => FromHome::Unread(openlens_engine::UnreadReason::of(&err)),
        Ok(Err(err)) => {
            tracing::warn!(project, %err, "board of Home not read");
            FromHome::Unread(openlens_engine::UnreadReason::Error)
        }
        Err(_) => FromHome::BeingCounted,
    }
}

/// [`with_aside`] and the revenue of the same filters (#231), for the
/// Revenue page. The revenue comes from the cache when possible: its query
/// reads 30 days of properties, so running it on every board page made a
/// cached board page as slow as a cold one (#480).
pub(crate) async fn with_revenue(
    state: &AppState,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
) -> openlens_engine::Result<(WithAside, RevenueResult)> {
    let e = cached(state, project, f, map).await?;
    let b = served(state, project, f, map, &e).await;
    let b = e.parts.beside(state, project, f, map, b).await?;
    Ok((b, (*e.revenue).clone()))
}

/// Whether what was counted `at` is no longer live ([`LIVE`]).
fn old(at: &chrono::DateTime<chrono::Utc>) -> bool {
    let age = chrono::Utc::now().signed_duration_since(*at);
    age.to_std().is_ok_and(|age| age >= LIVE)
}

/// The kept board `e` as it is served now: when it was computed if that
/// matters, why not since if the server tried (D-313), the environments the
/// project offers and the findings.
async fn served(
    state: &AppState,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
    e: &Entry,
) -> Board {
    let mut b = (*e.board).clone();
    b.computed_at = e.behind_since(state.boards.generation(project));
    b.refresh_failed = state.boards.refresh_failed(&key_of(project, f, map));
    b.long_computed_at = b.long_computed_at.filter(old);
    crate::environments::offer(state, project, &mut b, &f.environment).await;
    // The finding on the newest release (#1145), as it stands now: it may
    // be newer than the kept board.
    if let Some(l) = &mut b.latest_release {
        openlens_engine::commands::releases::attach_finding(&state.meta, project, l);
    }
    // And every finding of the environment (#1148, D-212).
    b.read_findings(&state.meta, project, &f.environment, &f.tz);
    // And how the measures stand against the goals (D-376).
    b.read_goals(&state.meta, project);
    // The features that the map did not hold when the period started.
    b.read_map_changes(&state.meta, project);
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
    if !cache.jobs {
        cache.look_at(project, &f.tz);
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
    // Days before today: their period blocks may be kept (#516). With
    // anonymous users the board reads the days of UTC (D-322).
    let zone = match state.query.daily(project).await {
        Ok(daily) if !daily.on() => f.tz.as_str(),
        _ => "UTC",
    };
    let closed = f.window.closed_utc_days(zone, chrono::Utc::now());
    // The mark goes first: a write between the two is after what is kept.
    let since = cache.inner.closed.mark();
    let kept = closed.and_then(|days| cache.inner.closed.get(&key, days));
    let whole = kept.is_some();
    // The board of a role takes from the board of everyone what no person
    // is in (D-480).
    let kept = kept.map(|k| (*k).clone()).or_else(|| {
        f.role.as_ref()?;
        let everyone = Filters {
            role: None,
            ..f.clone()
        };
        let key = key_of(project, &everyone, map);
        let kept = cache.inner.closed.get(&key, closed?)?;
        Some(kept.for_any_role())
    });
    let started = Instant::now();
    let long = openlens_engine::Long::of(&state.query, project, f, map.map(|(_, v)| v)).await;
    // The newest release compared, beside the finding on it (#615): read with
    // the board, so a page reads it from the cache too.
    let blocks = async {
        tokio::join!(
            Box::pin(openlens_engine::board_reusing(
                &state.query,
                project,
                f,
                map,
                kept.as_ref(),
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
        )
    };
    let (blocks, own) = openlens_query::timed(Box::pin(blocks)).await;
    let (board, revenue, latest) = blocks;
    let revenue = revenue.map_err(|err| {
        tracing::warn!(project, %err, "revenue not computed");
        err.to_string()
    });
    let paid = revenue.as_ref().ok().and_then(Option::as_ref);
    note_first_payment(state, project, f, paid);
    // It does not make the board one that lacks a block: nothing concludes
    // from it. Its place says it (D-281).
    let unread_beside = openlens_engine::UnreadBeside {
        revenue: revenue.is_err(),
    };
    if !whole
        && let (Some(days), Ok(b)) = (closed, &board)
        && b.unread.is_empty()
        && b.window.as_ref().is_some_and(|w| w.until.is_some())
    {
        let blocks = openlens_engine::PeriodBlocks::of(b);
        cache.inner.closed.put(key.clone(), days, since, blocks);
    }
    // A board that failed is not kept: the next page computes it again.
    // Said in the log, since the page alone shows it (D-071).
    let mut board = board.inspect_err(|err| {
        tracing::warn!(project, %err, "board not computed; not cached");
        let end = End::Failed(openlens_engine::UnreadReason::of(err));
        let ran = started.elapsed();
        cache.attempted(key.clone(), (ran, ran), end);
    })?;
    if let openlens_engine::board_verdict::LatestRelease::Unavailable { reason } = &latest {
        tracing::warn!(project, %reason, "latest release not compared");
    }
    if let Some(r) = latest.report()
        && f.environment == openlens_engine::releases::PRODUCTION
    {
        let name = r.release.clone();
        state.caches.latest_release.insert(project.to_owned(), name);
    }
    board.latest_release = Some(latest);
    board.unread_beside = unread_beside;
    board.long_computed_at = long.oldest();
    // The week's feedback per feature for the findings (#718), read only
    // when a map names features. Kept with the board, as the
    // revenue is (#480): read on every page, it made a cached board page
    // as slow as a query (#791).
    if map.is_some() {
        board.feedback_week = crate::feedback::week(state, project, f).await;
    }
    let took = started.elapsed();
    let own = own_part(took, own, long.counted());
    let entry = Entry {
        generation,
        at: Instant::now(),
        took,
        cost: cost_of(cache.own(&key), own),
        board: Arc::new(board),
        revenue: Arc::new(revenue),
        parts: Parts::default(),
    };
    cache.inner.computed.fetch_add(1, Ordering::Relaxed);
    for u in &entry.board.unread {
        tracing::warn!(project, block = u.block.key(), err = %u.error, "board block not read");
    }
    cache.attempted(key.clone(), (took, own), End::with(&entry.board));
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

/// Keep the date of the project's first payment (#1356) when the board's
/// revenue finds one, in production: a test payment is not one.
fn note_first_payment(
    state: &AppState,
    project: &str,
    f: &Filters,
    revenue: Option<&openlens_engine::Revenue>,
) {
    let Some(at) = revenue.and_then(|r| r.first_at) else {
        return;
    };
    if f.environment != openlens_engine::releases::PRODUCTION {
        return;
    }
    if let Err(err) = state.meta.saw_payment(project, at) {
        tracing::warn!(project, %err, "first payment not kept");
    }
}

/// Go on with `work`, the comparison that the Releases page of `project` does
/// not wait for any more: one at a time per project, whatever it compares,
/// since each address of the page asks for its own (D-481). None when another
/// one runs: `work` is dropped, and the next page starts it again.
pub(crate) fn finish_comparison(
    boards: &BoardCache,
    project: &str,
    work: impl Future<Output = ()> + Send + 'static,
) -> Option<tokio::task::JoinHandle<()>> {
    let busy = Busy::with(boards, Work::Compare(project.to_owned()))?;
    Some(tokio::spawn(async move {
        let _busy = busy;
        work.await;
    }))
}

/// Compare the releases of the list that lack their better and worse counts
/// (#1367), in the background and once at a time per project and
/// environment: the next list has them. A rollup pass goes first, since its
/// tables make the comparison lighter.
pub(crate) fn compare_releases(state: &AppState, project: &str, environment: &str) {
    let (project, environment) = (project.to_owned(), environment.to_owned());
    let work = Work::Releases(project.clone(), environment.clone());
    let Some(busy) = Busy::with(&state.boards, work) else {
        return;
    };
    let state = state.behind_pages();
    tokio::spawn(async move {
        let _busy = busy;
        let _quiet = state.boards.inner.quiet.read().await;
        let began = Instant::now();
        let compared =
            openlens_engine::commands::releases::compare_listed(&state, &project, &environment);
        match compared.await {
            Ok(releases) => tracing::info!(
                project,
                releases,
                ms = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX),
                "releases compared"
            ),
            Err(err) => tracing::warn!(project, %err, "releases not compared"),
        }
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
    let Some(busy) = Busy::with(&state.boards, Work::Refresh(key.clone())) else {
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
