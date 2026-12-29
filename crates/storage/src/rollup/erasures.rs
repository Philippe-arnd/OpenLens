//! What tells that a table was computed with events that are gone since.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use chrono::{DateTime, Duration, NaiveDate, Utc};

use crate::{EVENT_RETENTION_DAYS, cold_marker};

/// How often events of a project were erased or moved, or left the disk, since
/// the server started. Read before a table is computed, and given to
/// [`write`](super::write), which refuses the table when it changed. Each
/// project has its own: someone erased from one does not hold back the
/// tables of the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Erasures(u64);

/// Per data directory and project.
static SO_FAR: Mutex<BTreeMap<(PathBuf, String), u64>> = Mutex::new(BTreeMap::new());

/// The [`Erasures`] of `project` now.
pub fn erasures(root: &Path, project: &str) -> Erasures {
    let all = SO_FAR.lock().unwrap_or_else(PoisonError::into_inner);
    let so_far = all.get(&(root.to_owned(), project.to_owned()));
    Erasures(so_far.copied().unwrap_or(0))
}

/// Events of `project` were erased or moved, or left the disk: a table
/// computed before is not written any more.
pub fn erased(root: &Path, project: &str) {
    super::bump();
    let mut all = SO_FAR.lock().unwrap_or_else(PoisonError::into_inner);
    *all.entry((root.to_owned(), project.to_owned()))
        .or_default() += 1;
}

/// Whether a pass can still make the tables of `day` again from its events
/// after an erasure takes them away (D-346). Not once the events are on S3,
/// nor past the retention: a late event can bring the directory of such a
/// day back, with that event alone. The last day kept counts as past, since
/// its events can go before the next pass.
pub(crate) fn made_again(root: &Path, project: &str, day: NaiveDate, now: DateTime<Utc>) -> bool {
    let last_kept = (now - Duration::days(EVENT_RETENTION_DAYS)).date_naive();
    day > last_kept && !cold_marker(root, project, day).is_file()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Arc;

    use arrow::array::{ArrayRef, RecordBatch, StringArray};

    use super::super::{has, rollups_dir, without, write};
    use super::*;
    use crate::{FlushPolicy, People, Writer, erase_at, segment_files};

    fn view(who: &str, t: DateTime<Utc>) -> openlens_event::Event {
        openlens_event::Event {
            uuid: format!("{who}-{t}"),
            project: "p".into(),
            event: "$pageview".into(),
            distinct_id: who.into(),
            session_id: None,
            timestamp: t,
            received_at: t,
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

    /// The counts of a day stay as long as its project (D-026). An erasure
    /// takes the person out of every day, but takes away the tables of those
    /// days only that a pass can roll up again.
    #[test]
    fn an_erasure_keeps_the_counts_that_nothing_could_make_again() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let now: DateTime<Utc> = "2026-03-20T23:50:00Z".parse().unwrap();
        let ago = |days| now - Duration::days(days);
        let on_s3 = ago(150);
        let kept = [
            ago(EVENT_RETENTION_DAYS + 3),
            ago(EVENT_RETENTION_DAYS),
            on_s3,
        ];
        let again = [ago(EVENT_RETENTION_DAYS - 1), ago(10)];
        // Each day has events here, if only one that came late.
        let (mut w, _) = Writer::open(root, FlushPolicy::default()).unwrap();
        for t in kept.into_iter().chain(again) {
            w.append(&[view("bob", t), view("ann", t)]).unwrap();
        }
        w.flush().unwrap();
        let who: ArrayRef = Arc::new(StringArray::from(vec!["bob", "ann"]));
        let people = RecordBatch::try_from_iter([("person", who)]).unwrap();
        let mut tables = super::super::empty();
        for (name, table) in &mut tables {
            if *name == "person_q" {
                *table = people.clone();
            }
        }
        for t in kept.into_iter().chain(again) {
            let before = erasures(root, "p");
            assert!(write(root, "p", t.date_naive(), before, &tables).unwrap());
        }
        let marker = cold_marker(root, "p", on_s3.date_naive());
        fs::create_dir_all(marker.parent().unwrap()).unwrap();
        fs::write(marker, "").unwrap();

        let ids = People::from([("bob".to_owned(), i64::MAX)]);
        assert_eq!(erase_at(root, "p", &ids, now).unwrap(), 5);
        for t in kept {
            let day = t.date_naive();
            assert!(has(root, "p", day).unwrap(), "{day}");
            let of = rollups_dir(root, "p").unwrap().join(format!("date={day}"));
            let left = without(&of, "person_q", &ids, i64::MIN).unwrap();
            assert!(left.is_none(), "{day}: bob is still there");
        }
        for t in again {
            let day = t.date_naive();
            assert!(!has(root, "p", day).unwrap(), "{day}");
        }
        assert_eq!(segment_files(root, "p").unwrap().len(), 5, "ann's events");
        assert_eq!(erase_at(root, "p", &ids, now).unwrap(), 0);
    }
}
