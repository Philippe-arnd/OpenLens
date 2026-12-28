//! Findings (#1144, D-209): the conclusions the owner and their agent
//! recorded, each version kept. What a finding says is JSON here: its
//! fields, their checks and its vocabulary are the engine's
//! (`openlens_engine::findings`). A version is never changed or replaced.

use super::*;

/// The tables, created next to the main schema.
pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS findings (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  project TEXT NOT NULL,
  kind TEXT NOT NULL,
  subject TEXT NOT NULL,
  environment TEXT NOT NULL,
  closed_at INTEGER,
  closed_by TEXT,
  closed_why TEXT
);
CREATE INDEX IF NOT EXISTS findings_project ON findings (project, closed_at, id);
CREATE TABLE IF NOT EXISTS finding_versions (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  project TEXT NOT NULL,
  finding INTEGER NOT NULL,
  at INTEGER NOT NULL,
  author TEXT NOT NULL,
  json TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS finding_versions_finding ON finding_versions (project, finding, id);
";

/// Open findings a project holds at most.
pub const MAX_OPEN: i64 = 300;
/// Closed findings kept per project; the oldest closed go first.
pub const KEEP_CLOSED: i64 = 2_000;
/// Versions one finding holds at most.
pub const MAX_VERSIONS: i64 = 50;

/// One version of a finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindingVersion {
    /// When it was written (Unix seconds).
    pub at: i64,
    /// Who wrote it.
    pub author: String,
    /// What it says, as JSON.
    pub json: String,
}

/// A stored finding with its latest version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredFinding {
    /// Id.
    pub id: i64,
    /// What kind of thing it is about.
    pub kind: String,
    /// Which one.
    pub subject: String,
    /// The environment it is about.
    pub environment: String,
    /// When it was closed (Unix seconds), by whom and why.
    pub closed: Option<(i64, String, String)>,
    /// Its latest version.
    pub latest: FindingVersion,
    /// How many versions it has.
    pub versions: i64,
}

/// What a finding is about.
#[derive(Debug, Clone, Copy)]
pub struct FindingSubject<'a> {
    /// What kind of thing.
    pub kind: &'a str,
    /// Which one.
    pub subject: &'a str,
    /// The environment.
    pub environment: &'a str,
    /// Only one open finding for this subject.
    pub alone: bool,
}

/// What recording a finding did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recorded {
    /// Stored, with its id.
    New(i64),
    /// Not stored: this finding is already open for the subject.
    AlreadyOpen(i64),
    /// Not stored: the project holds [`MAX_OPEN`] open findings.
    Full,
}

/// What revising a finding did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Revised {
    /// Its new version is stored.
    Done,
    /// No such finding in the project.
    Unknown,
    /// Not stored: the finding is closed.
    Closed,
    /// Not stored: it holds [`MAX_VERSIONS`] versions.
    Full,
}

const COLUMNS: &str = "SELECT f.id, f.kind, f.subject, f.environment, f.closed_at, f.closed_by, \
     f.closed_why, v.at, v.author, v.json, \
     (SELECT count(*) FROM finding_versions n WHERE n.project = f.project AND n.finding = f.id) \
     FROM findings f JOIN finding_versions v ON v.id = \
     (SELECT max(m.id) FROM finding_versions m WHERE m.project = f.project AND m.finding = f.id)";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<StoredFinding> {
    let closed_at: Option<i64> = r.get(4)?;
    let closed_by: Option<String> = r.get(5)?;
    let closed_why: Option<String> = r.get(6)?;
    Ok(StoredFinding {
        id: r.get(0)?,
        kind: r.get(1)?,
        subject: r.get(2)?,
        environment: r.get(3)?,
        closed: closed_at.map(|at| {
            (
                at,
                closed_by.unwrap_or_default(),
                closed_why.unwrap_or_default(),
            )
        }),
        latest: FindingVersion {
            at: r.get(7)?,
            author: r.get(8)?,
            json: r.get(9)?,
        },
        versions: r.get(10)?,
    })
}

