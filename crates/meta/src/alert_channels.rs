//! Alert channels (#800, D-128): the webhooks and ntfy topics alerts go
//! to, N for the instance and N per project, and the log of what each one
//! answered. An instance channel (`project` empty) serves every project
//! that inherits it; a project's own channels add to the instance's, or
//! replace them when the project says so ([`Meta::alert_inherit`]).
//!
//! Bounded: at most [`MAX_CHANNELS`] channels per scope (the instance, or
//! one project) and the last [`KEEP_DELIVERIES`] delivery attempts per
//! channel; older attempts are dropped as new ones arrive.
//!
//! Upgrade: the single `webhook` and `ntfy` of a project's alert settings
//! (`project:<id>:alerts`) become that project's channels when the store
//! opens, in *replace* mode, so nothing that was delivered before changes
//! ([`migrate`]).

use super::*;

/// The tables, created next to the main schema.
pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS alert_channels (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  project TEXT NOT NULL DEFAULT '',
  kind TEXT NOT NULL,
  target TEXT NOT NULL,
  label TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL,
  config TEXT NOT NULL DEFAULT '{}'
);
CREATE INDEX IF NOT EXISTS alert_channels_project ON alert_channels (project);
CREATE TABLE IF NOT EXISTS alert_deliveries (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  channel INTEGER NOT NULL,
  project TEXT NOT NULL,
  at INTEGER NOT NULL,
  rule TEXT NOT NULL,
  attempt INTEGER NOT NULL,
  status INTEGER,
  error TEXT,
  excerpt TEXT
);
CREATE INDEX IF NOT EXISTS alert_deliveries_channel ON alert_deliveries (channel, id);
";

/// Channels per scope: the instance, or one project.
pub const MAX_CHANNELS: i64 = 10;

/// Delivery attempts kept per channel.
pub const KEEP_DELIVERIES: i64 = 20;

/// What stands for a channel in the log of the emails (#1407): email has no
/// row of its own in the channels, and its log is kept per project.
const EMAIL: i64 = 0;

/// The project setting that turns the instance's channels off for a
/// project (`0`); absent, the project inherits them.
const INHERIT: &str = "alert_inherit";

/// One alert channel, as stored. Its target works as a password: only
/// the engine's masked form of it leaves the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertChannel {
    /// Id.
    pub id: i64,
    /// The project it belongs to; empty for the instance's.
    pub project: String,
    /// `webhook` or `ntfy`.
    pub kind: String,
    /// The webhook URL, or the ntfy topic or topic URL.
    pub target: String,
    /// What it is for, as the person named it.
    pub label: String,
    /// Added (Unix seconds).
    pub created_at: i64,
    /// Its format, headers and key (#800 PR 2), as the engine stores them
    /// (JSON). Holds secrets: it never leaves the server.
    pub config: String,
}

/// A row of the log, its columns in the order of [`AlertDelivery`].
fn delivery(r: &rusqlite::Row<'_>) -> rusqlite::Result<AlertDelivery> {
    Ok(AlertDelivery {
        at: r.get(0)?,
        project: r.get(1)?,
        rule: r.get(2)?,
        attempt: r.get(3)?,
        status: r.get(4)?,
        error: r.get(5)?,
        excerpt: r.get(6)?,
    })
}

/// One delivery attempt on a channel.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AlertDelivery {
    /// When (Unix seconds).
    pub at: i64,
    /// The project the alert was about; empty for an instance test.
    pub project: String,
    /// The alert rule (`down`, `traffic`, `test`…).
    pub rule: String,
    /// The attempt (1 for the first, then the retries).
    pub attempt: i64,
    /// The HTTP status answered, when there was an answer.
    pub status: Option<i64>,
    /// Why it was not delivered.
    pub error: Option<String>,
    /// The start of the answer's body.
    pub excerpt: Option<String>,
}

const COLS: &str = "id, project, kind, target, label, created_at, config";

fn channel_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<AlertChannel> {
    Ok(AlertChannel {
        id: r.get(0)?,
        project: r.get(1)?,
        kind: r.get(2)?,
        target: r.get(3)?,
        label: r.get(4)?,
        created_at: r.get(5)?,
        config: r.get(6)?,
    })
}

/// The text of an audit entry that names a channel, `#id target (format)`,
/// with the target cut after its host; `None` when it already is. Versions
/// before 0.19.1 cut some addresses further on.
fn host_only(detail: &str) -> Option<String> {
    let (id, rest) = detail.split_once(' ')?;
    let (target, format) = rest.split_at(rest.rfind(" (").unwrap_or(rest.len()));
    let host = target.split('/').next().unwrap_or(target);
    let end = host.find(['?', '#', '\\'])?;
    Some(format!("{id} {}{format}", &host[..end]))
}

