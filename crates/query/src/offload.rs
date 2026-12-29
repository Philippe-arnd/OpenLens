//! Where queries run: a runtime of their own, moved out of lib.rs (#307).

use crate::{QueryError, host, kept};

/// The stack of its threads: a query is read before what it holds can be
/// counted ([`crate::written`]). Memory that is not used is not taken.
const STACK: usize = 32 * 1024 * 1024;

/// The runtime DataFusion work runs on, apart from the one that serves
/// HTTP and ingestion (#295): a board computation keeps its threads busy
/// for seconds, and `/capture` must not wait behind it. One per process,
/// never dropped; if it cannot be made, queries run where they are called.
fn query_runtime() -> Option<&'static tokio::runtime::Runtime> {
    static RT: std::sync::OnceLock<Option<tokio::runtime::Runtime>> = std::sync::OnceLock::new();
    RT.get_or_init(|| {
        let threads = host::query_threads();
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(threads)
            .thread_name("openlens-query")
            .thread_stack_size(STACK)
            .enable_all()
            .build()
            .ok()
    })
    .as_ref()
}

/// A query task that stops when nobody waits for it any more (#515): a
/// cancelled board job, a request that timed out or a client gone.
struct AbortOnDrop<T>(tokio::task::JoinHandle<T>);

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        // A no-op once the task is done.
        self.0.abort();
    }
}

/// Run a query future on [`query_runtime`] and wait for it here. Dropping
/// the returned future stops the query.
///
/// The type of `fut` stops here: in the type of every future that waits for
/// a query, DataFusion's own would make it too deep for the compiler.
pub(crate) fn offload<T: Send + 'static>(
    fut: impl std::future::Future<Output = Result<T, QueryError>> + Send + 'static,
) -> impl std::future::Future<Output = Result<T, QueryError>> + Send {
    let fut: futures::future::BoxFuture<'static, _> = Box::pin(kept::counted(fut));
    async move {
        match query_runtime() {
            Some(rt) => {
                let mut task = AbortOnDrop(rt.spawn(fut));
                (&mut task.0)
                    .await
                    .map_err(|e| QueryError::Storage(format!("query task: {e}")))?
            }
            None => fut.await,
        }
    }
}
