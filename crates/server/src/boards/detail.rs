//! The parts of a board that its page does not show (#1198, D-263): the
//! blocks of other pages ([`Aside`], #1318) and the longer [`Detail`]. Each is
//! computed when something asks for it, then kept beside the board it
//! belongs to. They follow its rules for that: new data, its longest age and
//! an erasure ([`super::BoardCache::forget`]) drop them all.

use std::sync::Arc;
use std::time::Instant;

use openlens_engine::{Aside, Board, Detail, EngineError, Filters, FullBoard, WithAside};
use openlens_featuremap::FeatureMap;
use tokio::sync::OnceCell;

use super::{RevenueResult, cached, old, served};
use crate::AppState;

/// The parts of one kept board: each empty until something asks for it.
#[derive(Clone, Default)]
pub(crate) struct Parts {
    aside: Arc<OnceCell<Aside>>,
    detail: Arc<OnceCell<Detail>>,
}

/// Why the blocks of other pages are not kept.
enum NotKept {
    /// The filters are not acceptable.
    Refused(EngineError),
    /// One could not be read: the next to ask reads them again.
    Partly(Box<Aside>),
}

impl Parts {
    /// The board `home` as it is served, with the blocks of other pages. The
    /// first caller reads them, the others wait for it. Those that could not
    /// be read are named (D-269), and nothing is kept.
    pub(crate) async fn beside(
        &self,
        state: &AppState,
        project: &str,
        f: &Filters,
        map: Option<(&FeatureMap, i64)>,
        home: Board,
    ) -> openlens_engine::Result<WithAside> {
        let read = || async {
            let aside = read_aside(state, project, f, map, &home).await;
            let aside = aside.map_err(NotKept::Refused)?;
            if aside.unread.is_empty() {
                Ok(aside)
            } else {
                Err(NotKept::Partly(Box::new(aside)))
            }
        };
        let mut aside = match self.aside.get_or_try_init(read).await {
            Ok(kept) => kept.clone(),
            Err(NotKept::Partly(aside)) => *aside,
            Err(NotKept::Refused(err)) => return Err(err),
        };
        aside.long_computed_at = aside.long_computed_at.filter(old);
        Ok(WithAside::of(home, aside))
    }

    /// The [`Detail`] of the board `b`. The first caller computes it, the
    /// others wait for it; a failure is not kept, nor what was made without
    /// one of the blocks beside `b`.
    async fn detail(
        &self,
        state: &AppState,
        project: &str,
        f: &Filters,
        map: Option<(&FeatureMap, i64)>,
        b: &WithAside,
    ) -> openlens_engine::Result<Detail> {
        let read = || compute(state, project, f, map, b);
        if !b.aside.unread.is_empty() {
            return read().await;
        }
        self.detail.get_or_try_init(read).await.cloned()
    }

    /// The whole board of `home`.
    pub(crate) async fn whole(
        &self,
        state: &AppState,
        project: &str,
        f: &Filters,
        map: Option<(&FeatureMap, i64)>,
        home: Board,
    ) -> openlens_engine::Result<FullBoard> {
        let b = self.beside(state, project, f, map, home).await?;
        let detail = self.detail(state, project, f, map, &b).await?;
        let whole = FullBoard::of(b.home, b.aside, detail);
        Ok(against_goals(state, project, whole))
    }

    /// Whether the blocks of other pages were read, and the detail computed.
    #[cfg(test)]
    pub(super) fn computed(&self) -> (bool, bool) {
        (self.aside.initialized(), self.detail.initialized())
    }
}

/// `whole` with every measure of it against its goal (D-376), those that
/// Home does not show too.
fn against_goals(state: &AppState, project: &str, mut whole: FullBoard) -> FullBoard {
    whole.read_goals(&state.meta, project);
    whole
}

/// The whole board of `project` for these filters, from the cache when
/// possible: [`super::board`] and its parts. It may lack a block too, and
/// all its [`Detail`] (D-276): they are not kept then, and the next to ask
/// computes them again.
pub(crate) async fn full(
    state: &AppState,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
) -> openlens_engine::Result<FullBoard> {
    let e = cached(state, project, f, map).await?;
    let home = served(state, project, f, map, &e).await;
    let b = e.parts.beside(state, project, f, map, home).await?;
    let whole = match e.parts.detail(state, project, f, map, &b).await {
        Ok(detail) => FullBoard::of(b.home, b.aside, detail),
        Err(err @ EngineError::InvalidFilter(_)) => return Err(err),
        Err(err) => FullBoard::without_parts(b.home, b.aside, &err),
    };
    Ok(against_goals(state, project, whole))
}

/// [`full`], for what decides something from it (D-269).
///
/// # Errors
/// A block of the board that could not be read: its parts are not computed
/// for nothing.
pub(crate) async fn full_if_read(
    state: &AppState,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
) -> openlens_engine::Result<FullBoard> {
    let e = cached(state, project, f, map).await?;
    e.board.all_read()?;
    let home = served(state, project, f, map, &e).await;
    let b = e.parts.beside(state, project, f, map, home).await?;
    b.aside.all_read()?;
    let detail = e.parts.detail(state, project, f, map, &b).await?;
    let whole = FullBoard::of(b.home, b.aside, detail);
    Ok(against_goals(state, project, whole))
}

/// [`super::board`] and its revenue for a board job (#515), with the parts of
/// the board: computed now when the job is asked for the `whole` board, else
/// by the first who reads them from the job.
pub(crate) async fn for_job(
    state: &AppState,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
    whole: bool,
) -> openlens_engine::Result<(Board, RevenueResult, Parts)> {
    let e = cached(state, project, f, map).await?;
    let board = served(state, project, f, map, &e).await;
    if whole {
        let parts = e.parts.whole(state, project, f, map, board.clone());
        parts.await?;
    }
    Ok((board, (*e.revenue).clone(), e.parts))
}

/// Read the blocks of `home` that other pages show, beside the other boards.
/// Kept for everyone like the board, so their queries have as long as the
/// board's (D-267). When what they start from cannot be read, none was.
async fn read_aside(
    state: &AppState,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
    home: &Board,
) -> openlens_engine::Result<Aside> {
    let _quiet = state.boards.inner.quiet.read().await;
    let started = Instant::now();
    let query = state.query.patient();
    let long = openlens_engine::Long::of(&query, project, f, map.map(|(_, v)| v)).await;
    let read = openlens_engine::board_aside(&query, project, f, map, home, &long);
    let aside = match Box::pin(read).await {
        Ok(aside) => aside,
        Err(err @ EngineError::InvalidFilter(_)) => return Err(err),
        Err(err) => Aside::failed(&err),
    };
    for u in &aside.unread {
        tracing::warn!(project, block = u.block.key(), err = %u.error, "board block not read");
    }
    tracing::info!(
        project,
        ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        "board blocks of other pages read"
    );
    Ok(aside)
}

/// Compute the [`Detail`] of `b`, as [`read_aside`] reads its blocks.
async fn compute(
    state: &AppState,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
    b: &WithAside,
) -> openlens_engine::Result<Detail> {
    let _quiet = state.boards.inner.quiet.read().await;
    let started = Instant::now();
    let query = state.query.patient();
    let detail = openlens_engine::board_detail(&query, project, f, map, &b.home, &b.aside);
    let detail = Box::pin(detail).await;
    match &detail {
        Ok(_) => tracing::info!(
            project,
            ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            "board parts computed"
        ),
        Err(err) => tracing::warn!(project, %err, "board parts not computed; not kept"),
    }
    detail
}
