//! The write-ahead log: one JSON line per event, on disk before the event is
//! acknowledged, and deleted once Parquet holds it. Moved out of lib.rs
//! (#307).
//!
//! A log that the disk refused to write or to sync is not trusted again
//! (D-293): the writer goes on with a new one that holds the same events.

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use openlens_event::Event;

use crate::{Result, StorageError, sync_dir};

/// A sync of the log at least this long is said in the server's log: every
/// capture under way waits for it.
const SLOW_SYNC: Duration = Duration::from_millis(500);

/// Group commit for the WAL (#333). Appends write under the writer's lock
/// and return a ticket; [`Durable::wait`] then makes the ticket durable
/// *outside* the lock. One `fsync` covers every write made before it
/// started: the first waiter syncs, the ones arriving meanwhile wait for
/// the next sync, which covers them all. A lone request syncs at once.
pub struct Durable {
    state: Mutex<SyncState>,
    done: Condvar,
}

struct SyncState {
    /// The WAL being appended to (a second handle on the same file).
    file: Arc<File>,
    /// Writes made so far (ticket numbers).
    written: u64,
    /// Every ticket up to this one is on disk.
    synced: u64,
    /// A sync is running.
    syncing: bool,
    /// The file is not trusted any more: the writer must start another one.
    lost: bool,
    /// `fsync` calls made, for `/metrics`.
    syncs: u64,
}

impl Durable {
    pub(crate) fn new(file: &File) -> Result<Self> {
        Ok(Self {
            state: Mutex::new(SyncState {
                file: Arc::new(file.try_clone()?),
                written: 0,
                synced: 0,
                syncing: false,
                lost: false,
                syncs: 0,
            }),
            done: Condvar::new(),
        })
    }

    fn lock(&self) -> Result<MutexGuard<'_, SyncState>> {
        self.state
            .lock()
            .map_err(|_| StorageError::Io(std::io::Error::other("WAL sync state poisoned")))
    }

    /// Return once every write up to `ticket` is on disk.
    pub fn wait(&self, ticket: u64) -> Result<()> {
        let mut s = self.lock()?;
        loop {
            if s.synced >= ticket {
                return Ok(());
            }
            if s.lost {
                // Not synced again: Linux tells an error once per open file,
                // so the next sync would answer that all is well.
                let why = "the write-ahead log could not be synced";
                return Err(StorageError::Io(std::io::Error::other(why)));
            }
            if !s.syncing {
                break;
            }
            s = self
                .done
                .wait(s)
                .map_err(|_| StorageError::Io(std::io::Error::other("WAL sync state poisoned")))?;
        }
        s.syncing = true;
        s.syncs += 1;
        let (file, target) = (s.file.clone(), s.written);
        drop(s);
        let started = Instant::now();
        let synced = file.sync_data();
        let took = started.elapsed();
        if took >= SLOW_SYNC {
            let ms = u64::try_from(took.as_millis()).unwrap_or(u64::MAX);
            tracing::warn!(ms, "event log: the disk was slow to sync, captures waited");
        }
        let mut s = self.lock()?;
        s.syncing = false;
        if synced.is_ok() {
            s.synced = s.synced.max(target);
        } else {
            s.lost = true;
        }
        drop(s);
        self.done.notify_all();
        Ok(synced?)
    }

    /// How many `fsync` calls the WAL took since the start.
    pub fn syncs(&self) -> u64 {
        self.lock().map_or(0, |s| s.syncs)
    }

    /// The ticket of the last write.
    pub(crate) fn last(&self) -> Result<u64> {
        Ok(self.lock()?.written)
    }

    /// One more write was made: its ticket.
    pub(crate) fn wrote(&self) -> Result<u64> {
        let mut s = self.lock()?;
        s.written += 1;
        Ok(s.written)
    }

    /// Whether the log must be replaced before anything else is written.
    pub(crate) fn is_lost(&self) -> Result<bool> {
        Ok(self.lock()?.lost)
    }

    /// The log cannot be written to any more.
    pub(crate) fn lose(&self) -> Result<()> {
        self.lock()?.lost = true;
        self.done.notify_all();
        Ok(())
    }

    /// Go on with the log `file`. Every write so far is on disk, there or in
    /// the logs before it.
    pub(crate) fn move_to(&self, file: &File) -> Result<()> {
        let file = Arc::new(file.try_clone()?);
        let mut s = self.lock()?;
        s.file = file;
        s.synced = s.written;
        s.lost = false;
        drop(s);
        self.done.notify_all();
        Ok(())
    }
}

