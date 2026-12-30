//! What the background tasks of the boards are working on, so that none
//! does the same work twice at the same time.

use std::sync::Arc;

use super::BoardCache;
use super::cache::{Inner, Key};

/// The work of one background task.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Work {
    /// Compute a board again.
    Refresh(Key),
    /// Read the recordings whose frictions a board left out (#1060), of a
    /// project, an environment and a release.
    Frictions(String, String, Option<String>),
    /// Compare the newest releases of a project and an environment (#1367).
    Releases(String, String),
}

/// The work is being done until this is dropped, at the end of its task or
/// when the task crashes: work left there would never be done again before a
/// restart.
pub(super) struct Busy {
    cache: Arc<Inner>,
    work: Work,
}

impl Busy {
    /// `None` while another task does `work`.
    pub(super) fn with(boards: &BoardCache, work: Work) -> Option<Self> {
        let new = boards.inner.busy.lock().ok()?.insert(work.clone());
        new.then(|| Self {
            cache: boards.inner.clone(),
            work,
        })
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        if let Ok(mut busy) = self.cache.busy.lock() {
            busy.remove(&self.work);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[tokio::test]
    async fn a_task_that_crashes_leaves_its_work_to_the_next_one() {
        let boards = BoardCache::default();
        let key = |p: &str| (p.to_owned(), String::new(), 0);
        let start = |p: &str| Busy::with(&boards, Work::Refresh(key(p)));
        let busy = start("a").unwrap();
        assert!(start("a").is_none(), "one at a time");
        assert!(start("b").is_some(), "other boards do not wait");
        let frictions = Work::Frictions("a".into(), String::new(), None);
        assert!(Busy::with(&boards, frictions).is_some(), "nor other work");
        let task = tokio::spawn(async move {
            let _busy = busy;
            panic!("a bug");
        });
        assert!(task.await.unwrap_err().is_panic());
        assert!(start("a").is_some());
    }
}
