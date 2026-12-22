//! The subtraction review's board card (#1082, D-176). The review reads
//! map health, a board, the revenue and the releases, so the board never
//! waits for it: it is read in the background on the board's first view,
//! and its card is kept an hour per project, environment and map version.

use std::sync::Arc;

use openlens_engine::Insight;

use crate::AppState;

/// The review's card for `env` and map `version`, once read (none when no
/// feature is to retire); starts the read when there is none.
pub(crate) fn card(state: &AppState, project: &str, env: &str, version: i64) -> Option<Insight> {
    let key = format!("{project}\n{env}\n{version}");
    if let Some(c) = state.caches.subtraction.get(&key) {
        return (*c).clone();
    }
    // Claim the read once; a running read is left as it is, so a stuck
    // one expires with its entry and the next view starts it again.
    let start = state.caches.subtraction_reading.get(&key).is_none()
        && state
            .caches
            .subtraction_reading
            .update(key.clone(), |running| (Some(()), running.is_none()))
            == Some(true);
    if start {
        let (state, project, env) = (state.clone(), project.to_owned(), env.to_owned());
        tokio::spawn(async move {
            let map = crate::load_map(&state, &project)
                .await
                .filter(|(_, v)| *v == version);
            if let Some((map, v)) = map {
                match openlens_engine::subtraction::read(&state, &project, &env, &map, v).await {
                    Ok(r) => {
                        let mut card = r.card();
                        if let Some(c) = card.as_mut() {
                            c.app_outcomes =
                                openlens_engine::outcomes::of_card(&map, c.kind, &c.subject);
                        }
                        state.caches.subtraction.insert(key.clone(), Arc::new(card));
                    }
                    Err(err) => tracing::warn!(%project, %err, "subtraction review not read"),
                }
            }
            state.caches.subtraction_reading.remove(&key);
        });
    }
    None
}
