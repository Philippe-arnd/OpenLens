//! People forgotten on request (erasure). Moved out of lib.rs as is (#307).

use super::*;

/// The time of a person marked forgotten whose events are not erased yet:
/// before every other.
const NOT_ERASED: i64 = -1;

impl Meta {
    /// Forget people (#230): their events are rewritten out of the files
    /// and new ones are dropped at capture. Also drops their person rows,
    /// role and plan history
    /// and identity rows (ids and aliases, #450). The list stays (it is re-applied after a restore).
    pub fn forget(&self, project: &str, ids: &[String]) -> Result<()> {
        let now = Utc::now().timestamp();
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            for id in ids {
                tx.execute(
                    "INSERT OR REPLACE INTO forgotten (project, distinct_id, at) VALUES (?1, ?2, ?3)",
                    params![project, id, now],
                )?;
                tx.execute("DELETE FROM persons WHERE project = ?1 AND distinct_id = ?2", params![project, id])?;
                tx.execute("DELETE FROM role_history WHERE project = ?1 AND distinct_id = ?2", params![project, id])?;
                tx.execute("DELETE FROM plan_history WHERE project = ?1 AND distinct_id = ?2", params![project, id])?;
                // An app whose account is one person (#1102).
                tx.execute("DELETE FROM subscriptions WHERE project = ?1 AND account = ?2", params![project, id])?;
                identity::forget_in(&tx, project, id)?;
            }
            tx.commit()?;
            Ok(())
        })?;
        self.forgotten_changed(project);
        Ok(())
    }

    /// Drop what `id` sends from now on, and erase nothing yet: for an
    /// erasure that has to run again to find their anonymous ids. What links
    /// them stays, so the passes that erase the forgotten people again
    /// ([`Self::forgotten_since`]) leave this one out until [`Self::forget`].
    /// A person already forgotten stays so.
    pub fn mark_forgotten(&self, project: &str, id: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT OR IGNORE INTO forgotten (project, distinct_id, at) VALUES (?1, ?2, ?3)",
                params![project, id, NOT_ERASED],
            )?;
            Ok(())
        })?;
        self.forgotten_changed(project);
        Ok(())
    }

    /// The stored list of `project` changed: the next lookup reads it.
    pub(crate) fn forgotten_changed(&self, project: &str) {
        if let Ok(mut cache) = self.forgotten.lock() {
            self.forgotten_gen
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            cache.remove(project);
        }
    }

    /// Is this person forgotten?
    pub fn is_forgotten(&self, project: &str, id: &str) -> Result<bool> {
        if let Ok(cache) = self.forgotten.lock()
            && let Some(set) = cache.get(project)
        {
            return Ok(set.contains(id));
        }
        let generation = self.forgotten_gen.load(std::sync::atomic::Ordering::SeqCst);
        let set: HashSet<String> = self.read(|c| {
            let mut st = c.prepare("SELECT distinct_id FROM forgotten WHERE project = ?1")?;
            let rows = st.query_map([project], |r| r.get::<_, String>(0))?;
            Ok(rows.collect::<rusqlite::Result<HashSet<_>>>()?)
        })?;
        let found = set.contains(id);
        // Cached only if no forget happened since the read: the bump and the
        // check both run under the cache lock.
        if let Ok(mut cache) = self.forgotten.lock()
            && self.forgotten_gen.load(std::sync::atomic::Ordering::SeqCst) == generation
        {
            cache.insert(project.to_owned(), Arc::new(set));
        }
        Ok(found)
    }

    /// People forgotten since `since` (Unix seconds), except those only marked
    /// ([`Self::mark_forgotten`]).
    pub fn forgotten_since(&self, project: &str, since: i64) -> Result<Vec<String>> {
        self.read(|c| {
            let mut st = c.prepare(
                "SELECT distinct_id FROM forgotten WHERE project = ?1 AND at >= ?2 AND at != ?3",
            )?;
            let rows = st
                .query_map(params![project, since, NOT_ERASED], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<String>>>()?;
            Ok(rows)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_marked_forgotten_keeps_their_links_until_they_are_erased() {
        let m = Meta::in_memory().unwrap();
        let ana = ("ana".to_owned(), Some("anon-1".to_owned()), 1, false);
        m.record_identities("p", &[ana]).unwrap();
        m.mark_forgotten("p", "ana").unwrap();
        assert!(m.is_forgotten("p", "ana").unwrap());
        assert_eq!(m.aliases_of("p", "ana").unwrap(), ["anon-1"]);
        assert!(m.forgotten_since("p", 0).unwrap().is_empty());
        m.forget("p", &["ana".to_owned()]).unwrap();
        // Marked again, they are still among the people to erase.
        m.mark_forgotten("p", "ana").unwrap();
        assert_eq!(m.forgotten_since("p", 0).unwrap(), ["ana"]);
    }
}
