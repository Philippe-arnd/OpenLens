//! The last board views of each dashboard user (#1060, D-168), for
//! *Since your visit* on the board. One row per (user, project,
//! environment): when the board was last viewed and what it showed then,
//! and the visit before it, the one the strip compares with. What the
//! board showed is kept as short hashes, never its text. The rules are
//! the engine's (`openlens_engine::board_visit`); this module stores.

use super::*;

/// The table, created next to the main schema.
pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS board_visits (
  user_id TEXT NOT NULL,
  project TEXT NOT NULL,
  environment TEXT NOT NULL,
  seen_at INTEGER NOT NULL,
  seen_keys TEXT NOT NULL,
  since_at INTEGER,
  since_keys TEXT,
  PRIMARY KEY (user_id, project, environment)
);
";

/// A user's board visits in one project and environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardVisit {
    /// The last view (Unix seconds).
    pub seen_at: i64,
    /// What it showed: hashes, comma-separated.
    pub seen_keys: String,
    /// The visit before it (Unix seconds): the one compared with.
    pub since_at: Option<i64>,
    /// What that visit showed.
    pub since_keys: Option<String>,
}

impl Meta {
    /// A user's board visits in `project` and `environment`, if any.
    pub fn board_visit(
        &self,
        user: &str,
        project: &str,
        environment: &str,
    ) -> Result<Option<BoardVisit>> {
        self.read(|c| {
            Ok(c.query_row(
                "SELECT seen_at, seen_keys, since_at, since_keys FROM board_visits \
                 WHERE user_id = ?1 AND project = ?2 AND environment = ?3",
                params![user, project, environment],
                |r| {
                    Ok(BoardVisit {
                        seen_at: r.get(0)?,
                        seen_keys: r.get(1)?,
                        since_at: r.get(2)?,
                        since_keys: r.get(3)?,
                    })
                },
            )
            .optional()?)
        })
    }

    /// Store a user's board visits in `project` and `environment`.
    pub fn set_board_visit(
        &self,
        user: &str,
        project: &str,
        environment: &str,
        v: &BoardVisit,
    ) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT OR REPLACE INTO board_visits \
                 (user_id, project, environment, seen_at, seen_keys, since_at, since_keys) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    user,
                    project,
                    environment,
                    v.seen_at,
                    v.seen_keys,
                    v.since_at,
                    v.since_keys
                ],
            )?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A visit is the user's, in one project and environment; a removed
    /// user's visits go with them.
    #[test]
    fn a_visit_is_per_user_project_and_environment() {
        let m = Meta::in_memory().unwrap();
        let v = BoardVisit {
            seen_at: 10,
            seen_keys: "a,b".into(),
            since_at: None,
            since_keys: None,
        };
        let email = format!("viewer{}example.org", '@');
        let u = m.upsert_user(&email, "viewer", None).unwrap();
        m.set_board_visit(&u.id, "p", "production", &v).unwrap();
        assert_eq!(
            m.board_visit(&u.id, "p", "production").unwrap(),
            Some(v.clone())
        );
        assert_eq!(m.board_visit("u2", "p", "production").unwrap(), None);
        assert_eq!(m.board_visit(&u.id, "p", "staging").unwrap(), None);
        assert!(m.delete_user(&u.id).unwrap());
        assert_eq!(m.board_visit(&u.id, "p", "production").unwrap(), None);
    }
}
