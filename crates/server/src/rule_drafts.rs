//! The drafts of alert rules behind their page (#1375, D-401).
//!
//! Reading a project's history for them takes many queries: it runs in the
//! background when the page asks and what is kept is over a day old, once
//! at a time per project, and goes on when the page is closed. The page
//! shows what is kept meanwhile, with its date.

use std::sync::Arc;

use openlens_engine::commands::rules::{Suggested, suggest};
use openlens_engine::rules::Rule;
use openlens_meta::Project;

use crate::AppState;

/// Seconds after which the drafts are read again, when the page asks.
const FRESH: i64 = 24 * 3600;
/// The same when some of them could not be read.
const FRESH_IN_PART: i64 = 3600;

fn key(project: &str, tz: chrono_tz::Tz) -> String {
    format!("{project}\n{}", tz.name())
}

/// The drafts kept for the zone `tz`, if there are some, and whether they
/// are being read: the read starts here when it is time.
pub(crate) fn get(
    state: &AppState,
    p: &Project,
    tz: chrono_tz::Tz,
) -> (Option<Arc<Suggested>>, bool) {
    let key = key(&p.id, tz);
    let now = chrono::Utc::now();
    let kept = state.caches.rule_drafts.get(&key);
    let fresh = kept.as_ref().is_some_and(|k| {
        let limit = if k.complete() { FRESH } else { FRESH_IN_PART };
        now.timestamp() - k.at() < limit
    });
    if fresh {
        return (kept, false);
    }
    if let Some(claim) = state.caches.claim_drafts(&p.id) {
        let (state, p) = (state.behind_pages(), p.clone());
        tokio::spawn(async move {
            let read = Box::pin(suggest(&state, &p, true, tz, now)).await;
            let read = read.ok().map(Arc::new);
            state.caches.keep_drafts(&p.id, claim, key, read);
        });
    }
    (kept, true)
}

/// The rule kept as a draft under `rule`: what the page showed.
pub(crate) fn proposed(
    state: &AppState,
    project: &str,
    tz: chrono_tz::Tz,
    rule: &str,
) -> Option<Rule> {
    let kept = state.caches.rule_drafts.get(&key(project, tz))?;
    kept.proposed(rule).cloned()
}
