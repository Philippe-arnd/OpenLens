//! Standing orders (#1090, D-234): what a person allowed OpenLens to do
//! alone on its own objects, and each time it did. The condition, the
//! reaction and the limits are the engine's
//! (`openlens_engine::commands::orders`). This module makes a run
//! claimable once: whatever the pass does after, the same incident never
//! runs an order twice and an order never runs more often than allowed.

use super::*;

/// The tables, created next to the main schema.
pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS standing_orders (
  project TEXT NOT NULL,
  id TEXT NOT NULL,
  rule TEXT NOT NULL,
  rule_seen TEXT NOT NULL,
  reaction TEXT NOT NULL,
  target TEXT NOT NULL,
  note TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  ends_at INTEGER NOT NULL,
  max_runs INTEGER NOT NULL,
  closed_at INTEGER,
  closed_why TEXT,
  PRIMARY KEY (project, id)
);
CREATE TABLE IF NOT EXISTS standing_order_runs (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  project TEXT NOT NULL,
  order_id TEXT NOT NULL,
  incident_at INTEGER NOT NULL,
  at INTEGER NOT NULL,
  cause TEXT NOT NULL,
  done INTEGER NOT NULL DEFAULT 0,
  after_hash TEXT,
  undone_at INTEGER,
  UNIQUE (project, order_id, incident_at)
);
";

/// Closed or ended orders kept per project, with their runs.
pub const KEEP_CLOSED: i64 = 100;

/// A stored order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandingOrder {
    /// Its id.
    pub id: String,
    /// The key of the alert rule that is its condition.
    pub rule: String,
    /// A fingerprint of that rule as the person saw it.
    pub rule_seen: String,
    /// What it does.
    pub reaction: String,
    /// On what: a flag's or a survey's key; empty when there is only one.
    pub target: String,
    /// Why, in the words of whoever wrote it.
    pub note: String,
    /// When it was switched on (Unix seconds).
    pub created_at: i64,
    /// When it ends (Unix seconds).
    pub ends_at: i64,
    /// The most times it may run.
    pub max_runs: i64,
    /// When it was closed before its end (Unix seconds).
    pub closed_at: Option<i64>,
    /// Why it was closed.
    pub closed_why: Option<String>,
}

/// One run of an order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandingOrderRun {
    /// Its id.
    pub id: i64,
    /// The order.
    pub order: String,
    /// When (Unix seconds).
    pub at: i64,
    /// What the rule measured, in words.
    pub cause: String,
    /// The change was made.
    pub done: bool,
    /// A fingerprint of the object right after the change.
    pub after_hash: Option<String>,
    /// When a person undid it (Unix seconds).
    pub undone_at: Option<i64>,
}

