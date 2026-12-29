//! The parts of a board that its page does not show (#1198, D-263): computed
//! when something asks for the whole board, then kept beside the board they
//! belong to. They follow its rules for that: new data, its longest age and
//! an erasure ([`super::BoardCache::forget`]) drop both.

use std::sync::Arc;
use std::time::Instant;

use openlens_engine::{Board, Detail, EngineError, Filters, FullBoard};
use openlens_featuremap::FeatureMap;

use super::{Entry, RevenueResult, cached, served};
use crate::AppState;

/// The parts of one kept board: empty until something asks for them.
#[derive(Clone, Default)]
pub(crate) struct Parts(Arc<tokio::sync::OnceCell<Detail>>);

impl Parts {
    /// The parts of the board `home`. The first caller computes them, the
    /// others wait for it; a failure is not kept.
    pub(crate) async fn of(
        &self,
        state: &AppState,
        project: &str,
        f: &Filters,
        map: Option<(&FeatureMap, i64)>,
        home: &Board,
    ) -> openlens_engine::Result<&Detail> {
        self.0
            .get_or_try_init(|| compute(state, project, f, map, home))
            .await
    }

    #[cfg(test)]
    pub(super) fn computed(&self) -> bool {
        self.0.initialized()
    }
}

/// The whole board of `project` for these filters, from the cache when
/// possible: [`super::board`] and its parts. It may lack a block too, and
/// all its parts (D-276): they are not kept then, and the next to ask
/// computes them again.
pub(crate) async fn full(
    state: &AppState,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
) -> openlens_engine::Result<FullBoard> {
    let e = cached(state, project, f, map).await?;
    match with_parts(state, project, f, map, &e).await {
        Err(err) if !matches!(err, EngineError::InvalidFilter(_)) => {
            let home = served(state, project, f, map, &e).await;
            Ok(FullBoard::without_parts(home, &err))
        }
        whole => whole,
    }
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
    with_parts(state, project, f, map, &e).await
}

async fn with_parts(
    state: &AppState,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
    e: &Entry,
) -> openlens_engine::Result<FullBoard> {
    let detail = e.parts.of(state, project, f, map, &e.board).await?.clone();
    Ok(FullBoard::of(
        served(state, project, f, map, e).await,
        detail,
    ))
}

/// [`super::with_revenue`] for a board job (#515), with the parts of the
/// board: computed now when the job is asked for the `whole` board, else by
/// the first who reads them from the job.
pub(crate) async fn for_job(
    state: &AppState,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
    whole: bool,
) -> openlens_engine::Result<(Board, RevenueResult, Parts)> {
    let e = cached(state, project, f, map).await?;
    if whole {
        e.parts.of(state, project, f, map, &e.board).await?;
    }
    let board = served(state, project, f, map, &e).await;
    Ok((board, (*e.revenue).clone(), e.parts))
}

/// Compute the parts of `home`, beside the other boards. Kept for everyone
/// like the board, so their queries have as long as the board's (D-267).
async fn compute(
    state: &AppState,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
    home: &Board,
) -> openlens_engine::Result<Detail> {
    let _quiet = state.boards.inner.quiet.read().await;
    let started = Instant::now();
    let query = state.query.patient();
    let detail = Box::pin(openlens_engine::board_detail(&query, project, f, map, home)).await;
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
