//! Events that reach a closed day after it was rolled up (#1215, D-272).
//!
//! A day closes a full day after it ends (D-025), and its tables are made
//! from the events it has then. Others come later, in two ways:
//!
//! - from an SDK that was offline. A large app gets a few of them for its last
//!   days all day long, so the tables stay in use, and are made again once a
//!   day at most ([`is_late`]).
//! - from an import, which can fill whole days. The tables go before its
//!   events are stored ([`forget_for_import`]), so these days are read from
//!   their events at once, until a pass makes the tables they lack.

use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::time::{Duration, SystemTime};

use chrono::{DateTime, NaiveDate, Utc};

use super::{day_dir, tables};
use crate::segments::has_parquet;
use crate::{CLICK_DETAIL_DAYS, Result, project_dir, sync_dir};

/// How long a table is used before the events that came after it have it made
/// again. A protection, not a setting (rule 17): without it, a day that keeps
/// getting a few events would be rolled up at every pass.
const IN_USE: Duration = Duration::from_secs(24 * 3600);

/// Whether the table `file` is without events of its day, whose files were
/// last written at `stored`, and has been in use long enough to be made
/// again. The dates of the files say it, so a restart loses nothing.
///
/// An event stored while the table was computed can be older than the table
/// and missing from it. The next compaction merges it into a new file, which
/// is newer than the table.
pub(super) fn is_late(file: &Path, stored: SystemTime, now: DateTime<Utc>) -> bool {
    let made = fs::metadata(file).and_then(|f| f.modified());
    made.is_ok_and(|made| {
        let used = SystemTime::from(now).duration_since(made);
        stored >= made && used.is_ok_and(|used| used >= IN_USE)
    })
}

/// The tables made from what a click loses after [`CLICK_DETAIL_DAYS`].
const FROM_CLICK_DETAIL: [&str; 2] = ["click_q", "label_q"];

