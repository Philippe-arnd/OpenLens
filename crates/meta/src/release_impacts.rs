//! The impact of a change, recorded against the commit that ships it
//! (#1089, D-247): the features it touches and the numbers to watch, with
//! their values before the release. The release of that commit then lists
//! them first.
//!
//! One row per (project, environment, commit), written once: the numbers
//! are those from before the release, so a second record of the same
//! commit changes nothing. At most [`KEEP_IMPACTS`] per project, none
//! older than [`KEEP_DAYS`] days, each of [`MAX_BODY`] bytes at most. The
//! body is JSON written by the engine from its own reads, never the
//! caller's text.

use super::*;

/// The table, created next to the main schema.
pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS release_impacts (
  project TEXT NOT NULL,
  environment TEXT NOT NULL,
  sha TEXT NOT NULL,
  at INTEGER NOT NULL,
  body TEXT NOT NULL,
  PRIMARY KEY (project, environment, sha)
);
";

/// Impacts kept per project; past it the oldest go.
pub const KEEP_IMPACTS: i64 = 200;
/// Days an impact is kept: the window of the Releases page.
pub const KEEP_DAYS: i64 = 90;
/// The longest body stored, in bytes.
pub const MAX_BODY: usize = 32 * 1024;

/// The impact recorded for a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseImpact {
    /// The release that ships the commit.
    pub release: String,
    /// The commit.
    pub commit: String,
    /// When it was recorded (Unix seconds).
    pub at: i64,
    /// What was recorded (JSON).
    pub body: String,
}

impl Meta {
    /// Record `body` for `commit`, unless one is kept already, then drop
    /// what is past the limits. Whether it was added.
    pub fn record_release_impact(
        &self,
        project: &str,
        environment: &str,
        commit: &str,
        body: &str,
        now: i64,
    ) -> Result<bool> {
        if environment.is_empty() || commit.is_empty() {
            return Err(MetaError::Invalid("empty environment or commit"));
        }
        if body.len() > MAX_BODY {
            return Err(MetaError::Invalid("impact too large"));
        }
        let oldest = now - KEEP_DAYS * 86_400;
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            // Every project's expired rows go, this commit's too.
            tx.execute("DELETE FROM release_impacts WHERE at < ?1", [oldest])?;
            let added = tx.execute(
                "INSERT OR IGNORE INTO release_impacts (project, environment, sha, at, body) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![project, environment, commit, now, body],
            )?;
            tx.execute(
                "DELETE FROM release_impacts WHERE project = ?1 AND rowid NOT IN \
                 (SELECT rowid FROM release_impacts WHERE project = ?1 \
                  ORDER BY at DESC, rowid DESC LIMIT ?2)",
                params![project, KEEP_IMPACTS],
            )?;
            tx.commit()?;
            Ok(added > 0)
        })
    }

    /// The impact recorded for `commit`: when, and its body.
    pub fn release_impact(
        &self,
        project: &str,
        environment: &str,
        commit: &str,
        now: i64,
    ) -> Result<Option<(i64, String)>> {
        self.read(|c| {
            Ok(c.query_row(
                "SELECT at, body FROM release_impacts WHERE project = ?1 AND environment = ?2 \
                 AND sha = ?3 AND at >= ?4",
                params![project, environment, commit, now - KEEP_DAYS * 86_400],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
        })
    }

    /// The impacts of the releases of `environment`, newest first, at most
    /// one per release: that of the commit its latest deploy names.
    pub fn release_impacts(
        &self,
        project: &str,
        environment: &str,
        now: i64,
    ) -> Result<Vec<ReleaseImpact>> {
        self.read(|c| {
            let mut st = c.prepare(
                "SELECT DISTINCT d.release, i.sha, i.at, i.body FROM release_impacts i \
                 JOIN deploys d ON d.project = i.project AND d.environment = i.environment \
                   AND d.sha = i.sha \
                 WHERE i.project = ?1 AND i.environment = ?2 AND i.at >= ?3 \
                   AND d.release IS NOT NULL AND NOT EXISTS ( \
                     SELECT 1 FROM deploys n WHERE n.project = d.project \
                       AND n.environment = d.environment AND n.release = d.release \
                       AND n.sha IS NOT NULL AND n.sha <> d.sha \
                       AND (n.at > d.at OR (n.at = d.at AND n.rowid > d.rowid))) \
                 ORDER BY i.at DESC, d.release LIMIT ?4",
            )?;
            let rows = st.query_map(
                params![project, environment, now - KEEP_DAYS * 86_400, KEEP_IMPACTS],
                |r| {
                    Ok(ReleaseImpact {
                        release: r.get(0)?,
                        commit: r.get(1)?,
                        at: r.get(2)?,
                        body: r.get(3)?,
                    })
                },
            )?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn deploy(m: &Meta, release: &str, sha: &str, at: i64) {
        let d = deploys::Deploy {
            environment: "production".into(),
            release: Some(release.into()),
            commit: Some(sha.into()),
            status: "succeeded".into(),
            at,
            source: deploys::RELEASE_SOURCE.into(),
        };
        m.record_deploy("p", &d, at).unwrap();
    }

    /// The first record stays: its numbers are from before the release.
    #[test]
    fn a_commit_keeps_its_first_impact_and_shows_on_its_release() {
        let m = Meta::in_memory().unwrap();
        let put = |sha: &str, body: &str| {
            m.record_release_impact("p", "production", sha, body, NOW)
                .unwrap()
        };
        assert!(put("aaaaaaa1", "first"));
        assert!(!put("aaaaaaa1", "second"));
        assert!(
            m.release_impacts("p", "production", NOW)
                .unwrap()
                .is_empty()
        );
        deploy(&m, "v1", "aaaaaaa1", NOW);
        let of = m.release_impacts("p", "production", NOW).unwrap();
        assert_eq!(of.len(), 1);
        assert_eq!(
            (of[0].release.as_str(), of[0].body.as_str()),
            ("v1", "first")
        );
        assert!(m.release_impacts("p", "staging", NOW).unwrap().is_empty());
        assert!(
            m.release_impacts("q", "production", NOW)
                .unwrap()
                .is_empty()
        );
        // The release now ships another commit: the old impact is not its.
        deploy(&m, "v1", "bbbbbbb2", NOW + 1);
        assert!(
            m.release_impacts("p", "production", NOW)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn impacts_are_bounded_in_size_number_and_age() {
        let m = Meta::in_memory().unwrap();
        let big = "x".repeat(MAX_BODY + 1);
        assert!(
            m.record_release_impact("p", "production", "aaaaaaa1", &big, NOW)
                .is_err()
        );
        for i in 0..=KEEP_IMPACTS {
            m.record_release_impact("p", "production", &format!("{i:07x}"), "b", NOW + i)
                .unwrap();
        }
        let has = |sha: &str, now: i64| {
            m.release_impact("p", "production", sha, now)
                .unwrap()
                .is_some()
        };
        let last = format!("{KEEP_IMPACTS:07x}");
        assert!(!has("0000000", NOW), "the oldest went");
        assert!(has(&last, NOW));
        let later = NOW + (KEEP_DAYS + 1) * 86_400;
        assert!(!has(&last, later), "past its age");
    }
}