impl Meta {
    /// Switch an order on, unless `max_open` already run at its start;
    /// `false`, and nothing stored, then.
    pub fn add_standing_order(
        &self,
        project: &str,
        o: &StandingOrder,
        max_open: i64,
    ) -> Result<bool> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let open: i64 = tx.query_row(
                "SELECT count(*) FROM standing_orders o WHERE project = ?1 AND closed_at IS NULL \
                 AND ends_at > ?2 AND max_runs > (SELECT count(*) FROM standing_order_runs r \
                 WHERE r.project = o.project AND r.order_id = o.id)",
                params![project, o.created_at],
                |r| r.get(0),
            )?;
            if open >= max_open {
                return Ok(false);
            }
            tx.execute(
                "INSERT INTO standing_orders (project, id, rule, rule_seen, reaction, target, note, \
                 created_at, ends_at, max_runs) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    project,
                    o.id,
                    o.rule,
                    o.rule_seen,
                    o.reaction,
                    o.target,
                    o.note,
                    o.created_at,
                    o.ends_at,
                    o.max_runs
                ],
            )?;
            tx.execute(
                "DELETE FROM standing_orders WHERE project = ?1 AND (closed_at IS NOT NULL OR ends_at <= ?2) \
                 AND id NOT IN (SELECT id FROM standing_orders WHERE project = ?1 \
                 AND (closed_at IS NOT NULL OR ends_at <= ?2) ORDER BY created_at DESC, id LIMIT ?3)",
                params![project, o.created_at, KEEP_CLOSED],
            )?;
            tx.execute(
                "DELETE FROM standing_order_runs WHERE project = ?1 AND order_id NOT IN \
                 (SELECT id FROM standing_orders WHERE project = ?1)",
                params![project],
            )?;
            tx.commit()?;
            Ok(true)
        })
    }

    /// A project's orders, newest first, closed ones included.
    pub fn standing_orders(&self, project: &str) -> Result<Vec<StandingOrder>> {
        self.read(|c| {
            let mut st = c.prepare(
                "SELECT id, rule, rule_seen, reaction, target, note, created_at, ends_at, max_runs, \
                 closed_at, closed_why FROM standing_orders WHERE project = ?1 \
                 ORDER BY created_at DESC, id",
            )?;
            let rows = st
                .query_map([project], |r| {
                    Ok(StandingOrder {
                        id: r.get(0)?,
                        rule: r.get(1)?,
                        rule_seen: r.get(2)?,
                        reaction: r.get(3)?,
                        target: r.get(4)?,
                        note: r.get(5)?,
                        created_at: r.get(6)?,
                        ends_at: r.get(7)?,
                        max_runs: r.get(8)?,
                        closed_at: r.get(9)?,
                        closed_why: r.get(10)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    /// The runs of a project's orders, newest first.
    pub fn standing_order_runs(&self, project: &str) -> Result<Vec<StandingOrderRun>> {
        self.read(|c| {
            let mut st = c.prepare(
                "SELECT id, order_id, at, cause, done, after_hash, undone_at FROM standing_order_runs \
                 WHERE project = ?1 ORDER BY id DESC",
            )?;
            let rows = st
                .query_map([project], |r| {
                    Ok(StandingOrderRun {
                        id: r.get(0)?,
                        order: r.get(1)?,
                        at: r.get(2)?,
                        cause: r.get(3)?,
                        done: r.get(4)?,
                        after_hash: r.get(5)?,
                        undone_at: r.get(6)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    /// Close an order before its end; `false` when it was closed already
    /// or is unknown.
    pub fn close_standing_order(
        &self,
        project: &str,
        id: &str,
        at: i64,
        why: &str,
    ) -> Result<bool> {
        self.with(|c| {
            Ok(c.execute(
                "UPDATE standing_orders SET closed_at = ?3, closed_why = ?4 \
                 WHERE project = ?1 AND id = ?2 AND closed_at IS NULL",
                params![project, id, at, why],
            )? == 1)
        })
    }

    /// Claim the run of the order `id` for the incident that started at
    /// `incident_at`. In one transaction: the order is open, has not
    /// ended, has a run left and has not run for this incident. None, and
    /// nothing stored, otherwise.
    pub fn claim_standing_order(
        &self,
        project: &str,
        id: &str,
        incident_at: i64,
        at: i64,
        cause: &str,
    ) -> Result<Option<i64>> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let n = tx.execute(
                "INSERT OR IGNORE INTO standing_order_runs (project, order_id, incident_at, at, cause) \
                 SELECT project, id, ?3, ?4, ?5 FROM standing_orders WHERE project = ?1 AND id = ?2 \
                 AND closed_at IS NULL AND ends_at > ?4 AND max_runs > \
                 (SELECT count(*) FROM standing_order_runs WHERE project = ?1 AND order_id = ?2)",
                params![project, id, incident_at, at, cause],
            )?;
            let run = (n == 1).then(|| tx.last_insert_rowid());
            tx.commit()?;
            Ok(run)
        })
    }

    /// The run `run` made its change; `after_hash` is the object after it,
    /// empty when it could not be read.
    pub fn standing_order_done(&self, project: &str, run: i64, after_hash: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE standing_order_runs SET done = 1, after_hash = ?3 WHERE project = ?1 AND id = ?2",
                params![project, run, after_hash],
            )?;
            Ok(())
        })
    }

    /// A person undid the run `run`; `false` when it was undone already.
    pub fn standing_order_undone(&self, project: &str, run: i64, at: i64) -> Result<bool> {
        self.with(|c| {
            Ok(c.execute(
                "UPDATE standing_order_runs SET undone_at = ?3 \
                 WHERE project = ?1 AND id = ?2 AND undone_at IS NULL",
                params![project, run, at],
            )? == 1)
        })
    }
}
