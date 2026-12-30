//! Reads the new recordings in the background (#1388): the moments of each
//! one are kept beside it, so that the list of recordings never opens one.
//! `replays.list` says which are not read yet.
//!
//! A pass takes the newest first, a few at a time, and stops after
//! [`PER_PROJECT`]: the next one goes on. A recording that cannot be read is
//! tried once, and again when it grows or when the server restarts.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use openlens_engine::commands::replays;

use crate::AppState;

/// Recordings read while the boards wait.
const BATCH: usize = 5;
/// The longest a pass stays on one project.
const PER_PROJECT: Duration = Duration::from_secs(60);

/// The recordings already tried, as they were then: project, session, bytes.
pub(crate) type Tried = HashSet<(String, String, u64)>;

/// Run [`pass`] every 10 minutes, the first two minutes after start.
pub(crate) fn spawn(state: AppState) {
    tokio::spawn(async move {
        let first = tokio::time::Instant::now() + Duration::from_secs(120);
        let mut t = tokio::time::interval_at(first, Duration::from_secs(600));
        t.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut tried = Tried::new();
        loop {
            t.tick().await;
            crate::rounds::caught("replay reading", pass(&state, &mut tried)).await;
        }
    });
}

/// Read what is not read yet, in every project.
pub(crate) async fn pass(state: &AppState, tried: &mut Tried) {
    let Ok(projects) = state.meta.projects() else {
        return;
    };
    tried.retain(|(p, _, _)| projects.iter().any(|x| x.id == *p));
    for p in projects {
        project(state, &p.id, tried).await;
    }
}

async fn project(state: &AppState, id: &str, tried: &mut Tried) {
    let waiting = match replays::waiting(state, id).await {
        Ok(w) => w,
        Err(err) => {
            tracing::warn!(
                project = id,
                ?err,
                "replay reading: the recordings cannot be listed"
            );
            return;
        }
    };
    let key = |s: &openlens_replay::Summary| (id.to_owned(), s.session_id.clone(), s.bytes);
    // One that is gone, or was read since, is not remembered.
    let now: Tried = waiting.iter().map(key).collect();
    tried.retain(|k| k.0 != id || now.contains(k));
    let new: Vec<_> = waiting
        .into_iter()
        .filter(|s| !tried.contains(&key(s)))
        .collect();
    let start = Instant::now();
    for batch in new.chunks(BATCH) {
        if start.elapsed() > PER_PROJECT {
            return;
        }
        // Never beside a board: both want the memory of the queries.
        let quiet = state.boards.exclusive().await;
        let read = replays::read_moments(state, id, batch).await;
        drop(quiet);
        if let Err(err) = read {
            // The events could not be read: tried again at the next pass.
            tracing::warn!(project = id, ?err, "replay reading: stopped");
            return;
        }
        tried.extend(batch.iter().map(key));
    }
}
