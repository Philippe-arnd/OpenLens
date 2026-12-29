//! Events handed over by a flush, not yet in Parquet (#293), moved out of lib.rs (#307).

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;

use openlens_event::{Event, names::SERVER_ID};

use crate::{Result, partition_of, sync_dir, wal, write_segments};

/// More logs than this of events that wait are put in one.
pub(crate) const MANY: usize = 100;

/// Events taken by [`Writer::take`], not yet in Parquet.
///
/// [`Writer::take`]: crate::Writer::take
pub struct Pending {
    pub(crate) root: PathBuf,
    /// Those an earlier flush could not write first, then the new ones.
    pub(crate) events: Vec<Event>,
    /// How many come from an earlier flush.
    pub(crate) kept: usize,
    /// The logs of these.
    pub(crate) kept_logs: Logs,
    /// The log of the new ones, if there are any.
    pub(crate) logs: Logs,
}

/// Write-ahead logs, for some events that are not in Parquet yet.
#[derive(Default)]
pub(crate) struct Logs {
    pub(crate) paths: Vec<PathBuf>,
    /// To put in order: they also hold events that are in Parquet, which a
    /// crash would have stored a second time, or they are many.
    pub(crate) untidy: bool,
}

impl Logs {
    /// Hold `left` from now on, and nothing else. On an error, the logs still
    /// hold all of `left`, and the next call tries again.
    fn hold(&mut self, left: &[Event]) -> Result<()> {
        if !left.is_empty() && !self.untidy {
            return Ok(());
        }
        let keep = usize::from(!left.is_empty());
        for path in self.paths.iter().take(keep) {
            wal::rewrite(path, left)?;
        }
        for path in self.paths.iter().skip(keep) {
            wal::delete(path)?;
        }
        if let Some(dir) = self.paths.first().and_then(|path| path.parent()) {
            sync_dir(dir)?;
        }
        self.paths.truncate(keep);
        self.untidy = false;
        Ok(())
    }

    /// Hold what `other` holds too.
    pub(crate) fn add(&mut self, other: Self) {
        self.paths.extend(other.paths);
        self.untidy |= other.untidy || self.paths.len() > MANY;
    }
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
    /// Write the segments, then take what they hold out of the logs. A day
    /// that cannot be written keeps no other one from it (D-293). Returns the
    /// events that are in Parquet now, and the first error: hand the rest
    /// back with [`Writer::restore`] then.
    ///
    /// The logs are put in order here, out of the writer's lock, and only for
    /// the events that are new or written: those that wait for days in a log
    /// of their own cost nothing.
    ///
    /// [`Writer::restore`]: crate::Writer::restore
    pub fn write(&mut self) -> (Written, Result<()>) {
        let (blocked, done) = write_segments(&self.root, &self.events);
        let fresh = self.events.split_off(self.kept);
        let waits = |ev: &Event| !blocked.is_empty() && blocked.contains(&partition_of(ev));
        let part = |events: Vec<Event>, logs: &mut Logs| {
            let (left, written): (Vec<_>, Vec<_>) = events.into_iter().partition(waits);
            logs.untidy |= !written.is_empty();
            let tidy = logs.hold(&left);
            (left, written, tidy)
        };
        let kept = std::mem::take(&mut self.events);
        let (mut left, mut written, tidy_kept) = part(kept, &mut self.kept_logs);
        let (new_left, new_written, tidy) = part(fresh, &mut self.logs);
        self.kept = left.len();
        left.extend(new_left);
        written.extend(new_written);
        self.events = left;
        (Written(written), done.and(tidy_kept).and(tidy))
    }

    /// Whether the logs may still hold an event of `project`: it is not in
    /// Parquet, or a log could not be put in order.
    pub fn may_hold(&self, project: &str) -> bool {
        self.kept_logs.untidy
            || self.logs.untidy
            || self.events.iter().any(|ev| ev.project == project)
    }
}

/// The events that a flush wrote to Parquet.
pub struct Written(Vec<Event>);

impl Written {
    /// How many they are.
    pub fn count(&self) -> usize {
        self.0.len()
    }

    /// The distinct projects these events belong to.
    pub fn projects(&self) -> std::collections::BTreeSet<String> {
        projects_of(&self.0)
    }

    /// The UTC days these events are written to, per project (#516: a
    /// late event invalidates the results kept for its day).
    pub fn days(
        &self,
    ) -> std::collections::BTreeMap<String, std::collections::BTreeSet<chrono::NaiveDate>> {
        days_of(&self.0)
    }

    /// The releases of these events, per project: a key of each in its
    /// environment (#1199: one never seen before has the kept ones read
    /// again).
    pub fn releases(&self) -> std::collections::BTreeMap<String, std::collections::BTreeSet<u64>> {
        releases_of(&self.0)
    }
}
