//! The coding agent's status lines on *Setup progress* (#805, D-131):
//! one line of plain text per step of the wiring ("adding identify() to
//! src/auth.ts"). A progress signal, not a log: only the last
//! [`KEEP_NOTES`] per project are kept, and none older than
//! [`KEEP_DAYS`] days. The checks on the text are the engine's
//! (`openlens_engine::commands::setup`); this module stores and trims.

use super::*;

/// The table, created next to the main schema.
pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS setup_notes (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  project TEXT NOT NULL,
  at INTEGER NOT NULL,
  body TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS setup_notes_project ON setup_notes (project, id);
";

/// Notes kept per project.
pub const KEEP_NOTES: i64 = 20;
/// Days a note is kept.
pub const KEEP_DAYS: i64 = 7;

/// One status line: `(at, body)`, `at` in Unix seconds.
pub type SetupNote = (i64, String);

impl Meta {
    /// Add a status line to `project` and drop what is past the limits:
    /// beyond the last [`KEEP_NOTES`], older than [`KEEP_DAYS`].
    pub fn add_setup_note(&self, project: &str, body: &str) -> Result<()> {
        let now = Utc::now().timestamp();
        let oldest = now - KEEP_DAYS * 86_400;
        self.with(|c| {
            c.execute(
                "INSERT INTO setup_notes (project, at, body) VALUES (?1, ?2, ?3)",
                params![project, now, body],
            )?;
            c.execute(
                "DELETE FROM setup_notes WHERE project = ?1 AND (at < ?2 OR id NOT IN \
                 (SELECT id FROM setup_notes WHERE project = ?1 ORDER BY id DESC LIMIT ?3))",
                params![project, oldest, KEEP_NOTES],
            )?;
            // Other projects' expired lines go too.
            c.execute("DELETE FROM setup_notes WHERE at < ?1", [oldest])?;
            Ok(())
        })
    }

    /// A project's status lines of the last [`KEEP_DAYS`] days, oldest
    /// first (at most [`KEEP_NOTES`]).
    pub fn setup_notes(&self, project: &str) -> Result<Vec<SetupNote>> {
        let oldest = Utc::now().timestamp() - KEEP_DAYS * 86_400;
        self.read(|c| {
            let mut st = c.prepare(
                "SELECT at, body FROM (SELECT id, at, body FROM setup_notes \
                 WHERE project = ?1 AND at >= ?2 ORDER BY id DESC LIMIT ?3) ORDER BY id",
            )?;
            let rows = st
                .query_map(params![project, oldest, KEEP_NOTES], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    /// When `project`'s first person was identified (their earliest
    /// `$identify`, microseconds since the Unix epoch), if one was.
    pub fn first_identified(&self, project: &str) -> Result<Option<i64>> {
        self.read(|c| {
            Ok(c.query_row(
                "SELECT min(first_seen) FROM person_ids WHERE project = ?1",
                [project],
                |r| r.get(0),
            )?)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The 21st line drops the oldest; other projects keep theirs.
    #[test]
    fn only_the_last_lines_are_kept() {
        let m = Meta::in_memory().unwrap();
        m.add_setup_note("b", "other").unwrap();
        for i in 0..=KEEP_NOTES {
            m.add_setup_note("a", &format!("step {i}")).unwrap();
        }
        let a = m.setup_notes("a").unwrap();
        assert_eq!(a.len(), usize::try_from(KEEP_NOTES).unwrap());
        assert!(a.first().is_some_and(|(_, b)| b == "step 1"));
        assert!(
            a.last()
                .is_some_and(|(_, b)| b == &format!("step {KEEP_NOTES}"))
        );
        assert_eq!(m.setup_notes("b").unwrap().len(), 1);
    }
}
