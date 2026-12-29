//! The stored rows of a project, counted without a query (#447).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use openlens_storage::rollup::unchanged;

use crate::{QueryEngine, QueryError};

/// Per segment file: (size, modified, what it holds). A segment is never
/// edited once written, so a file with the same size and time is the same.
type Facts = HashMap<
    PathBuf,
    (
        u64,
        Option<std::time::SystemTime>,
        Arc<openlens_storage::SegmentFacts>,
    ),
>;
/// [`Facts`] per project: a board replaces only its own project's entry,
/// so projects never evict each other.
pub(crate) type FactsCache = Arc<std::sync::Mutex<HashMap<String, Facts>>>;

/// The stored rows of a project, counted without a query (#447).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawSummary {
    /// Rows in `raw_events`.
    pub rows: usize,
    /// Its distinct environments, sorted.
    pub environments: Vec<String>,
}

/// One reading of the segments of a project.
struct Reading {
    summary: RawSummary,
    /// Whether a listed segment was gone when it was opened.
    lost: bool,
}

impl QueryEngine {
    /// The number of stored rows and the environments seen, as
    /// `SELECT count(*)` and `SELECT DISTINCT environment` over `raw_events`
    /// would answer, without scanning: each segment is read once (its footer
    /// and its `environment` column) and remembered, so a board only reads
    /// the segments written since the last one (#447).
    ///
    /// A segment merged with others since the listing has its rows in a file
    /// that the listing does not know: the segments are then listed and read
    /// once more, while no file is taken away (D-271).
    pub async fn raw_summary(&self, project: &str) -> Result<RawSummary, QueryError> {
        self.counted(project, openlens_storage::segment_files).await
    }

    /// [`QueryEngine::raw_summary`], its first listing made by `list`.
    async fn counted(
        &self,
        project: &str,
        list: impl FnOnce(&Path, &str) -> openlens_storage::Result<Vec<PathBuf>> + Send + 'static,
    ) -> Result<RawSummary, QueryError> {
        let first = self.reading(project, list).await?;
        if !first.lost {
            return Ok(first.summary);
        }
        let _held = unchanged().await;
        // What is gone now is past its retention: no other file has its rows.
        let second = self.reading(project, openlens_storage::segment_files);
        Ok(second.await?.summary)
    }

    /// Read the segments that `list` gives.
    async fn reading(
        &self,
        project: &str,
        list: impl FnOnce(&Path, &str) -> openlens_storage::Result<Vec<PathBuf>> + Send + 'static,
    ) -> Result<Reading, QueryError> {
        let (root, facts, project) = (self.root.clone(), self.facts.clone(), project.to_owned());
        let read = self.facts_read.clone();
        let work = move || -> Result<Reading, QueryError> {
            let storage = |e: &dyn std::fmt::Display| QueryError::Storage(e.to_string());
            let files = list(&root, &project).map_err(|e| storage(&e))?;
            let mut seen = HashMap::new();
            let mut summary = RawSummary::default();
            let mut lost = false;
            let mut envs = std::collections::BTreeSet::new();
            for path in files {
                let Ok(meta) = std::fs::metadata(&path) else {
                    lost = true;
                    continue;
                };
                let stamp = (meta.len(), meta.modified().ok());
                let cached = facts.lock().ok().and_then(|c| {
                    c.get(&project)?
                        .get(&path)
                        .filter(|(l, m, _)| (*l, *m) == stamp)
                        .cloned()
                });
                let f = match cached {
                    Some((_, _, f)) => f,
                    None => match openlens_storage::segment_facts(&path) {
                        Ok(f) => {
                            read.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            Arc::new(f)
                        }
                        Err(_) if !path.exists() => {
                            lost = true;
                            continue;
                        }
                        Err(e) => return Err(storage(&e)),
                    },
                };
                summary.rows += f.rows;
                envs.extend(f.environments.iter().cloned());
                seen.insert(path, (stamp.0, stamp.1, f));
            }
            summary.environments = envs.into_iter().collect();
            // Forget this project's segments that are gone.
            if let Ok(mut c) = facts.lock() {
                c.insert(project, seen);
            }
            Ok(Reading { summary, lost })
        };
        tokio::task::spawn_blocking(work)
            .await
            .map_err(|e| QueryError::Storage(format!("summary task: {e}")))?
    }

    /// Segments read by [`QueryEngine::raw_summary`] since the start: the
    /// others came from its cache.
    pub fn segments_read(&self) -> u64 {
        self.facts_read.load(std::sync::atomic::Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use chrono::{Duration, Utc};
    use openlens_storage::{FlushPolicy, Writer, compact, segment_files};

    use super::*;
    use crate::Limits;

    fn event(n: i64, at: chrono::DateTime<Utc>) -> openlens_event::Event {
        openlens_event::Event {
            uuid: format!("e-{n}"),
            project: "p".into(),
            event: "$pageview".into(),
            distinct_id: "u1".into(),
            session_id: None,
            timestamp: at,
            received_at: at,
            url: None,
            path: None,
            feature: None,
            role: None,
            account: None,
            plan: None,
            environment: "production".into(),
            release: None,
            flags: None,
            properties: "{}".into(),
        }
    }

    /// The files of a day are merged once they are listed: their rows are in
    /// a file that the listing does not have, and count all the same.
    #[tokio::test]
    async fn rows_merged_while_they_are_counted_are_counted() {
        let dir = tempfile::tempdir().unwrap();
        let (mut writer, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
        let now = Utc::now();
        for n in 0..8 {
            writer.append(&[event(n, now - Duration::days(3))]).unwrap();
            writer.flush().unwrap();
        }
        let q = QueryEngine::new(dir.path(), Limits::default());
        let merged_after = move |root: &Path, project: &str| -> openlens_storage::Result<_> {
            let listed = segment_files(root, project)?;
            assert_eq!(listed.len(), 8);
            assert_eq!(compact(root, project, now)?, 1);
            Ok(listed)
        };
        assert_eq!(q.counted("p", merged_after).await.unwrap().rows, 8);
        assert_eq!(q.raw_summary("p").await.unwrap().rows, 8);

        // Files past their retention are in no other one.
        let gone = |root: &Path, project: &str| -> openlens_storage::Result<_> {
            let listed = segment_files(root, project)?;
            std::fs::remove_dir_all(root.join("events/project=p")).unwrap();
            Ok(listed)
        };
        assert_eq!(q.counted("p", gone).await.unwrap().rows, 0);
    }
}
