//! Re-labelling past events (#484).

use super::*;
use std::collections::BTreeSet;

/// Every stored (day, url, environment) of project `p`.
fn stored(root: &std::path::Path) -> BTreeSet<(String, String, String)> {
    use arrow::array::{Array, StringArray};
    let mut out = BTreeSet::new();
    let pdir = openlens_storage::project_dir(root, "p").unwrap();
    for day in std::fs::read_dir(pdir).unwrap() {
        let day = day.unwrap().path();
        let name = day.file_name().unwrap().to_string_lossy().into_owned();
        for f in std::fs::read_dir(&day).unwrap() {
            let f = f.unwrap().path();
            if f.extension().is_none_or(|x| x != "parquet") {
                continue;
            }
            let r = parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder::try_new(
                std::fs::File::open(&f).unwrap(),
            )
            .unwrap()
            .build()
            .unwrap();
            for b in r {
                let b = b.unwrap();
                let col = |n: &str| {
                    b.column_by_name(n)
                        .unwrap()
                        .as_any()
                        .downcast_ref::<StringArray>()
                        .unwrap()
                        .clone()
                };
                let (url, env) = (col("url"), col("environment"));
                for i in 0..b.num_rows() {
                    out.insert((
                        name.clone(),
                        url.value(i).to_owned(),
                        env.value(i).to_owned(),
                    ));
                }
            }
        }
    }
    out
}

/// The dry run counts and writes nothing; the rewrite moves only the
/// chosen host's events inside the window, and drops the closed day's
/// rollup so the next pass computes it again.
#[test]
fn only_the_hosts_events_in_the_window_move_and_the_rollup_is_redone() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let now = Utc::now();
    let recent = now - Duration::days(3);
    let old = now - Duration::days(20);
    let at = |ts, url: &str| {
        let mut e = ev("p", ts);
        e.url = Some(url.into());
        e
    };
    let (mut w, _) = Writer::open(root, FlushPolicy::default()).unwrap();
    w.append(&[
        at(recent, "https://a.example.com/x"),
        at(recent, "https://b.example.com/x"),
        at(old, "https://a.example.com/old"),
    ])
    .unwrap();
    w.flush().unwrap();
    let day = recent.date_naive();
    let tables: Vec<_> = openlens_storage::rollup::tables()
        .into_iter()
        .map(|(n, s)| (n, arrow::array::RecordBatch::new_empty(s)))
        .collect();
    let g = openlens_storage::rollup::erasures(root, "p");
    assert!(openlens_storage::rollup::write(root, "p", day, g, &tables).unwrap());

    let target = |url: Option<&str>, _env: &str| {
        url.filter(|u| u.contains("://a.example.com/"))
            .map(|_| "staging".to_owned())
    };
    let (from, to) = ((now - Duration::days(7)).date_naive(), now.date_naive());
    let before = stored(root);
    let dry = openlens_storage::relabel::relabel(root, "p", from, to, &target, true).unwrap();
    let key = ("production".to_owned(), "staging".to_owned());
    assert_eq!(dry.get(&key), Some(&1), "{dry:?}");
    assert_eq!(stored(root), before, "a dry run writes nothing");
    assert!(openlens_storage::rollup::has(root, "p", day).unwrap());

    let done = openlens_storage::relabel::relabel(root, "p", from, to, &target, false).unwrap();
    assert_eq!(done, dry, "the rewrite moves what the dry run counted");
    let after = stored(root);
    let env_of = |url: &str| -> Vec<&str> {
        after
            .iter()
            .filter(|(_, u, _)| u == url)
            .map(|(_, _, e)| e.as_str())
            .collect()
    };
    assert_eq!(env_of("https://a.example.com/x"), ["staging"]);
    assert_eq!(env_of("https://b.example.com/x"), ["production"]);
    assert_eq!(env_of("https://a.example.com/old"), ["production"]);
    assert_eq!(count_rows(root, "p").unwrap(), 3);
    assert!(
        openlens_storage::rollup::missing(root, "p", now)
            .unwrap()
            .contains(&day),
        "the rewritten closed day is rolled up again"
    );
    let again = openlens_storage::relabel::relabel(root, "p", from, to, &target, false).unwrap();
    assert!(again.is_empty(), "{again:?}");
}

