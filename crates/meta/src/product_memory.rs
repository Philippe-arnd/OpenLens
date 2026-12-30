//! Product memory (#1092, D-235): what people decided on the next actions,
//! line after line, and what was predicted of a change before it shipped.
//! A line is never changed: a second dismissal adds one, and so does an
//! undo. Only a person's prediction leaves, with the approval that it came
//! with (D-382). What the lines
//! mean and their checks are the engine's
//! (`openlens_engine::commands::learnings`). No one is named here: the
//! audit log says who decided.

use super::*;

/// The tables, created next to the main schema.
pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS decisions (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  project TEXT NOT NULL,
  at INTEGER NOT NULL,
  fp TEXT NOT NULL,
  kind TEXT NOT NULL,
  subject TEXT NOT NULL,
  feature TEXT,
  title TEXT NOT NULL,
  decision TEXT NOT NULL,
  reason TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS decisions_project ON decisions (project, id);
CREATE TABLE IF NOT EXISTS predictions (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  project TEXT NOT NULL,
  fp TEXT NOT NULL,
  author TEXT NOT NULL,
  attempt INTEGER NOT NULL,
  at INTEGER NOT NULL,
  direction TEXT NOT NULL,
  size REAL,
  confidence REAL NOT NULL,
  UNIQUE (project, fp, author, attempt)
);
";

/// Decisions kept per project; the oldest go first.
pub const KEEP_DECISIONS: i64 = 5_000;
/// Predictions kept per project; the oldest go first.
pub const KEEP_PREDICTIONS: i64 = 5_000;

/// One decision on a finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionRow {
    /// When (Unix seconds).
    pub at: i64,
    /// The finding's fingerprint, as its action and its ticket have it.
    pub fp: String,
    /// The finding's kind.
    pub kind: String,
    /// The finding within its kind.
    pub subject: String,
    /// The feature it was about then.
    pub feature: Option<String>,
    /// Its title then.
    pub title: String,
    /// What was decided.
    pub decision: String,
    /// Why, in the words of whoever decided; may be empty.
    pub reason: String,
}

/// One prediction on a change.
#[derive(Debug, Clone, PartialEq)]
pub struct PredictionRow {
    /// The finding's fingerprint, as its action and its ticket have it.
    pub fp: String,
    /// `agent` or `person`.
    pub author: String,
    /// How many predictions this author made on it before.
    pub attempt: i64,
    /// When (Unix seconds).
    pub at: i64,
    /// What is expected.
    pub direction: String,
    /// By how much, in the metric's own unit.
    pub size: Option<f64>,
    /// How sure, 0 to 1.
    pub confidence: f64,
}

impl Meta {
    /// Add a decision to the project's journal.
    pub fn add_decision(&self, project: &str, d: &DecisionRow) -> Result<()> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            tx.execute(
                "INSERT INTO decisions (project, at, fp, kind, subject, feature, title, decision, reason) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    project, d.at, d.fp, d.kind, d.subject, d.feature, d.title, d.decision, d.reason
                ],
            )?;
            tx.execute(
                "DELETE FROM decisions WHERE project = ?1 AND id NOT IN \
                 (SELECT id FROM decisions WHERE project = ?1 ORDER BY id DESC LIMIT ?2)",
                params![project, KEEP_DECISIONS],
            )?;
            tx.commit()?;
            Ok(())
        })
    }

    /// The project's decisions, newest first.
    pub fn decisions(&self, project: &str) -> Result<Vec<DecisionRow>> {
        self.read(|c| {
            let mut st = c.prepare(
                "SELECT at, fp, kind, subject, feature, title, decision, reason FROM decisions \
                 WHERE project = ?1 ORDER BY at DESC, id DESC",
            )?;
            let rows = st
                .query_map([project], |r| {
                    Ok(DecisionRow {
                        at: r.get(0)?,
                        fp: r.get(1)?,
                        kind: r.get(2)?,
                        subject: r.get(3)?,
                        feature: r.get(4)?,
                        title: r.get(5)?,
                        decision: r.get(6)?,
                        reason: r.get(7)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    /// Store a prediction; `false`, and nothing stored, when this author
    /// already made this attempt's.
    pub fn add_prediction(&self, project: &str, p: &PredictionRow) -> Result<bool> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let n = tx.execute(
                "INSERT OR IGNORE INTO predictions (project, fp, author, attempt, at, direction, size, confidence) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    project,
                    p.fp,
                    p.author,
                    p.attempt,
                    p.at,
                    p.direction,
                    p.size,
                    p.confidence
                ],
            )?;
            tx.execute(
                "DELETE FROM predictions WHERE project = ?1 AND id NOT IN \
                 (SELECT id FROM predictions WHERE project = ?1 ORDER BY id DESC LIMIT ?2)",
                params![project, KEEP_PREDICTIONS],
            )?;
            tx.commit()?;
            Ok(n == 1)
        })
    }

    /// Remove what `author` predicted on `fp` at `since` (Unix seconds) or
    /// later.
    pub fn remove_predictions(
        &self,
        project: &str,
        fp: &str,
        author: &str,
        since: i64,
    ) -> Result<()> {
        self.with(|c| {
            c.execute(
                "DELETE FROM predictions WHERE project = ?1 AND fp = ?2 AND author = ?3 AND at >= ?4",
                params![project, fp, author, since],
            )?;
            Ok(())
        })
    }

    /// The project's predictions, oldest first.
    pub fn predictions(&self, project: &str) -> Result<Vec<PredictionRow>> {
        self.read(|c| {
            let mut st = c.prepare(
                "SELECT fp, author, attempt, at, direction, size, confidence FROM predictions \
                 WHERE project = ?1 ORDER BY id",
            )?;
            let rows = st
                .query_map([project], |r| {
                    Ok(PredictionRow {
                        fp: r.get(0)?,
                        author: r.get(1)?,
                        attempt: r.get(2)?,
                        at: r.get(3)?,
                        direction: r.get(4)?,
                        size: r.get(5)?,
                        confidence: r.get(6)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }
}
