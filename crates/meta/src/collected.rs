//! What a project collected, apart from what its team set up (#1412): the
//! first can be erased and the project kept. Every table with a `project`
//! column is in one of the two lists.

use super::*;

/// What came from the app and its users, and what was computed from it.
pub(crate) const COLLECTED: &[&str] = &[
    "persons",
    "person_aliases",
    "person_ids",
    "person_id_seq",
    "role_history",
    "plan_history",
    "subscriptions",
    // A file that was imported can be imported again.
    "imports",
    "replay_comments",
    "uptime_checks",
    "uptime_days",
    "incidents",
    "alert_deliveries",
    "job_runs",
    // Read from the events: the builds and the releases that sent some.
    "release_builds",
    "release_maps",
    "release_impacts",
    // What each member of the team saw last on the board.
    "board_visits",
];

/// What the team, its agents and its deploys wrote, and the people who asked
/// to be forgotten: they stay forgotten.
pub(crate) const SET_UP: &[&str] = &[
    "forgotten",
    "audit",
    "feature_maps",
    "flags",
    "surveys",
    "share_links",
    "notes",
    "alert_channels",
    "alert_rules",
    "alert_rule_changes",
    "standing_orders",
    "standing_order_runs",
    "findings",
    "finding_versions",
    "decisions",
    "predictions",
    "announcements",
    "announcement_updates",
    "maintenance_windows",
    "status_pages",
    "setup_notes",
    "jobs",
    "deploy_hooks",
    "deploys",
    "release_attribution",
    "release_attribution_features",
    "release_reads",
    "release_read_commits",
    "release_read_prs",
    "release_read_files",
    "release_writes",
    "release_write_comments",
];

/// The project settings that hold what was collected, by name.
const COLLECTED_SETTINGS: &[&str] = &[
    // Since when people are measured anonymously, the last release seen, and
    // the last event that the rules heard.
    "anonymous_users_since",
    "release_seen",
    "alert_rules_pass",
    // The last values of the goals, and the alerts that wait to be sent.
    "goals_snapshot",
    "alert_queue",
    // Made from what users wrote.
    "feedback_themes",
];

/// The same, by the start of their names: the conversations with Ask, and
/// the contents that were set aside because they could not be read.
const COLLECTED_PREFIXES: &[&str] = &["ask:", "set_aside:"];

impl Meta {
    /// Erase what the project `id` collected, all or nothing, and keep the
    /// project and what its team set up. It can be done again. (The files are
    /// the caller's to remove.)
    pub fn erase_collected(&self, id: &str) -> Result<()> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            for table in COLLECTED {
                tx.execute(&format!("DELETE FROM {table} WHERE project = ?1"), [id])?;
            }
            // What the last check of a rule counted.
            tx.execute(
                "UPDATE alert_rules SET check_json = NULL WHERE project = ?1",
                [id],
            )?;
            for name in COLLECTED_SETTINGS {
                let key = format!("project:{id}:{name}");
                tx.execute("DELETE FROM settings WHERE key = ?1", [key])?;
            }
            for prefix in COLLECTED_PREFIXES {
                tx.execute(
                    "DELETE FROM settings WHERE substr(key, 1, length(?1)) = ?1",
                    [format!("project:{id}:{prefix}")],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tables with a `project` column.
    fn tables(m: &Meta) -> Result<Vec<String>> {
        m.read(|c| {
            let mut st = c.prepare(
                "SELECT m.name FROM sqlite_master m JOIN pragma_table_info(m.name) i \
                 WHERE m.type = 'table' AND i.name = 'project' ORDER BY m.name",
            )?;
            let all = st
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<String>>>()?;
            Ok(all)
        })
    }

    #[test]
    fn every_table_of_a_project_is_collected_or_set_up() {
        let m = Meta::in_memory().unwrap();
        let mut listed: Vec<&str> = COLLECTED.iter().chain(SET_UP).copied().collect();
        listed.sort_unstable();
        // One missing here: say in which list it goes. In both: choose one.
        assert_eq!(tables(&m).unwrap(), listed);
    }

    #[test]
    fn only_what_this_project_collected_goes() {
        let m = Meta::in_memory().unwrap();
        for name in ["Shop", "Blog"] {
            let p = m.create_project(name, None).unwrap();
            let now = Utc::now();
            m.identify(&p.id, "ana", Some("member"), None, None, now)
                .unwrap();
            m.mark_forgotten(&p.id, "bo", FOR_EVER).unwrap();
            m.audit("owner", Some(&p.id), "goal.set", "").unwrap();
            m.add_note(&p.id, "2026-12-01", "owner", "owner", "Launch")
                .unwrap();
            for key in ["goals", "goals_snapshot", "ask:1f", "ask_model"] {
                m.set_project_setting(&p.id, key, "[]").unwrap();
            }
        }
        let count = |table: &str, id: &str| {
            m.read(|c| {
                let sql = format!("SELECT count(*) FROM {table} WHERE project = ?1");
                Ok(c.query_row(&sql, [id], |r| r.get::<_, i64>(0))?)
            })
            .unwrap()
        };
        let all = tables(&m).unwrap();
        let before: Vec<i64> = all.iter().map(|t| count(t, "blog")).collect();
        for _ in 0..2 {
            m.erase_collected("shop").unwrap();
        }
        for table in COLLECTED {
            assert_eq!(count(table, "shop"), 0, "{table}");
        }
        for kept in ["forgotten", "audit", "notes"] {
            assert_eq!(count(kept, "shop"), 1, "{kept}");
        }
        assert_eq!(count("persons", "blog"), 1);
        let after: Vec<i64> = all.iter().map(|t| count(t, "blog")).collect();
        assert_eq!(before, after, "the other project keeps everything");
        for (key, kept) in [
            ("goals", true),
            ("ask_model", true),
            ("goals_snapshot", false),
            ("ask:1f", false),
        ] {
            let there = |id: &str| m.project_setting(id, key).unwrap().is_some();
            assert_eq!((there("shop"), there("blog")), (kept, true), "{key}");
        }
        assert!(m.project("shop").unwrap().is_some());
    }
}
