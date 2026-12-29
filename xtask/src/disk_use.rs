//! `cargo xtask disk-use <data-dir>` (#1194): what a data dir takes on the
//! disk, as JSON: the events by column, and each folder.
//!
//! Every folder is counted apart, so the copy an upgrade keeps
//! (`backups/upgrade`, as large as the data) does not hide what the data
//! itself takes. Only the Parquet footers are read, never the rows. Stop
//! the server first: a file it merges away while this runs is an error.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::Path;

use parquet::file::reader::{FileReader, SerializedFileReader};

/// Levels read below a folder of the data dir: more than any of them has.
const DEPTH: u32 = 8;

pub(crate) fn disk_use(args: &[String]) -> Result<(), String> {
    let dir = args
        .first()
        .ok_or("usage: cargo xtask disk-use <data-dir>")?;
    println!("{}", measure(Path::new(dir))?);
    Ok(())
}

/// The names in `dir`, none when it does not exist.
fn names(dir: &Path) -> Result<Vec<String>, String> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .map(|e| {
            e.map(|e| e.file_name().to_string_lossy().into_owned())
                .map_err(|e| format!("{}: {e}", dir.display()))
        })
        .collect()
}

/// What the data dir `root` takes, in bytes: `events` with its files, rows
/// and columns (compressed, as stored), and `folders`.
fn measure(root: &Path) -> Result<serde_json::Value, String> {
    let (mut files, mut rows, mut bytes) = (0u64, 0i64, 0u64);
    let mut columns: BTreeMap<String, i64> = BTreeMap::new();
    for name in names(&openlens_storage::events_dir(root))? {
        let Some(project) = name.strip_prefix("project=") else {
            continue;
        };
        let segments =
            openlens_storage::segment_files(root, project).map_err(|e| format!("{name}: {e}"))?;
        for path in segments {
            let failed = |e: String| format!("{}: {e}", path.display());
            let file = File::open(&path).map_err(|e| failed(e.to_string()))?;
            bytes += file.metadata().map_err(|e| failed(e.to_string()))?.len();
            let reader = SerializedFileReader::new(file).map_err(|e| failed(e.to_string()))?;
            files += 1;
            rows += reader.metadata().file_metadata().num_rows();
            for group in reader.metadata().row_groups() {
                for column in group.columns() {
                    *columns.entry(column.column_path().string()).or_default() +=
                        column.compressed_size();
                }
            }
        }
    }
    let folders: BTreeMap<String, u64> = names(root)?
        .into_iter()
        .map(|n| {
            let size = openlens_storage::tree_bytes(&root.join(&n), DEPTH);
            (n, size)
        })
        .collect();
    Ok(serde_json::json!({
        "events": { "files": files, "rows": rows, "bytes": bytes, "columns": columns },
        "folders": folders,
    }))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    #[test]
    fn the_columns_are_those_of_the_events_and_a_kept_copy_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let events = openlens_testkit::planted_dataset("default");
        let (mut w, _) =
            openlens_storage::Writer::open(root, openlens_storage::FlushPolicy::default()).unwrap();
        w.append(&events).unwrap();
        w.flush().unwrap();

        let before = super::measure(root).unwrap();
        let of = &before["events"];
        assert_eq!(of["rows"].as_u64(), Some(events.len() as u64));
        let columns = of["columns"].as_object().unwrap();
        for field in openlens_storage::event_schema().fields() {
            assert!(columns.contains_key(field.name()), "{}", field.name());
        }
        // The rest of a file is its footer and its indexes.
        let sum: u64 = columns.values().filter_map(|v| v.as_u64()).sum();
        assert!(sum > 0 && sum < of["bytes"].as_u64().unwrap());

        // The copy an upgrade keeps holds the same files.
        let copy = root.join("backups/upgrade/2026-01-01T00-00-00Z/events/project=default");
        std::fs::create_dir_all(&copy).unwrap();
        for (i, f) in openlens_storage::segment_files(root, "default")
            .unwrap()
            .iter()
            .enumerate()
        {
            std::fs::copy(f, copy.join(format!("{i}.parquet"))).unwrap();
        }
        let after = super::measure(root).unwrap();
        assert_eq!(after["events"], before["events"]);
        assert_eq!(after["folders"]["events"], before["folders"]["events"]);
        assert!(after["folders"]["backups"].as_u64() > Some(0));
    }
}
