//! Projects, their settings, and the people seen in them. Moved out of lib.rs as is (#307).

use super::*;

/// The setting behind [`Meta::anonymous_users_since`].
const ANONYMOUS_USERS: &str = "anonymous_users_since";

/// The column behind [`Meta::first_payment`] (#1356), in milliseconds since
/// the Unix epoch. When it is added, it takes the first payment among the
/// subscriptions already recorded, so their table comes first. One by event
/// comes with the next board.
pub(crate) fn migrate_first_payment(c: &Connection) -> rusqlite::Result<()> {
    let has: bool = c
        .prepare("SELECT 1 FROM pragma_table_info('projects') WHERE name = 'first_payment_at'")?
        .exists([])?;
    if has {
        return Ok(());
    }
    c.execute_batch("ALTER TABLE projects ADD COLUMN first_payment_at INTEGER")?;
    let [active, late] = subscriptions::PAYING;
    c.execute(
        "UPDATE projects SET first_payment_at =
           (SELECT min(s.at) FROM subscriptions s
            WHERE s.project = projects.id AND s.environment = ?1 AND s.amount > 0
              AND s.status IN (?2, ?3))",
        params![subscriptions::PRODUCTION, active, late],
    )?;
    Ok(())
}

/// Keep `at` (milliseconds) as the first payment of `project`, unless an
/// earlier one is known.
pub(crate) fn set_first_payment(c: &Connection, project: &str, at: i64) -> rusqlite::Result<bool> {
    let n = c.execute(
        "UPDATE projects SET first_payment_at = ?2
         WHERE id = ?1 AND (first_payment_at IS NULL OR first_payment_at > ?2)",
        params![project, at],
    )?;
    Ok(n > 0)
}

impl Meta {
    /// When the first payment of a project was seen in production: a
    /// subscription that pays, or a success event with an amount (#1356).
    /// `None` when there was none, or no such project.
    ///
    /// # Errors
    /// When the store fails.
    pub fn first_payment(&self, id: &str) -> Result<Option<DateTime<Utc>>> {
        let at = self.read(|c| {
            let sql = "SELECT first_payment_at FROM projects WHERE id = ?1";
            Ok(c.query_row(sql, [id], |r| r.get::<_, Option<i64>>(0))
                .optional()?
                .flatten())
        })?;
        Ok(at.and_then(DateTime::from_timestamp_millis))
    }

    /// A payment of the project was seen at `at` (milliseconds): kept when it
    /// is the earliest known. True when that changed the date. It writes
    /// nothing otherwise: every board asks.
    ///
    /// # Errors
    /// When the store fails.
    pub fn saw_payment(&self, id: &str, at: i64) -> Result<bool> {
        if self
            .first_payment(id)?
            .is_some_and(|f| f.timestamp_millis() <= at)
        {
            return Ok(false);
        }
        self.with(|c| Ok(set_first_payment(c, id, at)?))
    }

    /// Create a project. A fresh capture key is generated unless `key` is given.
    pub fn create_project(&self, name: &str, key: Option<&str>) -> Result<Project> {
        let id = slug(name);
        if id.is_empty() {
            return Err(MetaError::Invalid("project name needs a letter or digit"));
        }
        let api_key = key.map_or_else(|| format!("pk_{}", token(24)), str::to_owned);
        self.with(|c| {
            c.execute(
                "INSERT INTO projects (id, name, api_key, created_at) VALUES (?1, ?2, ?3, ?4)",
                params![id, name, api_key, Utc::now().to_rfc3339()],
            )?;
            Ok(Project {
                id,
                name: name.to_owned(),
                api_key,
            })
        })
    }

