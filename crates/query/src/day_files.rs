//! The files that a query reads: those of each day, but for the ones that a
//! new file is replacing ([`openlens_storage::replaced`]).
//!
//! DataFusion lists a directory through an object store. This one is the
//! local disk, read-only, with a listing that leaves the replaced files out:
//! a query that starts while a day is compacted counts its events once.
//!
//! The listing of [`LocalFileSystem`] is not used: it reads the names of a
//! directory, then looks at each file, and leaves out without a word the ones
//! that went in between. A day whose files were all replaced at that moment
//! looked empty. Here such a day is read again.

use std::collections::HashSet;
use std::ffi::OsString;
use std::io::{self, ErrorKind};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use datafusion::error::DataFusionError;
use datafusion::execution::object_store::ObjectStoreUrl;
use datafusion::execution::runtime_env::RuntimeEnv;
use datafusion::object_store::local::LocalFileSystem;
use datafusion::object_store::path::Path;
use datafusion::object_store::{
    CopyOptions, Error, GetOptions, GetResult, ListResult, MultipartUpload, ObjectMeta,
    ObjectStore, PutMultipartOptions, PutOptions, PutPayload, PutResult, Result,
};
use futures::stream::BoxStream;
use futures::{StreamExt, TryStreamExt};
use openlens_storage::replaced;

/// The runtime of the queries on the data directory `root`, with `memory`
/// bytes for all of them, reading the local disk through [`DayFiles`].
pub(crate) fn runtime(
    root: &std::path::Path,
    memory: usize,
) -> std::result::Result<Arc<RuntimeEnv>, DataFusionError> {
    let runtime = crate::runtime_builder(root, memory).build_arc()?;
    let disk = ObjectStoreUrl::local_filesystem();
    runtime.register_object_store(disk.as_ref(), Arc::new(DayFiles::default()));
    Ok(runtime)
}

/// How often a day is listed again when it changed meanwhile. A protection:
/// a replacement lasts longer than a listing, so once is enough but for a
/// machine that stops in the middle.
const TRIES: usize = 10;

/// The local disk without the replaced files.
#[derive(Debug, Default)]
struct DayFiles {
    disk: Arc<LocalFileSystem>,
}

impl std::fmt::Display for DayFiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DayFiles({})", self.disk)
    }
}

/// A name in a directory, and whether it is known to be that of a file: a
/// link and a directory are not.
type Entry = (OsString, bool);

/// The Parquet files under `prefix`, without the replaced ones.
async fn list(disk: Arc<LocalFileSystem>, prefix: Option<Path>) -> Result<Vec<ObjectMeta>> {
    let walk = move || -> Result<Vec<ObjectMeta>> {
        let root = disk.path_to_filesystem(&prefix.unwrap_or_default())?;
        let (mut files, mut left) = (Vec::new(), vec![root]);
        while let Some(dir) = left.pop() {
            left.extend(add_day(&dir, &mut files, entries)?);
        }
        Ok(files)
    };
    tokio::task::spawn_blocking(walk)
        .await
        .unwrap_or_else(|e| Err(failed(e)))
}

/// What the directory `dir` holds now; nothing when it is gone, as the day of
/// a retention that ended.
fn entries(dir: &std::path::Path) -> io::Result<Vec<Entry>> {
    let all = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        all => all?,
    };
    all.map(|e| {
        let e = e?;
        let file = e.file_type().is_ok_and(|t| t.is_file());
        Ok((e.file_name(), file))
    })
    .collect()
}

/// Add to `files` those of the directory `dir`, and return the directories in
/// it. It is read again, with `entries`, when it changed meanwhile.
fn add_day(
    dir: &std::path::Path,
    files: &mut Vec<ObjectMeta>,
    mut entries: impl FnMut(&std::path::Path) -> io::Result<Vec<Entry>>,
) -> Result<Vec<PathBuf>> {
    for _ in 0..TRIES {
        let all = entries(dir).map_err(failed)?;
        if let Some((found, dirs)) = look(dir, &all)? {
            files.extend(found);
            return Ok(dirs);
        }
    }
    // Said as a file that is gone, so the query runs again.
    let path = format!("{}/*.parquet", dir.display());
    let source = "the files of the day keep changing".into();
    Err(Error::NotFound { path, source })
}

