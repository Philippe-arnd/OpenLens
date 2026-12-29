//! Events handed over by a flush, not yet in Parquet (#293), moved out of lib.rs (#307).

use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;

use openlens_event::{Event, names::SERVER_ID};

use crate::{Result, sync_dir, write_segments};

/// Events taken by [`Writer::take`], not yet in Parquet.
#[derive(Clone)]
pub struct Pending {
    pub(crate) root: PathBuf,
    pub(crate) events: Vec<Event>,
    pub(crate) old_wals: Vec<PathBuf>,
}

pub(crate) fn projects_of(events: &[Event]) -> std::collections::BTreeSet<String> {
    events.iter().map(|e| e.project.clone()).collect()
}

/// The UTC days (`date=` partitions) the events land on, per project.
pub(crate) fn days_of(
    events: &[Event],
) -> std::collections::BTreeMap<String, std::collections::BTreeSet<chrono::NaiveDate>> {
    let mut by: std::collections::BTreeMap<&str, std::collections::BTreeSet<chrono::NaiveDate>> =
        std::collections::BTreeMap::new();
    for e in events {
        by.entry(e.project.as_str())
            .or_default()
            .insert(e.timestamp.date_naive());
    }
    by.into_iter().map(|(p, d)| (p.to_owned(), d)).collect()
}

/// The releases of the events that count in those of a project: they carry
/// one, and a person sent them. Per project, a key of each, made of its
/// project, its environment and its name: names come from outside, and can
/// be long.
pub(crate) fn releases_of(
    events: &[Event],
) -> std::collections::BTreeMap<String, std::collections::BTreeSet<u64>> {
    let mut by: std::collections::BTreeMap<&str, std::collections::BTreeSet<u64>> =
        std::collections::BTreeMap::new();
    for e in events.iter().filter(|e| e.distinct_id != SERVER_ID) {
        if let Some(release) = e.release.as_deref().filter(|r| !r.is_empty()) {
            let mut key = DefaultHasher::new();
            (&e.project, &e.environment, release).hash(&mut key);
            by.entry(e.project.as_str())
                .or_default()
                .insert(key.finish());
        }
    }
    by.into_iter().map(|(p, r)| (p.to_owned(), r)).collect()
}

impl Pending {
    /// The distinct projects these events belong to.
    pub fn projects(&self) -> std::collections::BTreeSet<String> {
        projects_of(&self.events)
    }

    /// The UTC days these events are written to, per project (#516: a
    /// late event invalidates the results kept for its day).
    pub fn days(
        &self,
    ) -> std::collections::BTreeMap<String, std::collections::BTreeSet<chrono::NaiveDate>> {
        days_of(&self.events)
    }

    /// The releases of these events, per project: a key of each in its
    /// environment (#1199: one never seen before has the kept ones read
    /// again).
    pub fn releases(&self) -> std::collections::BTreeMap<String, std::collections::BTreeSet<u64>> {
        releases_of(&self.events)
    }

    /// Write the segments, then remove the WAL that covered them. Returns
    /// the number of events written. On error the WAL stays: hand the
    /// events back with [`Writer::restore`].
    pub fn write(&self) -> Result<usize> {
        write_segments(&self.root, &self.events)?;
        // Segments are durable: the WAL that covered them can go.
        for wal in &self.old_wals {
            match fs::remove_file(wal) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        sync_dir(&self.root.join("wal"))?;
        Ok(self.events.len())
    }
}