/// Start the log number `seq`, empty: a file of that name is what a try that
/// failed left. Its name is on disk on return, before an event is in it.
pub(crate) fn start(dir: &Path, seq: u64) -> Result<(File, PathBuf)> {
    let path = dir.join(format!("{seq:020}.jsonl"));
    let file = OpenOptions::new().create(true).append(true).open(&path)?;
    file.set_len(0)?;
    sync_dir(dir)?;
    Ok((file, path))
}

/// What a log is written as before it takes the place of another
/// ([`rewrite`]). It has no number, so the start does not read it.
const UNFINISHED: &str = "jsonl.tmp";

/// Replace the log at `path` by one that holds `events` only. A crash leaves
/// one or the other.
pub(crate) fn rewrite(path: &Path, events: &[Event]) -> Result<()> {
    let tmp = path.with_extension(UNFINISHED);
    let write = || -> Result<()> {
        let mut out = BufWriter::new(File::create(&tmp)?);
        write_lines(&mut out, events)?;
        out.flush()?;
        out.get_ref().sync_all()?;
        fs::rename(&tmp, path)?;
        // Before another log is deleted because this one has its events.
        path.parent().map_or(Ok(()), sync_dir)
    };
    write().inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

/// The number of the log at `path`. What a crash left of a [`rewrite`] has
/// none, and is deleted.
pub(crate) fn number(path: &Path) -> Option<u64> {
    if path.to_string_lossy().ends_with(UNFINISHED) {
        let _ = fs::remove_file(path);
    }
    path.file_stem()?.to_str()?.parse().ok()
}

/// Write `events` to `out`, one line each.
pub(crate) fn write_lines(out: &mut impl Write, events: &[Event]) -> Result<()> {
    for ev in events {
        serde_json::to_writer(&mut *out, ev).map_err(std::io::Error::other)?;
        out.write_all(b"\n")?;
    }
    Ok(())
}

/// The events of a log. A crash can cut the last line anywhere, also inside
/// a character: a line that cannot be read is passed over.
pub(crate) fn read(path: &Path) -> Result<Vec<Event>> {
    let mut reader = BufReader::new(File::open(path)?);
    let (mut out, mut line) = (Vec::new(), Vec::new());
    while reader.read_until(b'\n', &mut line)? > 0 {
        match serde_json::from_slice::<Event>(&line) {
            Ok(ev) => out.push(ev),
            Err(_) => tracing::warn!(path = %path.display(), "skipping unreadable WAL line"),
        }
        line.clear();
    }
    Ok(out)
}

/// Delete a log whose events are elsewhere; one already gone is fine.
pub(crate) fn delete(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};

    use super::*;
    use crate::{FlushPolicy, Writer, count_rows};

    /// A page view of `project`, whose page is `/Créer`.
    fn view(project: &str) -> Event {
        let at: DateTime<Utc> = "2026-11-21T09:30:00Z".parse().unwrap();
        Event {
            uuid: uuid::Uuid::now_v7().to_string(),
            project: project.into(),
            event: "$pageview".into(),
            distinct_id: "u1".into(),
            session_id: None,
            timestamp: at,
            received_at: at,
            url: None,
            path: Some("/Créer".into()),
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

    fn open(root: &Path) -> (Writer, usize) {
        Writer::open(root, FlushPolicy::default()).unwrap()
    }

    /// The logs of `root` now.
    fn logs(root: &Path) -> std::collections::BTreeSet<PathBuf> {
        let files = fs::read_dir(root.join("wal")).unwrap();
        files.map(|f| f.unwrap().path()).collect()
    }

    /// A crash can cut the last line inside a character. The server starts,
    /// with every event before it.
    #[test]
    fn a_log_cut_inside_a_character_gives_the_events_before_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut lines = Vec::new();
        write_lines(&mut lines, &[view("p"), view("p")]).unwrap();
        // The first byte of the last "é", without the second one.
        let cut = lines.iter().rposition(|b| *b == 0xC3).unwrap() + 1;
        fs::create_dir_all(dir.path().join("wal")).unwrap();
        fs::write(dir.path().join("wal/1.jsonl"), &lines[..cut]).unwrap();
        assert_eq!(open(dir.path()).1, 1);
        assert_eq!(count_rows(dir.path(), "p").unwrap(), 1);
    }

    /// A crash while a log replaces another one leaves both, with the same
    /// events: each is stored once.
    #[test]
    fn an_event_in_two_logs_is_stored_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut lines = Vec::new();
        let same_id = Event {
            project: "q".into(),
            ..view("p")
        };
        let mut other = view("p");
        other.uuid.clone_from(&same_id.uuid);
        write_lines(&mut lines, &[same_id, other, view("p")]).unwrap();
        fs::create_dir_all(dir.path().join("wal")).unwrap();
        for seq in [1, 2] {
            fs::write(dir.path().join(format!("wal/{seq}.jsonl")), &lines).unwrap();
        }
        assert_eq!(open(dir.path()).1, 3);
        assert_eq!(count_rows(dir.path(), "p").unwrap(), 2);
        assert_eq!(count_rows(dir.path(), "q").unwrap(), 1, "another project");
    }

    /// A full disk can take the start of a batch and refuse the rest. The
    /// next batch is not written on the same line, or its first event would
    /// be lost with it.
    #[test]
    fn what_a_refused_batch_left_is_taken_out_of_the_log() {
        let dir = tempfile::tempdir().unwrap();
        let (mut w, _) = open(dir.path());
        w.append(&[view("p")]).unwrap();
        w.wal.write_all(b"{\"uuid\":\"0192").unwrap();
        w.undo().unwrap();
        w.append(&[view("p")]).unwrap();
        drop(w);
        assert_eq!(open(dir.path()).1, 2);
    }

    /// A log that cannot be written to, nor put back as it was, is replaced
    /// by one with the events that are not in Parquet yet.
    #[test]
    fn a_log_that_cannot_be_written_to_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let (mut w, _) = open(dir.path());
        w.append(&[view("p")]).unwrap();
        w.wal = File::open(&w.wal_path).unwrap();
        let refused = [view("p")];
        assert!(w.append(&refused).is_err());
        w.append(&refused).unwrap();
        assert_eq!(logs(dir.path()).len(), 1, "the one before is gone");
        drop(w);
        assert_eq!(open(dir.path()).1, 2);
        assert_eq!(count_rows(dir.path(), "p").unwrap(), 2);
    }

    /// Linux tells a sync error once per open file. Whoever waited for that
    /// sync is refused, not only the first one, and a batch sent again waits
    /// for a log that is on disk.
    #[cfg(target_os = "linux")]
    #[test]
    fn nothing_is_acknowledged_from_a_log_the_disk_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (mut w, _) = open(dir.path());
        let (one, two) = ([view("p")], [view("p")]);
        let (first, second) = (w.write(&one).unwrap(), w.write(&two).unwrap());
        let durable = w.durable();
        // A file that cannot be synced, for the first one who waits only.
        let null = Arc::new(File::open("/dev/null").unwrap());
        let log = std::mem::replace(&mut durable.lock().unwrap().file, null);
        assert!(durable.wait(first).is_err());
        durable.lock().unwrap().file = log;
        assert!(durable.wait(second).is_err(), "it was in the same sync");
        let before = w.wal_path.clone();
        w.append(&two).unwrap();
        assert_ne!(w.wal_path, before, "another log");
        assert!(!before.exists());
        drop(w);
        assert_eq!(open(dir.path()).1, 2, "both events, once each");
    }

    /// The events that wait for their day are in a log of their own: that of
    /// the others can be replaced without them.
    #[test]
    fn a_log_replaced_while_events_wait_loses_none() {
        let dir = tempfile::tempdir().unwrap();
        let (mut w, _) = open(dir.path());
        fs::write(dir.path().join("events/project=m"), "").unwrap();
        w.append(&[view("m")]).unwrap();
        assert!(w.flush().is_err());
        w.append(&[view("a")]).unwrap();
        w.durable.lose().unwrap();
        w.append(&[view("a")]).unwrap();
        drop(w);
        assert_eq!(open(dir.path()).1, 3);
        assert_eq!(count_rows(dir.path(), "a").unwrap(), 2);
    }

    /// A log that cannot be deleted still has events that an erasure is about
    /// to remove from Parquet: every flush says so until it is gone.
    #[test]
    fn a_log_that_cannot_be_deleted_is_an_error_until_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let (mut w, _) = open(dir.path());
        w.append(&[view("p")]).unwrap();
        // A directory of the same name.
        let log = w.wal_path.clone();
        fs::remove_file(&log).unwrap();
        fs::create_dir(&log).unwrap();
        for _ in 0..2 {
            assert!(w.flush().is_err());
            assert_eq!(w.buffered(), 0);
        }
        fs::remove_dir(&log).unwrap();
        assert_eq!(w.flush().unwrap(), 0);
        assert_eq!(logs(dir.path()).len(), 1);
    }

    /// A project that cannot be written for a long time leaves a log at each
    /// flush that has new events of it: many are put in one.
    #[test]
    fn many_logs_of_events_that_wait_become_one() {
        let dir = tempfile::tempdir().unwrap();
        let (mut w, _) = open(dir.path());
        fs::write(dir.path().join("events/project=m"), "").unwrap();
        let flushes = crate::pending::MANY + 2;
        for _ in 0..flushes {
            w.append(&[view("m")]).unwrap();
            assert!(w.flush().is_err());
        }
        assert!(logs(dir.path()).len() < 5);
        drop(w);
        assert_eq!(open(dir.path()).1, flushes);
    }

    /// Events that wait for their day do not make every flush due at once:
    /// they are tried again with the next one, which touches no log.
    #[test]
    fn events_that_wait_for_their_day_do_not_hurry_the_flushes() {
        let dir = tempfile::tempdir().unwrap();
        let policy = FlushPolicy {
            max_events: 1,
            max_age: std::time::Duration::from_secs(3600),
        };
        let (mut w, _) = Writer::open(dir.path(), policy).unwrap();
        fs::write(dir.path().join("events/project=m"), "").unwrap();
        w.append(&[view("m")]).unwrap();
        assert!(w.should_flush());
        assert!(w.flush().is_err());
        assert_eq!((w.buffered(), w.should_flush()), (1, false));
        let before = logs(dir.path());
        assert!(w.flush().is_err());
        assert_eq!(logs(dir.path()), before);
        w.append(&[view("a")]).unwrap();
        assert!(w.should_flush());
    }

    /// Taking what was written out of a log can fail too. The next flush does
    /// it, even when it writes nothing itself.
    #[test]
    fn a_log_that_could_not_be_put_in_order_is_by_the_next_flush() {
        let dir = tempfile::tempdir().unwrap();
        let (mut w, _) = open(dir.path());
        fs::write(dir.path().join("events/project=m"), "").unwrap();
        w.append(&[view("a"), view("m")]).unwrap();
        // A directory where the new log is written first.
        let in_the_way = w.wal_path.with_extension(UNFINISHED);
        fs::create_dir(&in_the_way).unwrap();
        assert!(w.flush().is_err());
        assert_eq!(w.buffered(), 1);
        fs::remove_dir(&in_the_way).unwrap();
        assert!(w.flush().is_err());
        drop(w);
        assert_eq!(open(dir.path()).1, 1, "the event of m alone");
        assert_eq!(count_rows(dir.path(), "a").unwrap(), 1);
    }

    /// What a crash left of a log being replaced is not read, and goes.
    #[test]
    fn an_unfinished_log_is_deleted() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("wal")).unwrap();
        let left = dir.path().join("wal/1.jsonl.tmp");
        let mut lines = Vec::new();
        write_lines(&mut lines, &[view("p")]).unwrap();
        fs::write(&left, lines).unwrap();
        assert_eq!(open(dir.path()).1, 0);
        assert!(!left.exists());
    }

    /// A day that cannot be written keeps no other one from it, and is alone
    /// in the next flush: the others are not stored again.
    #[test]
    fn a_day_that_cannot_be_written_is_the_only_one_tried_again() {
        let dir = tempfile::tempdir().unwrap();
        let (mut w, _) = open(dir.path());
        // A file where the project's directory should be.
        let blocked = dir.path().join("events/project=m");
        fs::write(&blocked, "").unwrap();
        w.append(&[view("a"), view("m"), view("z")]).unwrap();
        let stored = |project| count_rows(dir.path(), project).unwrap();
        for _ in 0..2 {
            assert!(w.flush().is_err());
            assert_eq!((stored("a"), stored("z"), w.buffered()), (1, 1, 1));
        }
        // After a crash too: the log only holds what Parquet does not. The
        // server starts, and takes events.
        drop(w);
        let (mut w, recovered) = open(dir.path());
        assert_eq!((recovered, w.buffered()), (1, 1));
        w.append(&[view("a")]).unwrap();
        fs::remove_file(&blocked).unwrap();
        assert_eq!(w.flush().unwrap(), 2);
        assert_eq!((stored("a"), stored("m"), stored("z")), (2, 1, 1));
        drop(w);
        assert_eq!(open(dir.path()).1, 0);
    }
}
