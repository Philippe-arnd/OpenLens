//! The names that an app gives to its people (D-451), for the pages alone.
//! They are apart from [`crate::Person`], which commands give to agents and
//! to a model: a name is never in it. A name goes with the person's row when
//! they are forgotten, and by itself when their events have expired.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use rusqlite::{Connection, params};

use crate::{Meta, Result};

/// Ids looked up in one statement.
const AT_ONCE: usize = 500;

/// Add the columns to a store made before them: the name and when it was
/// received. The index holds the people with a name only: the pass that takes
/// the names away reads it, every ten minutes.
pub(crate) fn migrate(c: &Connection) -> rusqlite::Result<()> {
    for column in ["display_name", "named_at"] {
        let there: bool = c
            .prepare("SELECT 1 FROM pragma_table_info('persons') WHERE name = ?1")?
            .exists([column])?;
        if !there {
            c.execute_batch(&format!("ALTER TABLE persons ADD COLUMN {column} TEXT"))?;
        }
    }
    c.execute_batch(
        "CREATE INDEX IF NOT EXISTS persons_named ON persons (project, last_seen) \
         WHERE display_name IS NOT NULL",
    )
}

/// Takes away the names of the people of `?1` last seen before `?2`, when the
/// name was received before it too.
const EXPIRE: &str = "UPDATE persons SET display_name = NULL, named_at = NULL
     WHERE project = ?1 AND display_name IS NOT NULL AND last_seen < ?2
     AND COALESCE(named_at, '') < ?2";

impl Meta {
    /// The name of each of `ids` that has one.
    pub fn person_names(&self, project: &str, ids: &[&str]) -> Result<HashMap<String, String>> {
        self.read(|c| {
            let mut out = HashMap::new();
            for some in ids.chunks(AT_ONCE) {
                let marks = vec!["?"; some.len()].join(", ");
                let mut st = c.prepare(&format!(
                    "SELECT distinct_id, display_name FROM persons
                     WHERE project = ? AND display_name <> '' AND distinct_id IN ({marks})"
                ))?;
                let all = std::iter::once(&project).chain(some);
                let mut rows = st.query(rusqlite::params_from_iter(all))?;
                while let Some(r) = rows.next()? {
                    out.insert(r.get(0)?, r.get(1)?);
                }
            }
            Ok(out)
        })
    }

    /// Take the names away of the people last seen before `limit`, unless the
    /// name itself came later (an import gives old dates); how many.
    pub fn expire_person_names(&self, project: &str, limit: DateTime<Utc>) -> Result<usize> {
        self.with(|c| Ok(c.execute(EXPIRE, params![project, limit.to_rfc3339()])?))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::Seen;
    use chrono::Duration;

    fn seen<'a>(id: &'a str, name: Option<&'a str>, at: DateTime<Utc>) -> Seen<'a> {
        Seen {
            distinct_id: id,
            role: None,
            account: None,
            plan: None,
            name,
            at,
            signed_up: None,
        }
    }

    #[test]
    fn a_name_is_the_last_one_sent_and_can_be_taken_back() {
        let m = Meta::in_memory().unwrap();
        let now = Utc::now();
        let of = |id: &str| m.person_names("p", &[id, "other"]).unwrap().remove(id);
        let say = |name, at| {
            m.record_identify("p", &[seen("u1", name, at)], &[])
                .unwrap()
        };
        say(None, now - Duration::hours(4));
        assert_eq!(of("u1"), None);
        say(Some("Lena Fischer"), now - Duration::hours(3));
        assert_eq!(of("u1").as_deref(), Some("Lena Fischer"));
        // Sent without a name, or late: the name stays.
        say(None, now - Duration::hours(2));
        say(Some("Old Name"), now - Duration::hours(9));
        assert_eq!(of("u1").as_deref(), Some("Lena Fischer"));
        say(Some(""), now - Duration::hours(1));
        assert_eq!(of("u1"), None);
    }

    #[test]
    fn a_name_goes_with_the_person_and_with_their_data() {
        let m = Meta::in_memory().unwrap();
        let now = Utc::now();
        let old = now - Duration::days(401);
        let all = [
            seen("gone", Some("Ada"), now - Duration::hours(1)),
            seen("old", Some("Grace"), old),
            seen("here", Some("Lena"), now - Duration::hours(1)),
        ];
        m.record_identify("p", &all, &[]).unwrap();
        m.forget_until("p", &["gone".to_owned()], crate::FOR_EVER)
            .unwrap();
        let limit = now - Duration::days(400);
        // An import gave it today, with the old date of the account.
        assert_eq!(m.expire_person_names("p", limit).unwrap(), 0);
        m.with(|c| {
            let sql = "UPDATE persons SET named_at = ?1";
            Ok(c.execute(sql, [old.to_rfc3339()])?)
        })
        .unwrap();
        assert_eq!(m.expire_person_names("p", limit).unwrap(), 1);
        let left = m.person_names("p", &["gone", "old", "here"]).unwrap();
        assert_eq!(left.into_keys().collect::<Vec<_>>(), ["here"]);
        assert!(m.person("p", "old").unwrap().is_some(), "only the name");
    }

    /// The pass runs often, under the lock of every write: it reads the
    /// people with a name and nobody else.
    #[test]
    fn the_pass_reads_only_the_people_with_a_name() {
        let m = Meta::in_memory().unwrap();
        let plan: String = m
            .read(|c| {
                let sql = format!("EXPLAIN QUERY PLAN {EXPIRE}");
                Ok(c.query_row(&sql, ["p", "2026"], |r| r.get(3))?)
            })
            .unwrap();
        assert!(plan.contains("persons_named"), "{plan}");
    }

    /// What commands, agents and a model read of a person has no name.
    #[test]
    fn a_profile_does_not_hold_the_name() {
        let m = Meta::in_memory().unwrap();
        let one = seen("u1", Some("Lena Fischer"), Utc::now());
        m.record_identify("p", &[one], &[]).unwrap();
        let profile = m.person("p", "u1").unwrap().unwrap();
        assert!(!format!("{profile:?}").contains("Lena"));
    }
}