    /// All projects, oldest first.
    pub fn projects(&self) -> Result<Vec<Project>> {
        self.read(|c| {
            let mut st = c.prepare("SELECT id, name, api_key FROM projects ORDER BY created_at")?;
            let rows = st.query_map([], |r| {
                Ok(Project {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    api_key: r.get(2)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// When the project was created; `None` when there is none of this id.
    pub fn project_created(&self, id: &str) -> Result<Option<DateTime<Utc>>> {
        let at = self.read(|c| {
            let sql = "SELECT created_at FROM projects WHERE id = ?1";
            Ok(c.query_row(sql, [id], |r| r.get::<_, String>(0))
                .optional()?)
        })?;
        // Always written in this format: another one says nothing.
        Ok(at.map(|at| at.parse().unwrap_or(DateTime::UNIX_EPOCH)))
    }

    /// The project with this capture key.
    pub fn project_by_key(&self, key: &str) -> Result<Option<Project>> {
        self.read(|c| {
            Ok(c.query_row(
                "SELECT id, name, api_key FROM projects WHERE api_key = ?1",
                [key],
                |r| {
                    Ok(Project {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        api_key: r.get(2)?,
                    })
                },
            )
            .optional()?)
        })
    }

    /// Store a time zone on a project (an IANA name, checked by the
    /// caller), as releases before D-137 (#858) did. Nothing reads it any
    /// more and no handler writes it: tests use it to model a database
    /// from before. Returns false when the project does not exist.
    pub fn set_project_timezone(&self, id: &str, timezone: &str) -> Result<bool> {
        if timezone.is_empty()
            || timezone.len() > 64
            || !timezone
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/_+-".contains(&b))
        {
            return Err(MetaError::Invalid(
                "time zone must be an IANA name like Europe/Paris",
            ));
        }
        self.with(|c| {
            Ok(c.execute(
                "UPDATE projects SET timezone = ?2 WHERE id = ?1",
                params![id, timezone],
            )? > 0)
        })
    }

    /// Rename a project (its id, and so its storage, stays). False when it
    /// does not exist.
    pub fn rename_project(&self, id: &str, name: &str) -> Result<bool> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 {
            return Err(MetaError::Invalid("project name must be 1-80 characters"));
        }
        self.with(|c| {
            Ok(c.execute(
                "UPDATE projects SET name = ?2 WHERE id = ?1",
                params![id, name],
            )? > 0)
        })
    }

    /// Give a project a new capture key; the old one stops working at once.
    /// Returns the new key, or None when the project does not exist.
    pub fn rotate_project_key(&self, id: &str) -> Result<Option<String>> {
        let key = format!("pk_{}", token(24));
        self.with(|c| {
            Ok((c.execute(
                "UPDATE projects SET api_key = ?2 WHERE id = ?1",
                params![id, key],
            )? > 0)
                .then_some(key))
        })
    }

    /// A per-project setting (`app_url`, `icon`, …), stored as
    /// `project:<id>:<name>` so older releases ignore it.
    pub fn project_setting(&self, id: &str, name: &str) -> Result<Option<String>> {
        self.setting(&format!("project:{id}:{name}"))
    }

    /// Set a per-project setting; an empty value removes it.
    pub fn set_project_setting(&self, id: &str, name: &str, value: &str) -> Result<()> {
        let key = format!("project:{id}:{name}");
        if value.is_empty() {
            return self.with(|c| {
                c.execute("DELETE FROM settings WHERE key = ?1", [key])?;
                Ok(())
            });
        }
        self.set_setting(&key, value)
    }

    /// Read a per-project setting, change it and store it, with no other
    /// write in between. `edit` gets the value now and gives the one to
    /// store, with what the caller wants back; its error stores nothing.
    /// `edit` runs under the writer lock: it must not call the store.
    pub fn edit_project_setting<T, E>(
        &self,
        id: &str,
        name: &str,
        edit: impl FnOnce(Option<String>) -> std::result::Result<(String, T), E>,
    ) -> Result<std::result::Result<T, E>> {
        let key = format!("project:{id}:{name}");
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let now: Option<String> = tx
                .query_row("SELECT value FROM settings WHERE key = ?1", [&key], |r| {
                    r.get(0)
                })
                .optional()?;
            let (value, out) = match edit(now) {
                Ok(x) => x,
                Err(e) => return Ok(Err(e)),
            };
            tx.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )?;
            tx.commit()?;
            Ok(Ok(out))
        })
    }

    /// The settings of the project `id` whose name starts with `prefix`, by
    /// name: the rest of the name, and the value.
    pub fn project_settings(&self, id: &str, prefix: &str) -> Result<Vec<(String, String)>> {
        let start = format!("project:{id}:{prefix}");
        self.read(|c| {
            let mut st = c.prepare(
                "SELECT substr(key, length(?1) + 1), value FROM settings \
                 WHERE substr(key, 1, length(?1)) = ?1 ORDER BY key",
            )?;
            let rows = st
                .query_map([&start], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    /// Give the setting `name` of the project `id` the name `to`, while it
    /// holds `value`. `false`, and nothing changed, when it no longer does.
    pub fn rename_project_setting(
        &self,
        id: &str,
        name: &str,
        value: &str,
        to: &str,
    ) -> Result<bool> {
        let key = |name: &str| format!("project:{id}:{name}");
        self.with(|c| {
            let n = c.execute(
                "UPDATE settings SET key = ?1 WHERE key = ?2 AND value = ?3",
                params![key(to), key(name), value],
            )?;
            Ok(n > 0)
        })
    }

    /// Delete the settings of the project `id` whose name starts with
    /// `prefix` and whose value `gone` picks. Returns how many. `gone` runs
    /// under the writer lock: it must not call the store.
    pub fn delete_project_settings(
        &self,
        id: &str,
        prefix: &str,
        gone: impl Fn(&str) -> bool,
    ) -> Result<usize> {
        let start = format!("project:{id}:{prefix}");
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let all: Vec<(String, String)> = tx
                .prepare("SELECT key, value FROM settings WHERE substr(key, 1, length(?1)) = ?1")?
                .query_map([&start], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let mut n = 0;
            for (key, _) in all.iter().filter(|(_, value)| gone(value)) {
                n += tx.execute("DELETE FROM settings WHERE key = ?1", [key])?;
            }
            tx.commit()?;
            Ok(n)
        })
    }

    /// Since when the server receives events of people who are signed in and
    /// measured anonymously (#1233, D-295), in Unix seconds; none for a
    /// project that never did. Their ids start with `cku_` and last a day.
    /// This is what says that a project uses the anonymous mode: a number of
    /// people over several days is then the average of its days, and its
    /// visitors no longer stand for users.
    pub fn anonymous_users_since(&self, project: &str) -> Result<Option<i64>> {
        let since = self.project_setting(project, ANONYMOUS_USERS)?;
        Ok(since.and_then(|at| at.parse().ok()))
    }

    /// Note that such an event came at `at`. The earliest time is kept: true
    /// when it is this one.
    pub fn note_anonymous_user(&self, project: &str, at: i64) -> Result<bool> {
        let noted = self.edit_project_setting(project, ANONYMOUS_USERS, |since| {
            match since.and_then(|s| s.parse::<i64>().ok()) {
                Some(since) if since <= at => Err(()),
                _ => Ok((at.to_string(), ())),
            }
        })?;
        Ok(noted.is_ok())
    }

    /// Take that note back: no such event is left (D-323). Only while it
    /// still says `since`, so an older one that came meanwhile stays. True
    /// when it is gone.
    pub fn forget_anonymous_users(&self, project: &str, since: i64) -> Result<bool> {
        let key = format!("project:{project}:{ANONYMOUS_USERS}");
        self.with(|c| {
            let gone = c.execute(
                "DELETE FROM settings WHERE key = ?1 AND value = ?2",
                params![key, since.to_string()],
            )?;
            Ok(gone > 0)
        })
    }

    /// The project with this id.
    pub fn project(&self, id: &str) -> Result<Option<Project>> {
        Ok(self.projects()?.into_iter().find(|p| p.id == id))
    }

    /// Take `table` away, so that every read of it fails (tests).
    #[doc(hidden)]
    pub fn lose_table_for_tests(&self, table: &str) -> Result<()> {
        self.with(|c| Ok(c.execute_batch(&format!("ALTER TABLE {table} RENAME TO lost_{table}"))?))
    }

    /// Give back a table that [`Self::lose_table_for_tests`] took (tests).
    #[doc(hidden)]
    pub fn find_table_for_tests(&self, table: &str) -> Result<()> {
        self.with(|c| Ok(c.execute_batch(&format!("ALTER TABLE lost_{table} RENAME TO {table}"))?))
    }

    /// Ensure at least one project exists; returns the first one.
    pub fn ensure_default_project(&self, key: Option<&str>) -> Result<Project> {
        match self.projects()?.into_iter().next() {
            Some(p) => Ok(p),
            None => self.create_project("default", key),
        }
    }

    /// Delete a project's metadata: the project, its key, people and role
    /// history, feature maps, imports, flags and surveys, and its place in
    /// the lists of the users and API tokens limited to it: a later project
    /// of the same name is another one. Returns false when it did not
    /// exist. (Its event, replay and source-map files are the caller's to
    /// remove.)
    pub fn delete_project(&self, id: &str) -> Result<bool> {
        let gone = self.with(|c| {
            let tx = c.unchecked_transaction()?;
            for table in [
                "persons",
                "person_aliases",
                "person_ids",
                "person_id_seq",
                "role_history",
                "plan_history",
                "feature_maps",
                "imports",
                "flags",
                "surveys",
                "replay_comments",
                "uptime_checks",
                "incidents",
                "uptime_days",
                "forgotten",
                "share_links",
                "notes",
                "release_builds",
                "release_maps",
                "release_attribution",
                "release_attribution_features",
                "release_impacts",
                "release_writes",
                "release_write_comments",
                "release_reads",
                "release_read_commits",
                "release_read_prs",
                "release_read_files",
                "deploy_hooks",
                "deploys",
                "maintenance_windows",
                "announcements",
                "announcement_updates",
                "status_pages",
                "jobs",
                "job_runs",
                "alert_channels",
                "alert_deliveries",
                "alert_rules",
                "alert_rule_changes",
                "standing_orders",
                "standing_order_runs",
                "findings",
                "finding_versions",
                "decisions",
                "predictions",
                "setup_notes",
                "board_visits",
                "subscriptions",
            ] {
                tx.execute(&format!("DELETE FROM {table} WHERE project = ?1"), [id])?;
            }
            tx.execute(
                "DELETE FROM settings WHERE substr(key, 1, length(?1)) = ?1",
                [format!("project:{id}:")],
            )?;
            let n = tx.execute("DELETE FROM projects WHERE id = ?1", [id])?;
            if n > 0 {
                drop_from_lists(&tx, id)?;
            }
            tx.commit()?;
            Ok(n > 0)
        })?;
        self.forgotten_changed(id);
        Ok(gone)
    }

    /// Record an identify: upsert the person and, when the role changed,
    /// append to the role history (D-009).
    pub fn identify(
        &self,
        project: &str,
        distinct_id: &str,
        role: Option<&str>,
        account: Option<&str>,
        plan: Option<&str>,
        at: DateTime<Utc>,
    ) -> Result<()> {
        self.identify_all(
            project,
            &[Seen {
                distinct_id,
                role,
                account,
                plan,
                at,
                signed_up: None,
            }],
        )
    }

    /// Record several identifies in one write transaction (an import's
    /// people), not one write each (#510).
    pub fn identify_all(&self, project: &str, seen: &[Seen<'_>]) -> Result<()> {
        if seen.is_empty() {
            return Ok(());
        }
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            for s in seen {
                identify_in(&tx, project, s)?;
            }
            tx.commit()?;
            Ok(())
        })
    }

    /// A person by id.
    pub fn person(&self, project: &str, distinct_id: &str) -> Result<Option<Person>> {
        self.read(|c| {
            Ok(c.query_row(
                "SELECT distinct_id, role, account, plan, first_seen, last_seen, signed_up FROM persons
                 WHERE project = ?1 AND distinct_id = ?2",
                params![project, distinct_id],
                |r| {
                    Ok(Person {
                        distinct_id: r.get(0)?,
                        role: r.get(1)?,
                        account: r.get(2)?,
                        plan: r.get(3)?,
                        first_seen: r.get(4)?,
                        last_seen: r.get(5)?,
                        signed_up: r
                            .get::<_, Option<i64>>(6)?
                            .and_then(DateTime::<Utc>::from_timestamp_micros)
                            .map(|t| t.to_rfc3339()),
                    })
                },
            )
            .optional()?)
        })
    }

    /// Known users per account and plan (#719): `(account, plan, users)`,
    /// people with no account and the team's own (`internal`) left out.
    pub fn account_plans(&self, project: &str) -> Result<Vec<(String, Option<String>, i64)>> {
        self.read(|c| {
            let mut st = c.prepare(
                "SELECT p.account, p.plan, count(*) FROM persons p
                 LEFT JOIN person_ids i ON i.project = p.project AND i.person = p.distinct_id
                 WHERE p.project = ?1 AND p.account IS NOT NULL AND p.account <> ''
                   AND coalesce(i.internal, 0) = 0
                 GROUP BY p.account, p.plan",
            )?;
            let rows = st.query_map(params![project], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// The ids of the people of `accounts`, the last ones seen first, `most`
    /// at most.
    pub fn people_of_accounts(
        &self,
        project: &str,
        accounts: &std::collections::HashSet<&str>,
        most: usize,
    ) -> Result<Vec<String>> {
        self.read(|c| {
            let mut st = c.prepare(
                "SELECT distinct_id, account FROM persons
                 WHERE project = ?1 AND account IS NOT NULL ORDER BY last_seen DESC, distinct_id",
            )?;
            let mut rows = st.query(params![project])?;
            let mut out = Vec::new();
            while out.len() < most {
                let Some(r) = rows.next()? else { break };
                let account: String = r.get(1)?;
                if accounts.contains(account.as_str()) {
                    out.push(r.get(0)?);
                }
            }
            Ok(out)
        })
    }

    /// Role history of a person, oldest first: `(role, since)`.
    pub fn role_history(&self, project: &str, distinct_id: &str) -> Result<Vec<(String, String)>> {
        self.read(|c| {
            let mut st = c.prepare(
                "SELECT role, since FROM role_history WHERE project = ?1 AND distinct_id = ?2 ORDER BY since",
            )?;
            let rows = st.query_map(params![project, distinct_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Plan history of a person, oldest first: `(raw plan, since)` (#712,
    /// D-113). See [`plan_at`] for the plan at a given time.
    pub fn plan_history(&self, project: &str, distinct_id: &str) -> Result<Vec<(String, String)>> {
        self.read(|c| {
            let mut st = c.prepare(
                "SELECT plan, since FROM plan_history WHERE project = ?1 AND distinct_id = ?2 ORDER BY since",
            )?;
            let rows = st.query_map(params![project, distinct_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }
}

/// Take project `id` out of the lists of the users and API tokens limited
/// to some projects. One left with no project keeps an empty list, which
/// reaches nothing (no list at all means every project).
fn drop_from_lists(c: &Connection, id: &str) -> Result<()> {
    for table in ["users", "api_tokens"] {
        let mut st = c.prepare(&format!(
            "SELECT id, projects FROM {table} WHERE projects IS NOT NULL"
        ))?;
        let rows = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
        for (row, list) in rows {
            let mut ids = access::split_projects(&list);
            let before = ids.len();
            ids.retain(|p| p != id);
            if ids.len() < before {
                c.execute(
                    &format!("UPDATE {table} SET projects = ?2 WHERE id = ?1"),
                    params![row, ids.join(",")],
                )?;
            }
        }
    }
    Ok(())
}

/// The raw plan a person had at `at`, from their [`Meta::plan_history`]
/// (oldest first): the last change at or before `at`; none before the
/// first one ("plan at event time", D-113).
#[must_use]
pub fn plan_at(history: &[(String, String)], at: DateTime<Utc>) -> Option<&str> {
    history
        .iter()
        .rev()
        .find(|(_, since)| {
            DateTime::parse_from_rfc3339(since).is_ok_and(|s| s.with_timezone(&Utc) <= at)
        })
        .map(|(plan, _)| plan.as_str())
}

/// One identify to record (D-009): the person, their traits, and when.
#[derive(Debug, Clone, Copy)]
pub struct Seen<'a> {
    /// The person's id.
    pub distinct_id: &'a str,
    /// Their role, if sent.
    pub role: Option<&'a str>,
    /// Their account, if sent.
    pub account: Option<&'a str>,
    /// Their plan, if sent.
    pub plan: Option<&'a str>,
    /// When.
    pub at: DateTime<Utc>,
    /// The account's creation date, when the app sent a valid one
    /// (`created_at`, #707, D-111): the earliest one is kept.
    pub signed_up: Option<DateTime<Utc>>,
}

/// Whether a sent trait differs from the stored one: nothing sent is no
/// change; a first value is one.
fn trait_changed(previous: Option<&Option<String>>, new: Option<&str>) -> bool {
    match (previous, new) {
        (_, None) => false,
        (Some(Some(old)), Some(new)) => old != new,
        _ => true,
    }
}

/// Upsert the person of `s` and, when the role or the plan changed, append
/// to the role history (D-009) or the plan history (#712, D-113); inside
/// the caller's transaction. True when the person's signup date changed
/// (an earlier `created_at`, #707), which the query layer reads.
///
/// An `s` older than the last identify (an import, a late batch) only fills
/// the traits that were not known, and moves `first_seen` back.
pub(crate) fn identify_in(c: &Connection, project: &str, s: &Seen<'_>) -> Result<bool> {
    /// Role, plan, signup date and last identify, as stored.
    type Stored = (Option<String>, Option<String>, Option<i64>, String);
    let at = s.at.to_rfc3339();
    let stored: Option<Stored> = c
        .prepare_cached(
            "SELECT role, plan, signed_up, last_seen FROM persons
             WHERE project = ?1 AND distinct_id = ?2",
        )?
        .query_row(params![project, s.distinct_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .optional()?;
    let last = stored
        .as_ref()
        .and_then(|p| DateTime::parse_from_rfc3339(&p.3).ok())
        // A date in the future (a wrong clock) holds nothing back.
        .filter(|t| *t <= Utc::now());
    let newer = last.is_none_or(|t| s.at >= t);
    let signed_up = s.signed_up.map(|t| t.timestamp_micros());
    // The earliest creation date wins (an import and the SDK may disagree).
    let earlier = match (stored.as_ref().and_then(|p| p.2), signed_up) {
        (Some(old), Some(new)) => new < old,
        (None, Some(_)) => true,
        _ => false,
    };
    let changed = |known: Option<&Option<String>>, new: Option<&str>| {
        trait_changed(known, new) && (newer || known.is_none_or(Option::is_none))
    };
    let role_changed = changed(stored.as_ref().map(|p| &p.0), s.role);
    let plan_changed = changed(stored.as_ref().map(|p| &p.1), s.plan);
    c.prepare_cached(
        "INSERT INTO persons (project, distinct_id, role, account, plan, first_seen, last_seen, signed_up)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7)
         ON CONFLICT (project, distinct_id) DO UPDATE SET
           role = CASE WHEN ?8 THEN COALESCE(excluded.role, role) ELSE COALESCE(role, excluded.role) END,
           account = CASE WHEN ?8 THEN COALESCE(excluded.account, account) ELSE COALESCE(account, excluded.account) END,
           plan = CASE WHEN ?8 THEN COALESCE(excluded.plan, plan) ELSE COALESCE(plan, excluded.plan) END,
           first_seen = min(first_seen, excluded.first_seen),
           last_seen = CASE WHEN ?8 THEN excluded.last_seen ELSE last_seen END,
           signed_up = CASE WHEN excluded.signed_up IS NULL THEN signed_up
             WHEN signed_up IS NULL THEN excluded.signed_up
             ELSE min(signed_up, excluded.signed_up) END",
    )?
    .execute(params![
        project,
        s.distinct_id,
        s.role,
        s.account,
        s.plan,
        at,
        signed_up,
        newer
    ])?;
    if let (true, Some(r)) = (role_changed, s.role) {
        c.prepare_cached(
            "INSERT INTO role_history (project, distinct_id, role, since) VALUES (?1, ?2, ?3, ?4)",
        )?
        .execute(params![project, s.distinct_id, r, at])?;
    }
    if let (true, Some(p)) = (plan_changed, s.plan) {
        c.prepare_cached(
            "INSERT INTO plan_history (project, distinct_id, plan, since) VALUES (?1, ?2, ?3, ?4)",
        )?
        .execute(params![project, s.distinct_id, p, at])?;
    }
    Ok(earlier)
}
