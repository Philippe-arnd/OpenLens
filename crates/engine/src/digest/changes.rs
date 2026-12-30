//! What was changed in the week of a digest, and what is still open now
//! (#1444): the flags somebody changed, from the audit log, and the alerts.

use openlens_meta::Meta;
use serde::Serialize;

use super::Week;
use crate::commands::flags;
use crate::digest_week::clean;

/// The audit entries that change a flag. What Ask applies is written under
/// its own name.
const CHANGES: [&str; 3] = ["flag.save", "flag.delete", "ask.apply"];

/// The most entries the store lists at once.
const LISTED: usize = 1000;

/// A flag changed in the week. The value it had before is kept nowhere.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Rollout {
    /// Its key.
    pub flag: String,
    /// Whether it is on now; none for a past week, or once it is deleted.
    pub enabled: Option<bool>,
    /// Its rollout now, 0 to 100, as `enabled`.
    pub rollout: Option<u8>,
    /// It exists no more.
    pub deleted: bool,
}

impl Rollout {
    /// What it is now, in words.
    #[must_use]
    pub fn words(&self) -> String {
        match (self.enabled, self.rollout) {
            _ if self.deleted => "changed, deleted since".to_owned(),
            (Some(false), _) => "changed, off now".to_owned(),
            (Some(true), Some(n)) => format!("changed, on for {n}% now"),
            _ => "changed".to_owned(),
        }
    }
}

/// An alert that is open now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OpenAlert {
    /// The rule that opened it.
    pub rule: String,
    /// The day it opened (UTC).
    pub since: String,
    /// What was seen. Data from the app, cleaned and shortened.
    pub cause: String,
}

/// The flag that an entry of the audit log changed. Ask writes the change
/// that was applied: `Flag beta: on → on, rollout 10% → 50%`.
fn flag_of(action: &str, detail: &str) -> Option<String> {
    let key = if action == "ask.apply" {
        let said = detail.strip_prefix("Flag ")?;
        let end = said.find([':', ' ']).unwrap_or(said.len());
        said.get(..end)?
    } else {
        detail
    };
    (!key.is_empty()).then(|| key.to_owned())
}

/// The flags changed in `week`, by key.
///
/// # Errors
/// The audit log or the flags cannot be read, or not back to the week.
pub(crate) fn rollouts(meta: &Meta, project: &str, week: &Week) -> Result<Vec<Rollout>, String> {
    let (start, end) = (week.start().timestamp(), week.whole_end().timestamp());
    let log = meta
        .project_audit_of(project, start, &CHANGES)
        .map_err(|e| e.to_string())?;
    if log.len() >= LISTED {
        return Err("too many changes since".to_owned());
    }
    let mut keys: Vec<String> = log
        .iter()
        .filter(|e| e.0 < end)
        .filter_map(|e| flag_of(&e.3, &e.4))
        .collect();
    keys.sort();
    keys.dedup();
    if keys.is_empty() || week.past() {
        let only = |flag| Rollout {
            flag,
            ..Rollout::default()
        };
        return Ok(keys.into_iter().map(only).collect());
    }
    let now = flags::read(meta, project).map_err(|e| e.to_string())?;
    Ok(keys
        .into_iter()
        .map(|flag| {
            let f = now.iter().find(|f| f.key == flag);
            Rollout {
                enabled: f.map(|f| f.enabled),
                rollout: f.map(|f| f.rollout),
                deleted: f.is_none(),
                flag,
            }
        })
        .collect())
}

/// The alerts open now, the latest first.
///
/// # Errors
/// They cannot be read: that is not an app without any.
pub(crate) fn alerts_open(meta: &Meta, project: &str) -> Result<Vec<OpenAlert>, String> {
    let now = chrono::Utc::now().timestamp();
    let all = meta.incidents(project, now).map_err(|e| e.to_string())?;
    let day = |t: i64| {
        chrono::DateTime::from_timestamp(t, 0)
            .map_or_else(String::new, |d| d.date_naive().to_string())
    };
    Ok(all
        .into_iter()
        .filter(|i| i.2.is_none())
        .map(|(rule, since, _, cause, _)| OpenAlert {
            cause: clean(if cause.is_empty() { &rule } else { &cause }),
            since: day(since),
            rule,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_made_through_ask_names_its_flag() {
        for (action, detail, flag) in [
            ("flag.save", "beta", Some("beta")),
            (
                "ask.apply",
                "Flag beta: on → on, rollout 10% → 50%",
                Some("beta"),
            ),
            ("ask.apply", "Flag beta updated.", Some("beta")),
            ("ask.apply", "Goal set.", None),
            // The page that deletes a flag does not write its key.
            ("flag.delete", "", None),
        ] {
            assert_eq!(flag_of(action, detail).as_deref(), flag, "{detail}");
        }
    }

    #[test]
    fn a_log_that_cannot_be_read_is_not_a_week_without_changes() {
        let meta = Meta::in_memory().unwrap();
        let p = meta.ensure_default_project(None).unwrap();
        let week = Week::default();
        assert_eq!(rollouts(&meta, &p.id, &week), Ok(Vec::new()));
        meta.lose_table_for_tests("audit").unwrap();
        assert!(rollouts(&meta, &p.id, &week).is_err());
    }
}