/// Delete the tables of `days`, which an import is about to bring events to.
/// Called before they are stored: a crash in between leaves a day to roll up
/// again, never a table without them.
///
/// What nothing could make again stays, without the new events: the tables of
/// a day that has no events here and, once the clicks of a day have lost their
/// position and their label, the two tables made from those. The caller leaves
/// out the days past the retention and those of the cold tier, and lets no
/// table be written until the events are stored.
pub fn forget_for_import(
    root: &Path,
    project: &str,
    days: &BTreeSet<NaiveDate>,
    now: DateTime<Utc>,
) -> Result<()> {
    let events = project_dir(root, project)?;
    let detailed = (now - chrono::Duration::days(CLICK_DETAIL_DAYS)).date_naive();
    for &day in days {
        if !has_parquet(&events.join(format!("date={}", day.format("%Y-%m-%d")))) {
            continue;
        }
        let dir = day_dir(root, project, day)?;
        let mut deleted = false;
        for (name, _) in tables() {
            if day < detailed && FROM_CLICK_DETAIL.contains(&name) {
                continue;
            }
            match fs::remove_file(dir.join(format!("{name}.parquet"))) {
                Ok(()) => deleted = true,
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        if deleted {
            sync_dir(&dir)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{empty, generation, lacking, mark, outdated, write};
    use super::*;

    /// The last closed day is then 18 March 2026.
    fn now() -> DateTime<Utc> {
        "2026-03-20T12:00:00Z".parse().unwrap()
    }

    /// The UTC day `days` before [`now`].
    fn ago(days: i64) -> NaiveDate {
        now().date_naive() - chrono::Duration::days(days)
    }

    /// Every daily table of `day`, empty and made without a feature map, last
    /// written `made` hours before [`now`]. The day has events last written
    /// `stored` hours before it, or none.
    fn rolled(root: &Path, day: NaiveDate, stored: Option<u64>, made: u64) {
        let hours_ago = |file: &Path, hours: u64| {
            let at = SystemTime::from(now()) - Duration::from_secs(hours * 3600);
            let file = fs::File::options().write(true).open(file).unwrap();
            file.set_modified(at).unwrap();
        };
        if let Some(stored) = stored {
            let events = root.join(format!("events/project=p/date={day}"));
            fs::create_dir_all(&events).unwrap();
            // A segment of the day itself, and the one that came last.
            for (name, hours) in [("first", 1000), ("last", stored)] {
                let file = events.join(format!("{name}.parquet"));
                fs::write(&file, "").unwrap();
                hours_ago(&file, hours);
            }
        }
        let all: Vec<_> = empty()
            .into_iter()
            .map(|(name, table)| (name, mark(table, None)))
            .collect();
        assert!(write(root, "p", day, erasures(root, "p"), &all).unwrap());
        for (name, _) in &all {
            let dir = day_dir(root, "p", day).unwrap();
            hours_ago(&dir.join(format!("{name}.parquet")), made);
        }
    }

    fn names() -> Vec<&'static str> {
        tables().into_iter().map(|(name, _)| name).collect()
    }

    /// The tables without the last events of their day are made again, but
    /// not before they were used for a day.
    #[test]
    fn a_table_is_made_again_for_late_events_once_a_day_at_most() {
        let cases = [
            ("no event since", 30, 29, false),
            ("late events, a table made today", 1, 23, false),
            ("late events, a day later", 1, 24, true),
            ("events that came long ago", 47, 48, true),
            // The clock of the files is too coarse to say which came first.
            ("events and tables of the same time", 30, 30, true),
        ];
        for (what, stored, made, late) in cases {
            let dir = tempfile::tempdir().unwrap();
            rolled(dir.path(), ago(5), Some(stored), made);
            let listed = outdated(dir.path(), "p", now(), None).unwrap();
            let expected = if late { names() } else { Vec::new() };
            let expected: Vec<_> = expected.into_iter().map(|name| (ago(5), name)).collect();
            assert_eq!(listed, expected, "{what}");
        }
    }

    /// A late table that another feature map made is listed once, or a pass
    /// would make it twice.
    #[test]
    fn a_late_table_made_with_another_map_is_listed_once() {
        let dir = tempfile::tempdir().unwrap();
        rolled(dir.path(), ago(5), Some(1), 24);
        let listed = outdated(dir.path(), "p", now(), Some(7)).unwrap();
        let expected: Vec<_> = names().into_iter().map(|name| (ago(5), name)).collect();
        assert_eq!(listed, expected);
    }

    /// The click trim writes the events of a day again once it is 30 days
    /// old. That brings no event, and takes away what two tables are made of.
    #[test]
    fn the_events_of_a_trimmed_day_do_not_make_its_tables_late() {
        let dir = tempfile::tempdir().unwrap();
        for days in [CLICK_DETAIL_DAYS, CLICK_DETAIL_DAYS + 1] {
            rolled(dir.path(), ago(days), Some(1), 48);
        }
        let listed = outdated(dir.path(), "p", now(), None).unwrap();
        assert!(!listed.is_empty());
        assert!(listed.iter().all(|(day, _)| *day == ago(CLICK_DETAIL_DAYS)));
    }

    /// An import takes the tables of its days, but for those that nothing
    /// could make again.
    #[test]
    fn an_import_takes_only_the_tables_that_can_be_made_again() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (recent, trimmed) = (ago(3), ago(CLICK_DETAIL_DAYS + 1));
        let (without_events, untouched, never_rolled) = (ago(4), ago(5), ago(6));
        for day in [recent, trimmed, untouched] {
            rolled(root, day, Some(100), 48);
        }
        rolled(root, without_events, None, 48);
        let days = BTreeSet::from([recent, trimmed, without_events, never_rolled]);
        forget_for_import(root, "p", &days, now()).unwrap();

        let lacks = |day| lacking(root, "p", day);
        assert_eq!(lacks(recent), names());
        let mut kept = names();
        kept.retain(|name| !lacks(trimmed).contains(name));
        assert_eq!(kept, ["click_q", "label_q"]);
        assert!(lacks(without_events).is_empty() && lacks(untouched).is_empty());
        // The next chunk finds nothing left to delete.
        forget_for_import(root, "p", &days, now()).unwrap();
    }
}