/// The current files among `all`, the names that `dir` held, and the
/// directories. `None` when a replacement began or ended since these names
/// were read: a file that is gone without being in a list of replaced files
/// has its events in another one, which `all` may not have.
fn look(dir: &std::path::Path, all: &[Entry]) -> Result<Option<(Vec<ObjectMeta>, Vec<PathBuf>)>> {
    let mut gone = HashSet::new();
    for new in all {
        let list = dir.join(&new.0);
        let Some(new) = new.0.to_str().and_then(replaced::new_file) else {
            continue;
        };
        let text = match std::fs::read(&list) {
            Ok(text) => text,
            // The last one to go: so are the files it named.
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(failed(e)),
        };
        if all.iter().any(|(name, _)| *name == *new) {
            let text = String::from_utf8_lossy(&text);
            gone.extend(replaced::names(&text).map(OsString::from));
        } else if dir.join(&new).exists() {
            return Ok(None);
        }
    }
    let (mut files, mut dirs) = (Vec::new(), Vec::new());
    for (name, file) in all {
        let path = dir.join(name);
        let parquet = path.extension().is_some_and(|x| x == "parquet");
        if (*file && !parquet) || gone.contains(name) {
            continue;
        }
        match std::fs::metadata(&path) {
            Ok(of) if of.is_dir() => dirs.push(path),
            Ok(of) if parquet => files.push(ObjectMeta {
                location: Path::from_absolute_path(&path)?,
                last_modified: of.modified().map_err(failed)?.into(),
                size: of.len(),
                e_tag: None,
                version: None,
            }),
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {
                // Not a link to nothing, which holds no event.
                if parquet && std::fs::symlink_metadata(&path).is_err() {
                    return Ok(None);
                }
            }
            Err(e) => return Err(failed(e)),
        }
    }
    Ok(Some((files, dirs)))
}

/// A directory that cannot be read.
fn failed(e: impl std::error::Error + Send + Sync + 'static) -> Error {
    Error::Generic {
        store: "DayFiles",
        source: Box::new(e),
    }
}

/// Queries only read.
fn refused(operation: &str) -> Error {
    Error::NotImplemented {
        operation: operation.to_owned(),
        implementer: "DayFiles".to_owned(),
    }
}

#[async_trait]
impl ObjectStore for DayFiles {
    async fn put_opts(&self, _: &Path, _: PutPayload, _: PutOptions) -> Result<PutResult> {
        Err(refused("put"))
    }

    async fn put_multipart_opts(
        &self,
        _: &Path,
        _: PutMultipartOptions,
    ) -> Result<Box<dyn MultipartUpload>> {
        Err(refused("put_multipart"))
    }

    async fn get_opts(&self, location: &Path, options: GetOptions) -> Result<GetResult> {
        self.disk.get_opts(location, options).await
    }

    async fn get_ranges(&self, location: &Path, ranges: &[Range<u64>]) -> Result<Vec<Bytes>> {
        self.disk.get_ranges(location, ranges).await
    }