/// A file that cannot be read stops the move. The daily tables go before the
/// events of their day move: once these say the new environment, the next
/// try finds nothing to move in them, and would keep the tables.
#[test]
fn a_move_that_stops_leaves_no_table_with_the_old_environment() {
    use openlens_storage::rollup;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let now = Utc::now();
    let (day, at) = (
        (now - Duration::days(3)).date_naive(),
        now - Duration::days(3),
    );
    let (mut w, _) = Writer::open(root, FlushPolicy::default()).unwrap();
    // The files are read in no known order: some of them come before the one
    // that cannot be read, unless it is the first.
    for _ in 0..8 {
        w.append(&[ev("p", at)]).unwrap();
        w.flush().unwrap();
    }
    let events = openlens_storage::project_dir(root, "p").unwrap();
    let bad = events.join(format!("date={day}/bad.parquet"));
    std::fs::write(&bad, "not a table").unwrap();
    let made = rollup::write(
        root,
        "p",
        day,
        rollup::erasures(root, "p"),
        &rollup::empty(),
    );
    assert!(made.unwrap());
    let to_staging = |_: Option<&str>, _: &str| Some("staging".to_owned());
    let relabel = || openlens_storage::relabel::relabel(root, "p", day, day, &to_staging, false);
    let before = rollup::erasures(root, "p");
    assert!(relabel().is_err());
    std::fs::remove_file(&bad).unwrap();
    let moved = stored(root).iter().any(|(_, _, env)| env == "staging");
    assert_eq!(rollup::has(root, "p", day).unwrap(), !moved);
    assert_eq!(rollup::erasures(root, "p") != before, moved);
    relabel().unwrap();
    assert!(stored(root).iter().all(|(_, _, env)| env == "staging"));
    assert!(!rollup::has(root, "p", day).unwrap());
}

/// The events of a cold day are on S3, but for those that came late: the
/// move leaves the day as it is. Its daily tables could not be made again
/// from what the disk has.
#[test]
fn a_move_leaves_a_day_whose_events_are_on_s3() {
    use openlens_storage::rollup;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let now = Utc::now();
    let (cold, here) = (now - Duration::days(5), now - Duration::days(3));
    let (mut w, _) = Writer::open(root, FlushPolicy::default()).unwrap();
    w.append(&[ev("p", cold), ev("p", here)]).unwrap();
    w.flush().unwrap();
    let (cold, here) = (cold.date_naive(), here.date_naive());
    for day in [cold, here] {
        let before = rollup::erasures(root, "p");
        assert!(rollup::write(root, "p", day, before, &rollup::empty()).unwrap());
    }
    let marker = openlens_storage::cold_marker(root, "p", cold);
    std::fs::create_dir_all(marker.parent().unwrap()).unwrap();
    std::fs::write(&marker, "").unwrap();

    let to_staging = |_: Option<&str>, _: &str| Some("staging".to_owned());
    for dry in [true, false] {
        let moves =
            openlens_storage::relabel::relabel(root, "p", cold, here, &to_staging, dry).unwrap();
        assert_eq!(moves.values().sum::<usize>(), 1, "{moves:?}");
    }
    let moved: Vec<String> = stored(root)
        .into_iter()
        .filter(|(_, _, env)| env == "staging")
        .map(|(day, _, _)| day)
        .collect();
    assert_eq!(moved, [format!("date={here}")]);
    assert!(rollup::has(root, "p", cold).unwrap(), "its tables stay");
    assert!(!rollup::has(root, "p", here).unwrap());
}
