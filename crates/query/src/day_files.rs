//! The files that a query reads: those of each day, but for the ones that a
//! new file is replacing ([`openlens_storage::replaced`]).
//!
//! DataFusion lists a directory through an object store. This one is the
//! local disk, read-only, with a listing that leaves the replaced files out:
//! a query that starts while a day is compacted counts its events once.

use std::collections::{BTreeSet, HashSet};
use std::ops::Range;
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
    ObjectStore, ObjectStoreExt, PutMultipartOptions, PutOptions, PutPayload, PutResult, Result,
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

/// What `prefix` holds, without the replaced files.
async fn list(disk: Arc<LocalFileSystem>, prefix: Option<Path>) -> Result<Vec<ObjectMeta>> {
    let mut all: Vec<ObjectMeta> = disk.list(prefix.as_ref()).try_collect().await?;
    // The days being replaced: seldom one.
    let days: BTreeSet<Path> = all
        .iter()
        .filter(|f| new_file(&f.location).is_some())
        .filter_map(|f| f.location.parent())
        .collect();
    for day in days {
        all.retain(|f| f.location.parent().as_ref() != Some(&day));
        all.extend(list_day(&disk, &day).await?);
    }
    Ok(all)
}

/// [`list`] for the directory of a day that has a list of replaced files. It
/// is read again when it changed meanwhile: a file that went between the
/// listing and the look at its size is left out without a word.
async fn list_day(disk: &LocalFileSystem, day: &Path) -> Result<Vec<ObjectMeta>> {
    for _ in 0..TRIES {
        let mut all: Vec<ObjectMeta> = disk.list(Some(day)).try_collect().await?;
        if let Some(gone) = gone(disk, day, &all).await? {
            all.retain(|f| f.location.filename().is_none_or(|n| !gone.contains(n)));
            return Ok(all);
        }
    }
    // Said as a file that is gone, so the query runs again.
    let path = format!("{day}/*.parquet");
    let source = "the files of the day keep changing".into();
    Err(Error::NotFound { path, source })
}

/// The names of the replaced files among `all`, what `day` holds; `None` when
/// a replacement began or ended since they were listed.
async fn gone(
    disk: &LocalFileSystem,
    day: &Path,
    all: &[ObjectMeta],
) -> Result<Option<HashSet<String>>> {
    let mut gone = HashSet::new();
    for list in all {
        let Some(new) = new_file(&list.location) else {
            continue;
        };
        let text = match disk.get(&list.location).await {
            Ok(text) => text.bytes().await?,
            Err(Error::NotFound { .. }) => return Ok(None),
            Err(e) => return Err(e),
        };
        if all
            .iter()
            .any(|f| f.location.filename() == Some(new.as_str()))
        {
            let text = String::from_utf8_lossy(&text);
            gone.extend(replaced::names(&text).map(str::to_owned));
        } else if disk.head(&day.clone().join(new.as_str())).await.is_ok() {
            return Ok(None);
        }
    }
    Ok(Some(gone))
}

/// The name of the new file of the list `file`; `None` for another file.
fn new_file(file: &Path) -> Option<String> {
    replaced::new_file(file.filename()?)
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
