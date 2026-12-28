//! Alert rules (#1139, D-201): the rules the owner and their agent write,
//! each with the result of its last check and the history of its changes.
//! A rule is JSON here: its fields, their checks and what they mean are
//! the engine's (`openlens_engine::rules`). This module stores a change
//! together with its line of history, or neither.

use super::*;

/// The tables, created next to the main schema.
pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS alert_rules (
  project TEXT NOT NULL,
  key TEXT NOT NULL,
  json TEXT NOT NULL,
  updated_at INTEGER NOT NULL,
  check_json TEXT,
  PRIMARY KEY (project, key)
);
CREATE TABLE IF NOT EXISTS alert_rule_changes (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  project TEXT NOT NULL,
  key TEXT NOT NULL,
  at INTEGER NOT NULL,
  author TEXT NOT NULL,
  action TEXT NOT NULL,
  reason TEXT NOT NULL,
  before TEXT,
  after TEXT
);
CREATE INDEX IF NOT EXISTS alert_rule_changes_key ON alert_rule_changes (project, key, id);
";

/// The setting that says the alerts of before the rules were stopped and
/// turned into drafts (#1143): when (Unix seconds), or `new` on an instance
/// that never had them.
pub const JUDGED_STOPPED: &str = "judged_alerts_stopped";

/// An instance with no project yet never ran the alerts of before the
/// rules: there is nothing to turn into drafts, now or later.
pub(crate) fn migrate(c: &Connection) -> rusqlite::Result<()> {
    c.execute(
        "INSERT OR IGNORE INTO settings (key, value) \
         SELECT ?1, 'new' WHERE NOT EXISTS (SELECT 1 FROM projects)",
        [JUDGED_STOPPED],
    )?;
    Ok(())
}

/// Changes kept per rule.
pub const KEEP_CHANGES: i64 = 50;
/// Changes kept per project, removed rules included.
pub const KEEP_PROJECT_CHANGES: i64 = 5_000;
/// Days the history of a removed rule is kept.
pub const KEEP_REMOVED_DAYS: i64 = 400;

/// A stored rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertRule {
    /// Its key, unique in the project.
    pub key: String,
    /// The rule, as JSON.
    pub json: String,
    /// When it last changed (Unix seconds).
    pub updated_at: i64,
    /// The result of its last check, as JSON.
    pub check: Option<String>,
}

/// One change of a rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertRuleChange {
    /// Id.
    pub id: i64,
    /// The rule's key.
    pub key: String,
    /// When (Unix seconds).
    pub at: i64,
    /// Who.
    pub author: String,
    /// What was done (`create`, `change`, `pause`, `remove`…).
    pub action: String,
    /// Why.
    pub reason: String,
    /// The rule before, as JSON; none when it did not exist.
    pub before: Option<String>,
    /// The rule after, as JSON; none when it was removed.
    pub after: Option<String>,
}

/// A change to store.
#[derive(Debug, Clone, Copy)]
pub struct NewChange<'a> {
    /// When (Unix seconds).
    pub at: i64,
    /// Who.
    pub author: &'a str,
    /// What is done.
    pub action: &'a str,
    /// Why.
    pub reason: &'a str,
    /// The rule as the caller read it; none when it did not exist.
    pub before: Option<&'a str>,
    /// The rule to store; none removes it.
    pub after: Option<&'a str>,
}

fn change_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<AlertRuleChange> {
    Ok(AlertRuleChange {
        id: r.get(0)?,
        key: r.get(1)?,
        at: r.get(2)?,
        author: r.get(3)?,
        action: r.get(4)?,
        reason: r.get(5)?,
        before: r.get(6)?,
        after: r.get(7)?,
    })
}

