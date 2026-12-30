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
    /// Compare the newest releases of a project and an environment (#1367).
    Releases(String, String),
    /// Finish the comparison that the Releases page of a project stopped
    /// waiting for (D-481).
    Compare(String),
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

    /// D-481: a reader who asks for many comparisons and leaves has one of
    /// them go on, whatever the pairs.
    #[tokio::test]
    async fn one_comparison_per_project_goes_on_without_its_page() {
        let boards = BoardCache::default();
        let (end, ended) = tokio::sync::oneshot::channel::<()>();
        let first = async move {
            let _ = ended.await;
        };
        let first = crate::boards::finish_comparison(&boards, "a", first);
        let first = first.unwrap();
        let next = |p: &str| crate::boards::finish_comparison(&boards, p, async {});
        assert!(next("a").is_none(), "one at a time");
        assert!(next("b").is_some(), "another project does not wait");
        end.send(()).unwrap();
        first.await.unwrap();
        assert!(next("a").is_some());
    }

    #[tokio::test]
    async fn a_task_that_crashes_leaves_its_work_to_the_next_one() {
        let boards = BoardCache::default();
        let key = |p: &str| (p.to_owned(), String::new(), 0);
        let start = |p: &str| Busy::with(&boards, Work::Refresh(key(p)));
        let busy = start("a").unwrap();
        assert!(start("a").is_none(), "one at a time");
        assert!(start("b").is_some(), "other boards do not wait");
        let releases = Work::Releases("a".into(), String::new());
        assert!(Busy::with(&boards, releases).is_some(), "nor other work");
        let task = tokio::spawn(async move {
            let _busy = busy;
            panic!("a bug");
        });
        assert!(task.await.unwrap_err().is_panic());
        assert!(start("a").is_some());
    }
}
