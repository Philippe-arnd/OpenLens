//! The churn rate of each day (D-375), counted behind the pages: after each
//! pass of the daily tables, for every project whose numbers are not kept.
//! That is once per UTC day, after a start, and after an erasure, which
//! forgets them. A page only reads what is kept.

use openlens_engine::churn::count_days;

use crate::AppState;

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

    use super::pass;
    use crate::AppState;
    use crate::jobs_tests::server_with;

    /// What Home says of the days, and the people gone on the last one.
    async fn home(state: &AppState, project: &str) -> (State, i64) {
        let b = openlens_engine::board(&state.query, project, &Default::default(), None).await;
        let daily = b.unwrap().home.churn.unwrap().daily.unwrap();
        (daily.state, daily.days.last().map_or(0, |d| d.churned))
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