impl Meta {
    /// A project's rules, by key.
    pub fn alert_rules(&self, project: &str) -> Result<Vec<AlertRule>> {
        self.read(|c| {
            let mut st = c.prepare(
                "SELECT key, json, updated_at, check_json FROM alert_rules \
                 WHERE project = ?1 ORDER BY key",
            )?;
            let rows = st
                .query_map([project], |r| {
                    Ok(AlertRule {
                        key: r.get(0)?,
                        json: r.get(1)?,
                        updated_at: r.get(2)?,
                        check: r.get(3)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    /// Store a change of the rule `key` and its line of history, both or
    /// neither. `false`, and nothing stored, when the rule is no longer
    /// what `change.before` says: someone else changed it meanwhile.
    pub fn change_alert_rule(
        &self,
        project: &str,
        key: &str,
        change: &NewChange<'_>,
    ) -> Result<bool> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let stored: Option<String> = tx
                .query_row(
                    "SELECT json FROM alert_rules WHERE project = ?1 AND key = ?2",
                    params![project, key],
                    |r| r.get(0),
                )
                .optional()?;
            if stored.as_deref() != change.before {
                return Ok(false);
            }
            match change.after {
                // What the last check of the old rule said is not about
                // the new one.
                Some(json) => tx.execute(
                    "INSERT INTO alert_rules (project, key, json, updated_at) VALUES (?1, ?2, ?3, ?4) \
                     ON CONFLICT (project, key) DO UPDATE SET json = ?3, updated_at = ?4, check_json = NULL",
                    params![project, key, json, change.at],
                )?,
                None => tx.execute(
                    "DELETE FROM alert_rules WHERE project = ?1 AND key = ?2",
                    params![project, key],
                )?,
            };
            tx.execute(
                "INSERT INTO alert_rule_changes (project, key, at, author, action, reason, before, after) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    project,
                    key,
                    change.at,
                    change.author,
                    change.action,
                    change.reason,
                    change.before,
                    change.after
                ],
            )?;
            tx.execute(
                "DELETE FROM alert_rule_changes WHERE project = ?1 AND key = ?2 AND id NOT IN \
                 (SELECT id FROM alert_rule_changes WHERE project = ?1 AND key = ?2 ORDER BY id DESC LIMIT ?3)",
                params![project, key, KEEP_CHANGES],
            )?;
            tx.execute(
                "DELETE FROM alert_rule_changes WHERE project = ?1 AND ((at < ?2 AND key NOT IN \
                 (SELECT key FROM alert_rules WHERE project = ?1)) OR id NOT IN \
                 (SELECT id FROM alert_rule_changes WHERE project = ?1 ORDER BY id DESC LIMIT ?3))",
                params![
                    project,
                    change.at - KEEP_REMOVED_DAYS * 86_400,
                    KEEP_PROJECT_CHANGES
                ],
            )?;
            tx.commit()?;
            Ok(true)
        })
    }

    /// The changes of `key` (of every rule when none), newest first, at
    /// most `limit`.
    pub fn alert_rule_changes(
        &self,
        project: &str,
        key: Option<&str>,
        limit: i64,
    ) -> Result<Vec<AlertRuleChange>> {
        self.read(|c| {
            let mut st = c.prepare(
                "SELECT id, key, at, author, action, reason, before, after FROM alert_rule_changes \
                 WHERE project = ?1 AND (?2 IS NULL OR key = ?2) ORDER BY id DESC LIMIT ?3",
            )?;
            let rows = st
                .query_map(params![project, key, limit], change_row)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    /// The last change of each rule the project has now, by key.
    pub fn alert_rules_last_change(&self, project: &str) -> Result<Vec<AlertRuleChange>> {
        self.read(|c| {
            let mut st = c.prepare(
                "SELECT id, key, at, author, action, reason, before, after FROM alert_rule_changes \
                 WHERE id IN (SELECT max(id) FROM alert_rule_changes WHERE project = ?1 GROUP BY key) \
                 AND key IN (SELECT key FROM alert_rules WHERE project = ?1) ORDER BY key",
            )?;
            let rows = st
                .query_map([project], change_row)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    /// Record what the last check of some rules said: `(key, json)`. A
    /// rule removed meanwhile stays removed.
    pub fn record_rule_checks(&self, project: &str, checks: &[(String, String)]) -> Result<()> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            for (key, json) in checks {
                tx.execute(
                    "UPDATE alert_rules SET check_json = ?3 WHERE project = ?1 AND key = ?2",
                    params![project, key, json],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
    }

    /// The incidents whose rule starts with `prefix`, grouped by rule:
    /// `(rule, last start, open now)`.
    pub fn incidents_by_rule(
        &self,
        project: &str,
        prefix: &str,
    ) -> Result<Vec<(String, i64, bool)>> {
        self.read(|c| {
            let mut st = c.prepare(
                "SELECT rule, max(started_at), max(ended_at IS NULL) FROM incidents \
                 WHERE project = ?1 AND substr(rule, 1, length(?2)) = ?2 GROUP BY rule ORDER BY rule",
            )?;
            let rows = st
                .query_map(params![project, prefix], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    /// Close, without a message, the open incidents of `rule` and those
    /// named under it (`rule:<…>`), and write `why` after their cause.
    /// Returns how many were closed.
    pub fn close_rule_incidents(
        &self,
        project: &str,
        rule: &str,
        at: i64,
        why: &str,
    ) -> Result<usize> {
        self.with(|c| {
            let ids: Vec<i64> = {
                let mut st = c.prepare(
                    "SELECT id FROM incidents WHERE project = ?1 AND ended_at IS NULL \
                     AND (rule = ?2 OR substr(rule, 1, length(?2) + 1) = ?2 || ':')",
                )?;
                st.query_map(params![project, rule], |r| r.get(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?
            };
            let tx = c.unchecked_transaction()?;
            for id in &ids {
                tx.execute(
                    "UPDATE incidents SET ended_at = ?2, cause = cause || ' (' || ?3 || ')' WHERE id = ?1",
                    params![id, at, why],
                )?;
                uptime_history::mark_incident(&tx, *id)?;
            }
            tx.commit()?;
            Ok(ids.len())
        })
    }
}