impl Meta {
    /// Store a new finding and its first version, both or neither.
    pub fn record_finding(
        &self,
        project: &str,
        about: FindingSubject<'_>,
        v: &FindingVersion,
    ) -> Result<Recorded> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            if about.alone {
                let open: Option<i64> = tx
                    .query_row(
                        "SELECT id FROM findings WHERE project = ?1 AND closed_at IS NULL \
                         AND kind = ?2 AND subject = ?3 AND environment = ?4",
                        params![project, about.kind, about.subject, about.environment],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(id) = open {
                    return Ok(Recorded::AlreadyOpen(id));
                }
            }
            let open: i64 = tx.query_row(
                "SELECT count(*) FROM findings WHERE project = ?1 AND closed_at IS NULL",
                [project],
                |r| r.get(0),
            )?;
            if open >= MAX_OPEN {
                return Ok(Recorded::Full);
            }
            tx.execute(
                "INSERT INTO findings (project, kind, subject, environment) VALUES (?1, ?2, ?3, ?4)",
                params![project, about.kind, about.subject, about.environment],
            )?;
            let id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO finding_versions (project, finding, at, author, json) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![project, id, v.at, v.author, v.json],
            )?;
            tx.commit()?;
            Ok(Recorded::New(id))
        })
    }

    /// Add a version to the open finding `id`; the earlier ones stay.
    pub fn revise_finding(&self, project: &str, id: i64, v: &FindingVersion) -> Result<Revised> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let found: Option<(bool, i64)> = tx
                .query_row(
                    "SELECT closed_at IS NOT NULL, (SELECT count(*) FROM finding_versions \
                     WHERE project = ?1 AND finding = ?2) FROM findings \
                     WHERE project = ?1 AND id = ?2",
                    params![project, id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            match found {
                None => return Ok(Revised::Unknown),
                Some((true, _)) => return Ok(Revised::Closed),
                Some((false, n)) if n >= MAX_VERSIONS => return Ok(Revised::Full),
                Some(_) => {}
            }
            tx.execute(
                "INSERT INTO finding_versions (project, finding, at, author, json) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![project, id, v.at, v.author, v.json],
            )?;
            tx.commit()?;
            Ok(Revised::Done)
        })
    }

    /// Close the open finding `id`; `false` when there is none. Past
    /// [`KEEP_CLOSED`], the oldest closed findings are dropped.
    pub fn close_finding(
        &self,
        project: &str,
        id: i64,
        at: i64,
        by: &str,
        why: &str,
    ) -> Result<bool> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let n = tx.execute(
                "UPDATE findings SET closed_at = ?3, closed_by = ?4, closed_why = ?5 \
                 WHERE project = ?1 AND id = ?2 AND closed_at IS NULL",
                params![project, id, at, by, why],
            )?;
            tx.execute(
                "DELETE FROM findings WHERE project = ?1 AND closed_at IS NOT NULL AND id NOT IN \
                 (SELECT id FROM findings WHERE project = ?1 AND closed_at IS NOT NULL \
                  ORDER BY closed_at DESC, id DESC LIMIT ?2)",
                params![project, KEEP_CLOSED],
            )?;
            tx.execute(
                "DELETE FROM finding_versions WHERE project = ?1 AND finding NOT IN \
                 (SELECT id FROM findings WHERE project = ?1)",
                [project],
            )?;
            tx.commit()?;
            Ok(n > 0)
        })
    }

    /// A project's findings with their latest version, the latest written
    /// first, at most `limit`; the open ones only unless `closed`.
    pub fn findings(&self, project: &str, closed: bool, limit: i64) -> Result<Vec<StoredFinding>> {
        self.read(|c| {
            let mut st = c.prepare(&format!(
                "{COLUMNS} WHERE f.project = ?1 AND (?2 OR f.closed_at IS NULL) \
                 ORDER BY v.id DESC LIMIT ?3"
            ))?;
            let rows = st
                .query_map(params![project, closed, limit], row)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    /// The finding `id` of a project, open or closed.
    pub fn finding(&self, project: &str, id: i64) -> Result<Option<StoredFinding>> {
        self.read(|c| {
            Ok(c.query_row(
                &format!("{COLUMNS} WHERE f.project = ?1 AND f.id = ?2"),
                params![project, id],
                row,
            )
            .optional()?)
        })
    }

    /// Every version of the finding `id`, oldest first.
    pub fn finding_versions(&self, project: &str, id: i64) -> Result<Vec<FindingVersion>> {
        self.read(|c| {
            let mut st = c.prepare(
                "SELECT at, author, json FROM finding_versions \
                 WHERE project = ?1 AND finding = ?2 ORDER BY id",
            )?;
            let rows = st
                .query_map(params![project, id], |r| {
                    Ok(FindingVersion {
                        at: r.get(0)?,
                        author: r.get(1)?,
                        json: r.get(2)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(json: &str) -> FindingVersion {
        FindingVersion {
            at: 1,
            author: "agent".into(),
            json: json.into(),
        }
    }

    fn release(name: &str) -> FindingSubject<'_> {
        FindingSubject {
            kind: "release",
            subject: name,
            environment: "production",
            alone: true,
        }
    }

    #[test]
    fn a_revision_keeps_the_earlier_versions_and_a_closed_finding_takes_none() {
        let m = Meta::in_memory().unwrap();
        let Recorded::New(id) = m.record_finding("a", release("1.0"), &v("one")).unwrap() else {
            panic!("not stored");
        };
        assert_eq!(
            m.record_finding("a", release("1.0"), &v("again")).unwrap(),
            Recorded::AlreadyOpen(id),
            "one open finding per release"
        );
        assert_eq!(m.revise_finding("a", id, &v("two")).unwrap(), Revised::Done);
        assert_eq!(
            m.revise_finding("b", id, &v("x")).unwrap(),
            Revised::Unknown,
            "another project's finding is unknown"
        );
        let said: Vec<String> = m
            .finding_versions("a", id)
            .unwrap()
            .into_iter()
            .map(|v| v.json)
            .collect();
        assert_eq!(said, ["one", "two"]);
        let open = m.findings("a", false, 10).unwrap();
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].latest.json, "two");
        assert!(!m.close_finding("b", id, 2, "me", "done").unwrap());
        assert!(m.close_finding("a", id, 2, "me", "done").unwrap());
        assert_eq!(
            m.revise_finding("a", id, &v("late")).unwrap(),
            Revised::Closed
        );
        assert!(m.findings("a", false, 10).unwrap().is_empty());
        assert!(m.finding("a", id).unwrap().unwrap().closed.is_some());
        assert_eq!(m.finding_versions("a", id).unwrap().len(), 2);
    }
}