    fn delete_stream(
        &self,
        locations: BoxStream<'static, Result<Path>>,
    ) -> BoxStream<'static, Result<Path>> {
        locations.map(|_| Err(refused("delete"))).boxed()
    }

    fn list(&self, prefix: Option<&Path>) -> BoxStream<'static, Result<ObjectMeta>> {
        futures::stream::once(list(self.disk.clone(), prefix.cloned()))
            .map_ok(|files| futures::stream::iter(files.into_iter().map(Ok)))
            .try_flatten()
            .boxed()
    }

    async fn list_with_delimiter(&self, prefix: Option<&Path>) -> Result<ListResult> {
        self.disk.list_with_delimiter(prefix).await
    }

    async fn copy_opts(&self, _: &Path, _: &Path, _: CopyOptions) -> Result<()> {
        Err(refused("copy"))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path as Dir;

    use super::*;

    /// The steps of a replacement, in the order of
    /// `openlens_storage::replaced`: `n` comes in place of `a` and `b`.
    const STEPS: [fn(&Dir); 5] = [
        |d| fs::write(d.join(".n.replaces"), "a.parquet\nb.parquet\n").unwrap(),
        |d| fs::write(d.join("n.parquet"), "ab").unwrap(),
        |d| fs::remove_file(d.join("a.parquet")).unwrap(),
        |d| fs::remove_file(d.join("b.parquet")).unwrap(),
        |d| fs::remove_file(d.join(".n.replaces")).unwrap(),
    ];

    fn names(files: &[ObjectMeta]) -> Vec<&str> {
        let mut names: Vec<_> = files.iter().filter_map(|f| f.location.filename()).collect();
        names.sort_unstable();
        names
    }

    /// The names of the day are read after `before` steps, and its files are
    /// looked at after `then`: whatever these are, the day is its old files or
    /// the new one, never less and never both.
    #[test]
    fn a_day_replaced_between_its_names_and_its_files_is_whole() {
        for before in 0..=STEPS.len() {
            for then in before..=STEPS.len() {
                let dir = tempfile::tempdir().unwrap();
                let d = dir.path();
                fs::write(d.join("a.parquet"), "a").unwrap();
                fs::write(d.join("b.parquet"), "b").unwrap();
                STEPS[..before].iter().for_each(|step| step(d));
                let (mut files, mut reads) = (Vec::new(), 0);
                add_day(d, &mut files, |dir| {
                    let all = entries(dir);
                    reads += 1;
                    if reads == 1 {
                        STEPS[before..then].iter().for_each(|step| step(d));
                    }
                    all
                })
                .unwrap();
                let whole = if then < 2 || (before == 0 && then == 2) {
                    vec!["a.parquet", "b.parquet"]
                } else {
                    vec!["n.parquet"]
                };
                assert_eq!(names(&files), whole, "{before} steps, then {then}");
                assert!(reads <= 2, "read again once at most");
                if before == then {
                    assert_eq!(reads, 1, "a day at rest is read once");
                }
            }
        }
    }

    /// A day whose files keep going fails as a file that is gone does, so the
    /// query runs again.
    #[test]
    fn a_day_that_never_rests_runs_the_query_again() {
        let dir = tempfile::tempdir().unwrap();
        let ghost = |_: &Dir| Ok(vec![(OsString::from("a.parquet"), true)]);
        let err = add_day(dir.path(), &mut Vec::new(), ghost).unwrap_err();
        let err = crate::QueryError::Storage(err.to_string());
        assert!(crate::retry::segment_gone(&err), "{err}");
    }

    /// Without a replacement, the files are those that the disk lists; a day
    /// that is gone holds nothing.
    #[tokio::test]
    async fn the_files_are_those_of_the_disk() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("a b~c");
        for (day, file) in [("date=1", "a.parquet"), ("date=2", "b.parquet")] {
            fs::create_dir_all(root.join(day)).unwrap();
            fs::write(root.join(day).join(file), day).unwrap();
            fs::write(root.join(day).join(".c.tmp"), "").unwrap();
        }
        let disk = Arc::new(LocalFileSystem::new());
        let prefix = Path::from_absolute_path(&root).unwrap();
        let said = |files: Vec<ObjectMeta>| {
            let mut all: Vec<_> = (files.into_iter())
                .filter(|f| f.location.extension() == Some("parquet"))
                .map(|f| (f.location, f.size, f.last_modified))
                .collect();
            all.sort();
            all
        };
        let of_disk = disk.list(Some(&prefix)).try_collect().await.unwrap();
        let of_disk = said(of_disk);
        assert_eq!(of_disk.len(), 2);
        let ours = list(disk.clone(), Some(prefix.clone())).await.unwrap();
        assert_eq!(said(ours), of_disk);
        let none = list(disk, Some(prefix.join("date=3"))).await.unwrap();
        assert!(none.is_empty());
    }
}
