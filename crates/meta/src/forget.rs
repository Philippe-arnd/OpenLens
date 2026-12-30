//! People forgotten on request (erasure). Moved out of lib.rs as is (#307).
//!
//! Someone who **left** is forgotten for ever: whatever their id sends later
//! is dropped. Someone who only **withdrew** from detailed measurement is
//! forgotten up to a moment (D-301): what is older than it is erased and
//! dropped, and what they send after it, once they accepted again, is kept.

use super::*;

/// The time of a person marked forgotten whose events are not erased yet:
/// before every other.
const NOT_ERASED: i64 = -1;

/// The moment of someone who left: later than every event.
pub const FOR_EVER: i64 = i64::MAX;

/// The people forgotten in a project, each with the moment (microseconds
/// since the Unix epoch, UTC) before which what they sent is erased:
/// [`FOR_EVER`] for someone who left.
pub type Forgotten = HashMap<String, i64>;

impl Meta {
    /// Forget people (#230): their events are rewritten out of the files
    /// and new ones are dropped at capture. Also drops their person rows,
    /// role and plan history
    /// and identity rows (ids and aliases, #450). The list stays (it is re-applied after a restore).
    pub fn forget(&self, project: &str, ids: &[String]) -> Result<()> {
        self.forget_until(project, ids, FOR_EVER)
    }