/// [`host_only`] for the audit entries stored so far.
fn shorten_audit(c: &Connection) -> rusqlite::Result<()> {
    let entries: Vec<(i64, String)> = c
        .prepare("SELECT id, detail FROM audit WHERE action GLOB 'alert_channels.*'")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, detail) in entries {
        if let Some(short) = host_only(&detail) {
            c.execute(
                "UPDATE audit SET detail = ?2 WHERE id = ?1",
                params![id, short],
            )?;
        }
    }
    Ok(())
}

/// Move each project's single webhook and ntfy topic into its channels,
/// in *replace* mode, and drop them from the settings (idempotent: a
/// settings value without them is left alone).
pub(crate) fn migrate(c: &Connection) -> rusqlite::Result<()> {
    shorten_audit(c)?;
    // #800 PR 2: a channel's format, headers and key.
    let has_config: bool = c
        .prepare("SELECT 1 FROM pragma_table_info('alert_channels') WHERE name = 'config'")?
        .exists([])?;
    if !has_config {
        c.execute_batch("ALTER TABLE alert_channels ADD COLUMN config TEXT NOT NULL DEFAULT '{}'")?;
    }
    let rows: Vec<(String, Option<String>, Option<String>)> = c
        .prepare(
            "SELECT key, json_extract(value, '$.webhook'), json_extract(value, '$.ntfy') \
             FROM settings WHERE key LIKE 'project:%:alerts' AND json_valid(value) \
             AND (json_type(value, '$.webhook') IS NOT NULL OR json_type(value, '$.ntfy') IS NOT NULL)",
        )?
        .query_map([], |r| {
            // A non-text value is read as nothing.
            let text = |i: usize| r.get::<_, Option<String>>(i).ok().flatten();
            Ok((r.get(0)?, text(1), text(2)))
        })?
        .collect::<rusqlite::Result<_>>()?;
    if rows.is_empty() {
        return Ok(());
    }
    let now = Utc::now().timestamp();
    let tx = c.unchecked_transaction()?;
    for (key, webhook, ntfy) in rows {
        let Some(project) = key
            .strip_prefix("project:")
            .and_then(|k| k.strip_suffix(":alerts"))
        else {
            continue;
        };
        let mut moved = false;
        for (kind, target) in [("webhook", webhook), ("ntfy", ntfy)] {
            let Some(t) = target
                .map(|t| t.trim().to_owned())
                .filter(|t| !t.is_empty())
            else {
                continue;
            };
            tx.execute(
                "INSERT INTO alert_channels (project, kind, target, label, created_at) \
                 VALUES (?1, ?2, ?3, '', ?4)",
                params![project, kind, t, now],
            )?;
            moved = true;
        }
        if moved {
            tx.execute(
                "INSERT INTO settings (key, value) VALUES (?1, '0') \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [format!("project:{project}:{INHERIT}")],
            )?;
        }
        tx.execute(
            "UPDATE settings SET value = json_remove(value, '$.webhook', '$.ntfy') WHERE key = ?1",
            [&key],
        )?;
    }
    tx.commit()
}

