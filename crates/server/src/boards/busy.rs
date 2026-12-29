//! What the background tasks of the boards are working on, so that none
//! does the same work twice at the same time.

use std::collections::HashSet;
use std::hash::Hash;
use std::sync::{Arc, Mutex};

use super::{BoardCache, Inner};

/// The keys that tasks of one kind are working on.
type Keys<K> = Mutex<HashSet<K>>;

/// `key` is being worked on until this is dropped, at the end of its task or
/// when the task crashes: a key left there would never be computed again
/// before a restart.
pub(super) struct Busy<K: Eq + Hash> {
    cache: Arc<Inner>,
    keys: fn(&Inner) -> &Keys<K>,
    key: K,
}

impl<K: Eq + Hash + Clone> Busy<K> {
    /// `None` while another task works on `key`.
    pub(super) fn with(boards: &BoardCache, keys: fn(&Inner) -> &Keys<K>, key: K) -> Option<Self> {
        let new = keys(&boards.inner).lock().ok()?.insert(key.clone());
        new.then(|| Self {
            cache: boards.inner.clone(),
            keys,
            key,
        })
    }
}

impl<K: Eq + Hash> Drop for Busy<K> {
    fn drop(&mut self) {
        if let Ok(mut keys) = (self.keys)(&self.cache).lock() {
            keys.remove(&self.key);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[tokio::test]
    async fn a_task_that_crashes_leaves_its_key_to_the_next_one() {
        let boards = BoardCache::default();
        let start = |key: &str| Busy::with(&boards, |b| &b.deriving, key.to_owned());
        let busy = start("a").unwrap();
        assert!(start("a").is_none(), "one at a time");
        assert!(start("b").is_some(), "other keys do not wait");
        let task = tokio::spawn(async move {
            let _busy = busy;
            panic!("a bug");
        });
        assert!(task.await.unwrap_err().is_panic());
        assert!(start("a").is_some());
    }
}