    /// [`Self::forget`] for what `ids` sent before `until` only (microseconds
    /// since the Unix epoch, UTC): they are measured again from then on
    /// (D-301). A moment never goes back, and someone who left stays gone.
    pub fn forget_until(&self, project: &str, ids: &[String], until: i64) -> Result<()> {
        let now = Utc::now().timestamp();
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            for id in ids {
                // `max` with a NULL (someone who left) is NULL.
                tx.execute(
                    "INSERT INTO forgotten (project, distinct_id, at, until) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT (project, distinct_id) DO UPDATE SET
                       at = excluded.at, until = max(forgotten.until, excluded.until)",
                    params![project, id, now, stored(until)],
                )?;
                tx.execute(
                    "DELETE FROM persons WHERE project = ?1 AND distinct_id = ?2",
                    params![project, id],
                )?;
                tx.execute(
                    "DELETE FROM role_history WHERE project = ?1 AND distinct_id = ?2",
                    params![project, id],
                )?;
                tx.execute(
                    "DELETE FROM plan_history WHERE project = ?1 AND distinct_id = ?2",
                    params![project, id],
                )?;
                // An app whose account is one person (#1102).
                tx.execute(
                    "DELETE FROM subscriptions WHERE project = ?1 AND account = ?2",
                    params![project, id],
                )?;
                identity::forget_in(&tx, project, id)?;
            }
            tx.commit()?;
            Ok(())
        })?;
        self.forgotten_changed(project);
        Ok(())
    }

    /// Drop what `id` sends from before `until` ([`FOR_EVER`]: all of it),
    /// and erase nothing yet: for an
    /// erasure that has to run again to find their anonymous ids. What links
    /// them stays, so the passes that erase the forgotten people again
    /// ([`Self::forgotten_since`]) leave this one out until [`Self::forget`].
    /// A person already forgotten stays so.
    pub fn mark_forgotten(&self, project: &str, id: &str, until: i64) -> Result<()> {
        self.with(|c| {
            // Someone who withdrew before and came back has new links: they
            // are left out of the passes again. Every value read below is the
            // one from before this statement.
            c.execute(
                "INSERT INTO forgotten (project, distinct_id, at, until) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (project, distinct_id) DO UPDATE SET
                   at = CASE WHEN forgotten.until < ?5 THEN excluded.at ELSE forgotten.at END,
                   until = max(forgotten.until, excluded.until)",
                params![project, id, NOT_ERASED, stored(until), until],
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

    /// Is what this person sends now dropped? Not for someone who withdrew:
    /// they may have accepted again since.
    pub fn is_forgotten(&self, project: &str, id: &str) -> Result<bool> {
        self.is_forgotten_at(project, id, Utc::now().timestamp_micros())
    }

    /// Is what this person did at `at` (microseconds since the Unix epoch,
    /// UTC) forgotten?
    pub fn is_forgotten_at(&self, project: &str, id: &str, at: i64) -> Result<bool> {
        let before = |set: &Forgotten| set.get(id).is_some_and(|until| at < *until);
        if let Ok(cache) = self.forgotten.lock()
            && let Some(set) = cache.get(project)
        {
            return Ok(before(set));
        }
        let generation = self.forgotten_gen.load(std::sync::atomic::Ordering::SeqCst);
        let set: Forgotten = self.read(|c| {
            let mut st =
                c.prepare("SELECT distinct_id, until FROM forgotten WHERE project = ?1")?;
            let rows = st.query_map([project], person_until)?;
            Ok(rows.collect::<rusqlite::Result<Forgotten>>()?)
        })?;
        let found = before(&set);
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
    pub fn forgotten_since(&self, project: &str, since: i64) -> Result<Forgotten> {
        self.read(|c| {
            let mut st = c.prepare(
                "SELECT distinct_id, until FROM forgotten WHERE project = ?1 AND at >= ?2 AND at != ?3",
            )?;
            let rows = st
                .query_map(params![project, since, NOT_ERASED], person_until)?
                .collect::<rusqlite::Result<Forgotten>>()?;
            Ok(rows)
        })
    }
}

/// `until` as stored: `NULL` for someone who left, like every row written
/// before D-301.
fn stored(until: i64) -> Option<i64> {
    (until != FOR_EVER).then_some(until)
}

fn person_until(r: &rusqlite::Row<'_>) -> rusqlite::Result<(String, i64)> {
    Ok((r.get(0)?, r.get::<_, Option<i64>>(1)?.unwrap_or(FOR_EVER)))
}

/// Is what `id` did at `at` (microseconds since the Unix epoch, UTC)
/// forgotten, as stored now? For the writers of the person and identity
/// tables, inside their own transaction.
pub(crate) fn dropped_in(
    c: &Connection,
    project: &str,
    id: &str,
    at: i64,
) -> rusqlite::Result<bool> {
    c.prepare_cached(
        "SELECT 1 FROM forgotten
         WHERE project = ?1 AND distinct_id = ?2 AND (until IS NULL OR ?3 < until)",
    )?
    .exists(params![project, id, at])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_marked_forgotten_keeps_their_links_until_they_are_erased() {
        let m = Meta::in_memory().unwrap();
        let ana = ("ana".to_owned(), Some("anon-1".to_owned()), 1, false);
        m.record_identities("p", &[ana]).unwrap();
        m.mark_forgotten("p", "ana", FOR_EVER).unwrap();
        assert!(m.is_forgotten("p", "ana").unwrap());
        assert_eq!(m.aliases_of("p", "ana").unwrap(), ["anon-1"]);
        assert!(m.forgotten_since("p", 0).unwrap().is_empty());
        m.forget("p", &["ana".to_owned()]).unwrap();
        // Marked again, they are still among the people to erase.
        m.mark_forgotten("p", "ana", FOR_EVER).unwrap();
        assert_eq!(m.forgotten_since("p", 0).unwrap(), left("ana"));
    }

    fn left(id: &str) -> Forgotten {
        Forgotten::from([(id.to_owned(), FOR_EVER)])
    }

    #[test]
    fn someone_who_withdrew_is_forgotten_up_to_that_moment_only() {
        let m = Meta::in_memory().unwrap();
        let ids = ["ana".to_owned()];
        m.forget_until("p", &ids, 1_000).unwrap();
        assert!(m.is_forgotten_at("p", "ana", 999).unwrap());
        assert!(!m.is_forgotten_at("p", "ana", 1_000).unwrap());
        assert!(!m.is_forgotten("p", "ana").unwrap(), "they may be back");
        // What comes late is dropped, what they do since is recorded.
        let on = |at| ("ana".to_owned(), None, at, false);
        assert!(!m.record_identities("p", &[on(999)]).unwrap());
        assert!(m.record_identities("p", &[on(1_000)]).unwrap());
        // A second withdrawal moves the moment on; it never goes back.
        m.forget_until("p", &ids, 5_000).unwrap();
        m.forget_until("p", &ids, 2_000).unwrap();
        assert!(m.is_forgotten_at("p", "ana", 4_999).unwrap());
        assert!(!m.is_forgotten_at("p", "ana", 5_000).unwrap());
        // Leaving wins, whatever comes after.
        m.forget("p", &ids).unwrap();
        m.forget_until("p", &ids, 9_000).unwrap();
        m.mark_forgotten("p", "ana", 10_000).unwrap();
        assert_eq!(m.forgotten_since("p", 0).unwrap(), left("ana"));
        assert!(m.is_forgotten("p", "ana").unwrap());
    }

    #[test]
    fn a_withdrawal_only_marked_is_left_out_of_the_passes() {
        let m = Meta::in_memory().unwrap();
        m.forget_until("p", &["ana".to_owned()], 1_000).unwrap();
        m.mark_forgotten("p", "ana", 5_000).unwrap();
        assert!(m.is_forgotten_at("p", "ana", 4_999).unwrap());
        assert!(m.forgotten_since("p", 0).unwrap().is_empty());
        m.forget_until("p", &["ana".to_owned()], 6_000).unwrap();
        assert_eq!(m.forgotten_since("p", 0).unwrap()["ana"], 6_000);
    }

    #[test]
    fn a_late_identify_does_not_bring_an_erased_profile_back() {
        let m = Meta::in_memory().unwrap();
        let at = |s: i64| DateTime::from_timestamp(s, 0).unwrap();
        let seen = |s: i64| Seen {
            distinct_id: "ana",
            role: Some("nurse"),
            account: None,
            plan: None,
            name: None,
            at: at(s),
            signed_up: None,
        };
        m.forget_until("p", &["ana".to_owned()], 1_000_000).unwrap();
        m.record_identify("p", &[seen(0)], &[]).unwrap();
        assert!(m.person("p", "ana").unwrap().is_none());
        m.record_identify("p", &[seen(2)], &[]).unwrap();
        assert!(m.person("p", "ana").unwrap().is_some());
    }

    #[test]
    fn a_store_from_before_the_moments_keeps_everyone_forgotten() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(SCHEMA).unwrap();
        c.execute_batch("ALTER TABLE forgotten DROP COLUMN until")
            .unwrap();
        c.execute_batch("INSERT INTO forgotten VALUES ('p', 'ana', 5)")
            .unwrap();
        migrate(&c).unwrap();
        migrate(&c).unwrap();
        assert!(dropped_in(&c, "p", "ana", 1).unwrap());
        assert!(!dropped_in(&c, "p", "bob", 1).unwrap());
    }
}