impl Meta {
    /// The channels of one scope (`""`: the instance's), oldest first.
    pub fn alert_channels(&self, project: &str) -> Result<Vec<AlertChannel>> {
        self.read(|c| {
            Ok(c.prepare(&format!(
                "SELECT {COLS} FROM alert_channels WHERE project = ?1 ORDER BY id"
            ))?
            .query_map([project], channel_row)?
            .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Every channel, the instance's first, then by project.
    pub fn all_alert_channels(&self) -> Result<Vec<AlertChannel>> {
        self.read(|c| {
            Ok(c.prepare(&format!(
                "SELECT {COLS} FROM alert_channels ORDER BY project, id"
            ))?
            .query_map([], channel_row)?
            .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// One channel.
    pub fn alert_channel(&self, id: i64) -> Result<Option<AlertChannel>> {
        self.read(|c| {
            Ok(c.query_row(
                &format!("SELECT {COLS} FROM alert_channels WHERE id = ?1"),
                [id],
                channel_row,
            )
            .optional()?)
        })
    }

    /// Add a channel to a scope (already checked): refused once the scope
    /// has [`MAX_CHANNELS`] (`Invalid`). Its id. `c.id` is ignored.
    pub fn add_alert_channel(&self, ch: &AlertChannel) -> Result<i64> {
        let AlertChannel {
            project,
            kind,
            target,
            label,
            created_at: now,
            config,
            ..
        } = ch;
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let n: i64 = tx.query_row(
                "SELECT count(*) FROM alert_channels WHERE project = ?1",
                [project],
                |r| r.get(0),
            )?;
            if n >= MAX_CHANNELS {
                return Err(MetaError::Invalid(
                    "at most 10 alert channels here: remove one first",
                ));
            }
            tx.execute(
                "INSERT INTO alert_channels (project, kind, target, label, created_at, config) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![project, kind, target, label, now, config],
            )?;
            let id = tx.last_insert_rowid();
            tx.commit()?;
            Ok(id)
        })
    }

    /// Change a channel's label, kind, target and config (the engine
    /// merged them with the stored ones). Whether it exists.
    pub fn update_alert_channel(&self, ch: &AlertChannel) -> Result<bool> {
        self.with(|c| {
            let n = c.execute(
                "UPDATE alert_channels SET label = ?2, kind = ?3, target = ?4, config = ?5 \
                 WHERE id = ?1",
                params![ch.id, ch.label, ch.kind, ch.target, ch.config],
            )?;
            Ok(n > 0)
        })
    }

    /// Remove a channel and its log. Whether it existed.
    pub fn delete_alert_channel(&self, id: i64) -> Result<bool> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            tx.execute("DELETE FROM alert_deliveries WHERE channel = ?1", [id])?;
            let n = tx.execute("DELETE FROM alert_channels WHERE id = ?1", [id])?;
            tx.commit()?;
            Ok(n > 0)
        })
    }

    /// Record a delivery attempt on a channel, keeping the last
    /// [`KEEP_DELIVERIES`].
    pub fn record_alert_delivery(&self, channel: i64, d: &AlertDelivery) -> Result<()> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            tx.execute(
                "INSERT INTO alert_deliveries (channel, project, at, rule, attempt, status, error, excerpt) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    channel, d.project, d.at, d.rule, d.attempt, d.status, d.error, d.excerpt
                ],
            )?;
            tx.execute(
                "DELETE FROM alert_deliveries WHERE channel = ?1 AND id <= \
                 (SELECT id FROM alert_deliveries WHERE channel = ?1 ORDER BY id DESC LIMIT 1 OFFSET ?2)",
                params![channel, KEEP_DELIVERIES],
            )?;
            tx.commit()?;
            Ok(())
        })
    }

    /// Log one alert email of a project, keeping its last
    /// [`KEEP_DELIVERIES`]. A project deleted while the email was sent
    /// leaves nothing.
    pub fn record_alert_email(&self, d: &AlertDelivery) -> Result<()> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            tx.execute(
                "INSERT INTO alert_deliveries (channel, project, at, rule, attempt, status, error, excerpt) \
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8 \
                 WHERE EXISTS (SELECT 1 FROM projects WHERE id = ?2)",
                params![
                    EMAIL, d.project, d.at, d.rule, d.attempt, d.status, d.error, d.excerpt
                ],
            )?;
            tx.execute(
                "DELETE FROM alert_deliveries WHERE channel = ?1 AND project = ?2 AND id <= \
                 (SELECT id FROM alert_deliveries WHERE channel = ?1 AND project = ?2 \
                  ORDER BY id DESC LIMIT 1 OFFSET ?3)",
                params![EMAIL, d.project, KEEP_DELIVERIES],
            )?;
            tx.commit()?;
            Ok(())
        })
    }

    /// The kept alert emails of a project, newest first.
    pub fn alert_emails(&self, project: &str) -> Result<Vec<AlertDelivery>> {
        self.read(|c| {
            Ok(c.prepare(
                "SELECT at, project, rule, attempt, status, error, excerpt FROM alert_deliveries \
                 WHERE channel = ?1 AND project = ?2 ORDER BY id DESC LIMIT ?3",
            )?
            .query_map(params![EMAIL, project, KEEP_DELIVERIES], delivery)?
            .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// A channel's kept delivery attempts, newest first.
    pub fn alert_deliveries(&self, channel: i64) -> Result<Vec<AlertDelivery>> {
        self.read(|c| {
            Ok(c.prepare(
                "SELECT at, project, rule, attempt, status, error, excerpt FROM alert_deliveries \
                 WHERE channel = ?1 ORDER BY id DESC LIMIT ?2",
            )?
            .query_map(params![channel, KEEP_DELIVERIES], delivery)?
            .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Does the project inherit the instance's channels? Yes unless it
    /// chose to replace them.
    pub fn alert_inherit(&self, project: &str) -> Result<bool> {
        Ok(self.project_setting(project, INHERIT)?.as_deref() != Some("0"))
    }

    /// Inherit the instance's channels, or replace them with the
    /// project's own.
    pub fn set_alert_inherit(&self, project: &str, inherit: bool) -> Result<()> {
        self.set_project_setting(project, INHERIT, if inherit { "" } else { "0" })
    }
}
