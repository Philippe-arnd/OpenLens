//! The churn rate of each day (D-375), counted behind the pages: after each
//! pass of the daily tables, for every project whose numbers are not kept.
//! That is once per UTC day, after a start, and after an erasure, which
//! forgets them. A page only reads what is kept.
//!
//! What people did before they left (D-390) comes next, on a task of its own
//! ([`spawn`]): it reads the events of 90 days, and neither a compaction nor
//! the boards wait for it.

use openlens_engine::Filters;
use openlens_engine::churn::{count_days, count_reasons};
use openlens_featuremap::FeatureMap;
use tokio::sync::watch::Receiver;

use crate::AppState;

/// After each pass of the daily tables, which `passed` tells, count what
/// people did before they left where it is not kept. After a start, the
/// default boards go first: `first_boards` tells when they were computed.
pub(crate) fn spawn(state: AppState, mut passed: Receiver<bool>, mut first_boards: Receiver<bool>) {
    tokio::spawn(async move {
        while passed.changed().await.is_ok() {
            // Without anybody to compute them, there is nothing to wait for.
            let _ = first_boards.wait_for(|done| *done).await;
            crate::rounds::caught("churn reasons", reasons(&state)).await;
        }
    });
}

/// Count what people did before they left, for every project that lacks it,
/// one after the other. A project that fails is tried again at the next
/// pass.
///
/// Returns how many projects were counted.
pub(crate) async fn reasons(state: &AppState) -> usize {
    let projects = match state.meta.projects() {
        Ok(projects) => projects,
        Err(err) => {
            tracing::warn!(%err, "churn reasons: the projects could not be read");
            return 0;
        }
    };
    let mut counted = 0;
    for p in projects {
        let map = crate::load_map(state, &p.id).await;
        let map = map.as_ref().map(|(m, _)| m);
        let q = state.query.patient();
        match count_reasons(&q, &p.id, map, &Filters::default()).await {
            Ok(done) => counted += usize::from(done),
            Err(err) => tracing::warn!(project = %p.id, %err, "churn reasons: not counted"),
        }
    }
    counted
}

/// Count them for the filters `f` that somebody asks for, behind the pages.
pub(crate) fn start(state: &AppState, project: String, map: Option<FeatureMap>, f: Filters) {
    let q = state.query.behind_pages().patient();
    tokio::spawn(async move {
        if let Err(err) = count_reasons(&q, &project, map.as_ref(), &f).await {
            tracing::warn!(%project, %err, "churn reasons: not counted");
        }
    });
}

/// Count the days of every project that lacks them, one project after the
/// other. A project that fails is tried again at the next pass.
///
/// Returns how many projects were counted.
pub(crate) async fn pass(state: &AppState) -> usize {
    let projects = match state.meta.projects() {
        Ok(projects) => projects,
        Err(err) => {
            tracing::warn!(%err, "churn per day: the projects could not be read");
            return 0;
        }
    };
    let mut counted = 0;
    for p in projects {
        let map = crate::load_map(state, &p.id).await;
        let map = map.as_ref().map(|(m, _)| m);
        match count_days(&state.query, &p.id, map).await {
            Ok(true) => {
                counted += 1;
                // The boards that say that it is being counted.
                state.boards.bump(&p.id);
            }
            Ok(false) => {}
            Err(err) => tracing::warn!(project = %p.id, %err, "churn per day: not counted"),
        }
    }
    counted
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, Utc};
    use openlens_engine::churn::State;

    use super::{pass, reasons};
    use crate::AppState;
    use crate::jobs_tests::server_with;

    /// What Home says of the days, and the people gone on the last one.
    async fn home(state: &AppState, project: &str) -> (State, i64) {
        let b = openlens_engine::board(&state.query, project, &Default::default(), None).await;
        let daily = b.unwrap().home.churn.unwrap().daily.unwrap();
        (daily.state, daily.days.last().map_or(0, |d| d.churned))
    }

    /// A new day, a start and an erasure have the reasons counted once.
    #[tokio::test]
    async fn the_reasons_are_counted_once_and_again_after_an_erasure() {
        let dir = tempfile::tempdir().unwrap();
        let day = Utc::now().date_naive() - Duration::days(20);
        let (state, project) = server_with(dir.path(), &[day]).await;
        let state = AppState {
            query: state.query.clone().keeping_long(),
            ..state
        };
        assert_eq!([reasons(&state).await, reasons(&state).await], [1, 0]);
        crate::privacy::erased(&state, &project);
        assert_eq!([reasons(&state).await, reasons(&state).await], [1, 0]);
    }

    /// Home opens first after a start: the reasons wait for its board, then
    /// are counted without another pass.
    #[tokio::test]
    async fn the_reasons_wait_for_the_first_boards() {
        let dir = tempfile::tempdir().unwrap();
        let day = Utc::now().date_naive() - Duration::days(20);
        let (state, _) = server_with(dir.path(), &[day]).await;
        let reads = openlens_query::Reads::default();
        let state = AppState {
            query: state.query.clone().keeping_long().noting(&reads),
            ..state
        };
        let (passed, on_pass) = tokio::sync::watch::channel(false);
        let (ahead, first_boards) = tokio::sync::watch::channel(false);
        super::spawn(state, on_pass, first_boards);
        passed.send_replace(true);
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert!(reads.take().is_empty(), "the boards are not there yet");

        ahead.send_replace(true);
        let counted = async {
            while reads.take().is_empty() {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        };
        let limit = std::time::Duration::from_secs(20);
        tokio::time::timeout(limit, counted).await.unwrap();
    }

    /// Home never counts the days: it says that they are being counted until
    /// the pass has, and the pass counts them once, then again after an
    /// erasure.
    #[tokio::test]
    async fn the_days_are_counted_once_and_again_after_an_erasure() {
        let dir = tempfile::tempdir().unwrap();
        let today = Utc::now().date_naive();
        let days = [60, 40, 20].map(|n| today - Duration::days(n));
        let (state, project) = server_with(dir.path(), &days).await;
        let state = AppState {
            query: state.query.clone().keeping_long(),
            ..state
        };
        assert_eq!(home(&state, &project).await, (State::BeingCounted, 0));
        assert_eq!(home(&state, &project).await.0, State::BeingCounted);

        assert_eq!(pass(&state).await, 1);
        // Seen 20 days ago: gone.
        assert_eq!(home(&state, &project).await, (State::Counted, 1));
        assert_eq!(home(&state, &project).await, (State::Counted, 1));
        assert_eq!(pass(&state).await, 0, "kept until the next day");

        crate::privacy::erased(&state, &project);
        assert_eq!(home(&state, &project).await.0, State::BeingCounted);
        assert_eq!(pass(&state).await, 1);
        assert_eq!(home(&state, &project).await, (State::Counted, 1));
    }
}
