//! Query layer on DataFusion: read-only SQL per project.
//!
//! Every query runs in a fresh session that only knows one project's
//! partition tree, registered as the table `events` (with a `date`
//! partition column, so `WHERE date >= '…'` prunes directories). A query
//! therefore cannot see another project's data by construction.
//!
//! Guards: no DDL, DML or statements (so no `CREATE EXTERNAL TABLE` to read
//! arbitrary files), a memory pool cap, a wall-clock timeout and a row cap.
//!
//! Layer: L2 (see `docs/architecture.md`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use arrow::datatypes::DataType;
use datafusion::datasource::TableProvider;
use datafusion::datasource::file_format::parquet::ParquetFormat;
use datafusion::datasource::listing::{
    ListingOptions, ListingTable, ListingTableConfig, ListingTableUrl,
};
use datafusion::execution::memory_pool::FairSpillPool;
use datafusion::execution::runtime_env::RuntimeEnvBuilder;
use datafusion::logical_expr::ScalarUDF;
use datafusion::physical_plan::SendableRecordBatchStream;
use datafusion::prelude::{Expr, SQLOptions, SessionConfig, SessionContext, col};
use futures::StreamExt;

mod aggregate;
mod daily;
mod day_files;
mod failing;
mod fold;
pub use fold::Row;
pub mod functions;
mod host;
mod identity;
pub use daily::Daily;
use identity::{AliasCache, person_of_udf};
pub use identity::{IdentityFn, IdentityRows, IdentitySource, PersonRow};
mod internal;
mod json;
mod kept;
pub use kept::{Dated, Kept, ran_for};
mod offload;
use offload::offload;
mod reads;
pub use reads::{QueryReads, Reads};
mod retry;
pub use openlens_storage::rollup::replacing;
mod rollup;
mod slots;
pub use openlens_storage::DaySize;
pub use openlens_storage::rollup::last_closed;
pub use rollup::{DayFeatures, ERROR_COUNT, INTERACTION, OCCURRENCES, SAMPLE_WEIGHT};
mod typed;
pub use aggregate::MIN_USERS;
use serde::Serialize;

/// How long the anonymous-id table of a project is reused before it is
/// read again. Events are flushed every ~10 s, so this stays fresh enough.
const ALIAS_TTL: Duration = Duration::from_secs(30);
/// Longest one query of [`QueryEngine::patient`] may take (D-267). A
/// protection, not a setting (rule 17): one that never ends must give up.
const PATIENT: Duration = Duration::from_secs(120);
/// Longest the queries of one [`QueryEngine::patient`] may take together,
/// their waits included (D-267): a board whose queries fail one after the
/// other would keep the other pages waiting for tens of minutes.
const TOGETHER: Duration = Duration::from_secs(300);

/// `person_day` with the id each row was stored with, where `person_day` has
/// the merged one: for a scan that merges people once they are grouped
/// (D-328).
pub const STORED_PERSON_DAY: &str = "stored_person_day";

/// Where queries too big for their memory put the rest, in the data directory.
const SPILLED: &str = "query-tmp";
/// The most they put there, all together. A protection (rule 17): the events
/// are written on the same disk.
const SPILLED_AT_MOST: u64 = 8 * 1024 * 1024 * 1024;

/// `openlens_event::names::REQUEST_STATS` (#593), not user activity.
const REQUEST_STATS: &str = "$request_stats";
/// `openlens_event::names::RUNTIME_STATS` (#610), not user activity.
const RUNTIME_STATS: &str = "$runtime_stats";
/// `openlens_event::names::CLIENT_STATS` (#608), not user activity.
const CLIENT_STATS: &str = "$client_stats";
/// `openlens_event::names::TRACE_FILTER` (#959), not user activity.
const TRACE_FILTER: &str = "$trace_filter";
/// `openlens_event::names::FEEDBACK_RECORDED` (#1130), what someone heard
/// and an agent recorded: second-hand, not user activity.
const FEEDBACK_RECORDED: &str = "$feedback_recorded";

/// The `events` table as callers see it: `raw_events` with every
/// anonymous id found in `person_aliases` replaced by its user, through
/// the scalar function `person_of` (a lookup in the cached alias map, not
/// a join: a join would build its hash table on the events), when `merge`
/// is set, and without server request, runtime and client stats (#593,
/// #610, #608) and trace filters (#959).
/// Derived from the data, so it also fixes what was stored before, and
/// nothing is rewritten. The typed columns read the text on rows
/// stored before they existed (#449, see `typed`).
fn events_view_sql(merge: bool) -> String {
    view_sql(merge, None)
}

/// [`events_view_sql`], with the column `extra` over the stored row `r`.
fn view_sql(merge: bool, extra: Option<&str>) -> String {
    let mut cols: Vec<String> = openlens_storage::event_schema()
        .fields()
        .iter()
        .map(|f| {
            if merge && f.name() == "distinct_id" {
                "person_of(r.distinct_id) AS distinct_id".to_owned()
            } else {
                typed::select(f.name())
            }
        })
        .collect();
    // `country`, `device`, `os`… read from page views' properties (#951).
    cols.extend(typed::audience());
    cols.extend(extra.map(str::to_owned));
    // Server request, runtime and client stats (#593, #610, #608) and
    // trace filters (#959) are aggregates, not user activity: the board, the rollups and every KPI read `events`,
    // so they never see them. Nor recorded feedback (#1130), which is
    // second-hand. Their readers query `raw_events`.
    format!(
        "SELECT {}, r.date FROM raw_events r WHERE r.event NOT IN ('{}', '{}', '{}', '{}', '{}')",
        cols.join(", "),
        REQUEST_STATS,
        RUNTIME_STATS,
        CLIENT_STATS,
        TRACE_FILTER,
        FEEDBACK_RECORDED
    )
}

/// The rollup table `t` with its `person` as `events` gives it now: a day
/// rolled up before a visitor was identified holds their anonymous id, which
/// is no user (D-191). A table without people is returned as it is.
fn merged(
    ctx: &SessionContext,
    t: Arc<dyn TableProvider>,
    person_of: &ScalarUDF,
) -> Result<Arc<dyn TableProvider>, QueryError> {
    let schema = t.schema();
    if schema.column_with_name("person").is_none() {
        return Ok(t);
    }
    let cols: Vec<Expr> = schema
        .fields()
        .iter()
        .map(|f| match f.name().as_str() {
            "person" => person_of.call(vec![col("person")]).alias("person"),
            name => col(name),
        })
        .collect();
    let read = ctx.read_table(t).and_then(|d| d.select(cols));
    Ok(read
        .map_err(|e| QueryError::Storage(e.to_string()))?
        .into_view())
}

/// The DataFusion runtime shared by every query.
///
/// DataFusion caches directory listings by default, with no expiry. A shared
/// runtime would then never see the segments written after the first query
/// (new events, compacted days), until a restart: the listing cache is off.
/// Parquet footers stay cached: a segment file never changes once written,
/// and a daily table made again (D-271) has another date, which is checked.
///
/// A query too big for `memory` continues in files under the data directory
/// `root`, where [`QueryEngine::new`] finds what a crash left of them.
fn runtime_builder(root: &Path, memory: usize) -> RuntimeEnvBuilder {
    RuntimeEnvBuilder::new()
        .with_memory_pool(Arc::new(FairSpillPool::new(memory)))
        .with_object_list_cache_limit(0)
        .with_temp_file_path(root.join(SPILLED))
        .with_max_temp_directory_size(SPILLED_AT_MOST)
}

/// Query errors. Messages are safe to show to the caller.
#[derive(Debug, thiserror::Error)]
pub enum QueryError {
    /// The SQL is invalid or not allowed.
    #[error("{0}")]
    Rejected(String),
    /// The query ran longer than allowed.
    #[error("query took longer than {0:?}")]
    Timeout(Duration),
    /// Storage problem.
    #[error("storage: {0}")]
    Storage(String),
    /// Other long (cold) queries kept every turn for the whole time limit
    /// (#326, #677).
    #[error("another long query is running; try again in a few seconds")]
    Busy,
    /// The query needs more memory than the server gives queries (#326).
    #[error("this query needs more memory than the server allows: narrow the dates or the filters")]
    TooBig,
}

/// Free-form (cold) queries that run at once per engine (D-029, D-138):
/// each may scan any range and use the whole query pool, so two at once
/// would only split the pool and slow the board beside them.
pub const COLD_TURNS: usize = 1;

/// Limits applied to every query.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Maximum rows returned (more are cut and flagged `truncated`).
    pub max_rows: usize,
    /// Wall-clock limit.
    pub timeout: Duration,
    /// Memory pool size, in bytes (spills or fails beyond it).
    pub memory: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_rows: 10_000,
            timeout: Duration::from_secs(15),
            memory: 768 * 1024 * 1024,
        }
    }
}

/// A query result as JSON-friendly rows.
#[derive(Debug, Clone, Serialize)]
pub struct QueryResult {
    /// Column names, in order.
    pub columns: Vec<String>,
    /// Rows as JSON objects keyed by column name.
    pub rows: Vec<serde_json::Map<String, serde_json::Value>>,
    /// True when `max_rows` cut the result.
    pub truncated: bool,
}

/// Per segment file: (size, modified, what it holds). A segment is never
/// edited once written, so a file with the same size and time is the same.
type Facts = HashMap<
    PathBuf,
    (
        u64,
        Option<std::time::SystemTime>,
        Arc<openlens_storage::SegmentFacts>,
    ),
>;
/// [`Facts`] per project: a board replaces only its own project's entry,
/// so projects never evict each other.
type FactsCache = Arc<std::sync::Mutex<HashMap<String, Facts>>>;

/// The stored rows of a project, counted without a query (#447).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawSummary {
    /// Rows in `raw_events`.
    pub rows: usize,
    /// Its distinct environments, sorted.
    pub environments: Vec<String>,
}

/// The empty directory a project with no stored events is read from.
const EMPTY_DIR: &str = "query-empty";

/// Runs read-only SQL against a data root.
#[derive(Debug, Clone)]
pub struct QueryEngine {
    /// What each segment holds, read once (#447).
    facts: FactsCache,
    /// Segments whose facts were read from disk, since the start.
    facts_read: Arc<std::sync::atomic::AtomicU64>,
    root: PathBuf,
    limits: Limits,
    /// One runtime for every query: a single memory cap for the process, and
    /// DataFusion's Parquet metadata cache is reused across queries and
    /// requests (segments are immutable, so cached footers never go stale).
    runtime: Option<Arc<datafusion::execution::runtime_env::RuntimeEnv>>,
    /// Per project: the identity tables and when they were read.
    aliases: AliasCache,
    /// The identity tables kept at ingestion (#450), when the caller has them.
    identity_source: Option<IdentitySource>,
    /// Times the identity tables were derived from the files (#450).
    identity_scans: Arc<std::sync::atomic::AtomicU64>,
    /// Bumped by every identity change, so a read that overlapped one is
    /// not cached (#450).
    identity_gen: Arc<std::sync::atomic::AtomicU64>,
    /// [`COLD_TURNS`] long (cold) queries at a time per engine, so the
    /// board and ingestion never wait behind more (#326); the others wait
    /// for a turn, at most their time limit (#677). Shared by every copy
    /// of the engine: one per process in the server. Not a process-wide
    /// static, so engines in the same test binary do not take turns (#458).
    cold_turn: Arc<tokio::sync::Semaphore>,
    /// Hot queries running at once (#748): one per 128 MiB of the memory
    /// pool, at most the query threads, at least two (`host::query_slots`).
    /// A board starts some thirty, and more of them at once only split the
    /// memory pool thinner and add their memory outside it (Parquet
    /// decoding, results), which took the process over 1 GiB at 4 M
    /// events. Shared by every copy of the engine, not by engines (#458).
    slots: Arc<tokio::sync::Semaphore>,
    /// How many `slots` there are: [`QueryEngine::alone`] takes them all.
    hot_slots: u32,
    /// The turns of the background queries (D-310), one less than the slots.
    /// Shared by every copy of the engine, as the slots are.
    turns: Arc<tokio::sync::Semaphore>,
    /// One [`QueryEngine::fold`] of the pages at a time (D-328): each groups
    /// everyone. Shared by every copy of the engine, as the slots are.
    folds: Arc<tokio::sync::Semaphore>,
    /// Queries stopped at the time limit, shared by every copy (#346).
    timeouts: Arc<std::sync::atomic::AtomicU64>,
    /// Values for the `$name` placeholders of this copy's queries (#310).
    params: Arc<openlens_sqlgen::Params>,
    /// Queries of this copy are cold: free-form SQL from Ask, the SQL page
    /// or the API, which may scan anything (#326).
    cold: bool,
    /// Queries of this copy run on one thread, with no other hot query
    /// beside them ([`QueryEngine::alone`]).
    alone: bool,
    /// No page waits for the queries of this copy ([`Self::behind_pages`]).
    background: bool,
    /// When the queries of this copy stop, whatever their own limit leaves
    /// them ([`QueryEngine::patient`]).
    end: Option<Instant>,
    /// Where this copy notes what its queries read (#1205): tests only.
    reads: Option<Reads>,
    /// Queries of this copy that fail on purpose (#1206): tests only.
    failing: failing::Failing,
    /// Results kept for longer than one board (#1199), shared by every copy
    /// of the engine.
    kept: Kept,
    /// Whether the numbers over a month are among them ([`Self::keeps_long`]).
    long: bool,
}

impl QueryEngine {
    /// Engine over the data root written by `openlens-storage`.
    pub fn new(root: impl Into<PathBuf>, limits: Limits) -> Self {
        let root = root.into();
        // They hold people's rows, and an erasure does not look there.
        if let Err(err) = std::fs::remove_dir_all(root.join(SPILLED))
            && err.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(%err, "temporary files of queries could not be deleted");
        }
        let runtime = day_files::runtime(&root, limits.memory).ok();
        let hot_slots = host::query_slots(
            u64::try_from(limits.memory).unwrap_or(u64::MAX),
            host::query_threads(),
        );
        let hot_slots = u32::try_from(hot_slots).unwrap_or(u32::MAX);
        let permits = |n: u32| tokio::sync::Semaphore::new(usize::try_from(n).unwrap_or(1));
        Self {
            root,
            limits,
            runtime,
            facts: FactsCache::default(),
            facts_read: Arc::default(),
            aliases: AliasCache::default(),
            identity_source: None,
            identity_scans: Arc::default(),
            identity_gen: Arc::default(),
            cold_turn: Arc::new(tokio::sync::Semaphore::new(COLD_TURNS)),
            slots: Arc::new(permits(hot_slots)),
            hot_slots,
            turns: Arc::new(permits(slots::background_turns(hot_slots))),
            folds: Arc::new(permits(1)),
            timeouts: Arc::default(),
            params: Arc::default(),
            cold: false,
            alone: false,
            background: false,
            end: None,
            reads: None,
            failing: Arc::default(),
            kept: Kept::default(),
            long: false,
        }
    }

    /// The results kept for longer than one board.
    pub fn kept(&self) -> &Kept {
        &self.kept
    }

    /// This engine, whose readers may keep the numbers over a month in
    /// proportion to what they cost (D-266): the server's. Any other reads
    /// them each time, so a test sees the events it has just written,
    /// however slow its machine.
    pub fn keeping_long(self) -> Self {
        Self { long: true, ..self }
    }

    /// Whether the numbers over a month may be kept ([`Self::keeping_long`]).
    pub fn keeps_long(&self) -> bool {
        self.long
    }

    /// The data root this engine reads: what identifies its data in a
    /// cache shared by several engines (tests run many in one process).
    pub fn root(&self) -> &std::path::Path {
        &self.root
    }

    /// This engine, for free-form queries that may scan any range (Ask,
    /// the agents' `sql`, the SQL page, the API): at most [`COLD_TURNS`]
    /// run at a time (#326); another one waits for a turn, and fails with
    /// [`QueryError::Busy`] if none frees within its time limit (#677).
    pub fn cold(&self) -> Self {
        Self {
            cold: true,
            ..self.clone()
        }
    }

    /// This engine, for what the server computes once and keeps, such as a
    /// board (D-267): each query may take two minutes. The limit of the
    /// others suits a query that someone waits for each time. One query over
    /// it failed the whole board, so a large app on a small server never
    /// got one. All of them stop five minutes from now: ask for this engine
    /// once per board.
    pub fn patient(&self) -> Self {
        let timeout = self.limits.timeout.max(PATIENT);
        Self {
            limits: Limits {
                timeout,
                ..self.limits
            },
            end: Some(Instant::now() + timeout.max(TOGETHER)),
            ..self.clone()
        }
    }

    /// How long a query that starts now may run.
    fn time_left(&self) -> Duration {
        let limit = self.limits.timeout;
        self.end.map_or(limit, |end| {
            limit.min(end.saturating_duration_since(Instant::now()))
        })
    }

    /// Run `query` on this engine, and again when a second attempt can
    /// succeed ([`retry::once_more`]).
    async fn attempts<T, F, Fut>(&self, query: F) -> Result<T, QueryError>
    where
        F: Fn(Self) -> Fut,
        Fut: std::future::Future<Output = Result<T, QueryError>>,
    {
        let second = if self.cold {
            retry::Second::AfterOthers
        } else {
            retry::Second::Alone {
                threads: host::query_threads(),
            }
        };
        let attempt = |alone: bool| query(if alone { self.alone() } else { self.clone() });
        retry::once_more(second, attempt).await
    }

    /// This engine, with `params` filling the `$name` placeholders of its
    /// queries (#310). Values never become SQL text.
    pub fn with_params(&self, params: &openlens_sqlgen::Params) -> Self {
        Self {
            params: Arc::new(params.clone()),
            ..self.clone()
        }
    }

    /// How many queries stopped at the time limit since the start.
    pub fn timeouts(&self) -> u64 {
        self.timeouts.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn timed_out(&self, limit: Duration) -> QueryError {
        self.timeouts
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        QueryError::Timeout(limit)
    }

    /// Register the project's stored events as `raw_events` on `ctx`.
    fn register_raw(
        &self,
        ctx: &SessionContext,
        project: &str,
    ) -> Result<Arc<ListingTable>, QueryError> {
        let mut dir = openlens_storage::project_dir(&self.root, project)
            .map_err(|e| QueryError::Storage(e.to_string()))?;
        // A project with nothing stored reads an empty directory shared by
        // all, never its own: a query still running when the project is
        // deleted must not bring its directory back.
        if !dir.is_dir() {
            dir = self.root.join(EMPTY_DIR);
            std::fs::create_dir_all(&dir).map_err(|e| QueryError::Storage(e.to_string()))?;
        }
        let url = ListingTableUrl::parse(format!("{}/", dir.display()))
            .map_err(|e| QueryError::Storage(e.to_string()))?;
        let options = ListingOptions::new(Arc::new(ParquetFormat::default()))
            .with_file_extension(".parquet")
            .with_table_partition_cols(vec![("date".to_owned(), DataType::Utf8)]);
        let table_config = ListingTableConfig::new(url)
            .with_listing_options(options)
            .with_schema(openlens_storage::event_schema());
        let table =
            ListingTable::try_new(table_config).map_err(|e| QueryError::Storage(e.to_string()))?;
        let table: Arc<ListingTable> = Arc::new(table);
        ctx.register_table("raw_events", table.clone())
            .map_err(|e| QueryError::Storage(e.to_string()))?;
        Ok(table)
    }

    /// The tables and functions of `project`, and how its people are counted
    /// over several days.
    async fn context(&self, project: &str) -> Result<(SessionContext, Daily), QueryError> {
        let ctx = self.session()?;
        functions::register(&ctx);
        ctx.register_udf(json::json_get_str_udf());
        self.register_raw(&ctx, project)?;
        let identity = self.identity(project, &ctx).await?;
        ctx.register_table("persons", identity.persons)
            .map_err(|e| QueryError::Storage(e.to_string()))?;
        ctx.register_udf(internal::is_internal_udf(identity.internal));
        ctx.register_udf(internal::is_followed_udf(identity.users.clone()));
        ctx.register_udf(internal::is_user_udf(identity.users));
        let daily = identity.daily;
        if daily.on() {
            daily::register(&ctx, daily);
        }
        // Registered even when empty, so a query naming it (the lifecycle's
        // linked visits, #708) reads no rows instead of failing.
        ctx.register_table("person_aliases", identity.aliases)
            .map_err(|e| QueryError::Storage(e.to_string()))?;
        // Nobody to merge: no lookup per row. The function is there all the
        // same, for a query that merges by itself (D-328).
        let merge = !identity.lookup.is_empty();
        let person_of = person_of_udf(identity.lookup);
        ctx.register_udf(person_of.clone());
        let view = ctx
            .sql(&events_view_sql(merge))
            .await
            .map_err(|e| QueryError::Storage(e.to_string()))?
            .into_view();
        ctx.register_table("events", view)
            .map_err(|e| QueryError::Storage(e.to_string()))?;
        // The rollups of closed days (#322), read-only like the events.
        let rdir = openlens_storage::rollup::rollups_dir(&self.root, project)
            .map_err(|e| QueryError::Storage(e.to_string()))?;
        for (name, schema) in openlens_storage::rollup::tables() {
            let url = ListingTableUrl::parse(format!("{}/", rdir.display()))
                .map_err(|e| QueryError::Storage(e.to_string()))?;
            let options = ListingOptions::new(Arc::new(ParquetFormat::default()))
                .with_file_extension(format!("{name}.parquet"))
                .with_table_partition_cols(vec![("date".to_owned(), DataType::Utf8)]);
            let config = ListingTableConfig::new(url)
                .with_listing_options(options)
                .with_schema(schema);
            let t =
                ListingTable::try_new(config).map_err(|e| QueryError::Storage(e.to_string()))?;
            let mut t: Arc<dyn TableProvider> = Arc::new(t);
            if name == "person_day" {
                ctx.register_table(STORED_PERSON_DAY, t.clone())
                    .map_err(|e| QueryError::Storage(e.to_string()))?;
            }
            if merge {
                t = merged(&ctx, t, &person_of)?;
            }
            ctx.register_table(name, t)
                .map_err(|e| QueryError::Storage(e.to_string()))?;
        }
        Ok((ctx, daily))
    }

    /// The number of stored rows and the environments seen, as
    /// `SELECT count(*)` and `SELECT DISTINCT environment` over `raw_events`
    /// would answer, without scanning: each segment is read once (its footer
    /// and its `environment` column) and remembered, so a board only reads
    /// the segments written since the last one (#447).
    pub async fn raw_summary(&self, project: &str) -> Result<RawSummary, QueryError> {
        let (root, facts, project) = (self.root.clone(), self.facts.clone(), project.to_owned());
        let read = self.facts_read.clone();
        let work = move || -> Result<RawSummary, QueryError> {
            let storage = |e: &dyn std::fmt::Display| QueryError::Storage(e.to_string());
            let files =
                openlens_storage::segment_files(&root, &project).map_err(|e| storage(&e))?;
            let mut seen = HashMap::new();
            let mut summary = RawSummary::default();
            let mut envs = std::collections::BTreeSet::new();
            for path in files {
                let Ok(meta) = std::fs::metadata(&path) else {
                    continue; // compacted away since the listing
                };
                let stamp = (meta.len(), meta.modified().ok());
                let cached = facts.lock().ok().and_then(|c| {
                    c.get(&project)?
                        .get(&path)
                        .filter(|(l, m, _)| (*l, *m) == stamp)
                        .cloned()
                });
                let f = match cached {
                    Some((_, _, f)) => f,
                    None => match openlens_storage::segment_facts(&path) {
                        Ok(f) => {
                            read.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            Arc::new(f)
                        }
                        Err(_) if !path.exists() => continue,
                        Err(e) => return Err(storage(&e)),
                    },
                };
                summary.rows += f.rows;
                envs.extend(f.environments.iter().cloned());
                seen.insert(path, (stamp.0, stamp.1, f));
            }
            summary.environments = envs.into_iter().collect();
            // Forget this project's segments that are gone.
            if let Ok(mut c) = facts.lock() {
                c.insert(project, seen);
            }
            Ok(summary)
        };
        tokio::task::spawn_blocking(work)
            .await
            .map_err(|e| QueryError::Storage(format!("summary task: {e}")))?
    }

    /// What each stored UTC day of `project` from `from` to `to` weighs
    /// (#514): files, bytes and rows, from the file sizes and the Parquet
    /// footers, without a query (`openlens_storage::day_sizes`).
    pub async fn day_sizes(
        &self,
        project: &str,
        from: chrono::NaiveDate,
        to: chrono::NaiveDate,
    ) -> Result<Vec<DaySize>, QueryError> {
        let (root, project) = (self.root.clone(), project.to_owned());
        tokio::task::spawn_blocking(move || {
            openlens_storage::day_sizes(&root, &project, from, to)
                .map_err(|e| QueryError::Storage(e.to_string()))
        })
        .await
        .map_err(|e| QueryError::Storage(format!("day sizes task: {e}")))?
    }

    /// The UTC days of `project` from `from` to `to` with a rollup but no
    /// events on disk (#489, `openlens_storage::days_without_events`):
    /// listings only.
    pub async fn days_without_events(
        &self,
        project: &str,
        from: chrono::NaiveDate,
        to: chrono::NaiveDate,
    ) -> Result<Vec<chrono::NaiveDate>, QueryError> {
        let (root, project) = (self.root.clone(), project.to_owned());
        tokio::task::spawn_blocking(move || {
            openlens_storage::days_without_events(&root, &project, from, to)
                .map_err(|e| QueryError::Storage(e.to_string()))
        })
        .await
        .map_err(|e| QueryError::Storage(format!("stored days task: {e}")))?
    }

    /// Segments read by [`QueryEngine::raw_summary`] since the start: the
    /// others came from its cache.
    pub fn segments_read(&self) -> u64 {
        self.facts_read.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Run one read-only SQL query on `project`'s events.
    pub async fn sql(&self, project: &str, sql: &str) -> Result<QueryResult, QueryError> {
        let this = self.clone();
        let (project, sql) = (project.to_owned(), sql.to_owned());
        offload(async move {
            let (project, sql) = (&project, &sql);
            this.attempts(|q| async move { q.sql_here(project, sql).await })
                .await
        })
        .await
    }

    async fn sql_here(&self, project: &str, sql: &str) -> Result<QueryResult, QueryError> {
        self.timed(
            sql,
            Box::pin(async {
                let (ctx, daily) = self.context(project).await?;
                drain(
                    bind(plan(&ctx, sql, Some(daily)).await?, &self.params)?,
                    self.limits.max_rows,
                    self.reads.as_ref().map(|r| (r, sql)),
                )
                .await
            }),
        )
        .await
    }

    /// Like [`QueryEngine::sql`], with `events` replaced by `source`, a
    /// `SELECT` over `events` aliased `AS events` (the feature map's
    /// projection, from `openlens_engine::source`).
    pub async fn sql_over(
        &self,
        project: &str,
        source: &str,
        sql: &str,
    ) -> Result<QueryResult, QueryError> {
        let this = self.clone();
        let (project, source, sql) = (project.to_owned(), source.to_owned(), sql.to_owned());
        offload(async move {
            let (project, source, sql) = (&project, &source, &sql);
            this.attempts(|q| async move { q.sql_over_here(project, source, sql).await })
                .await
        })
        .await
    }

    async fn sql_over_here(
        &self,
        project: &str,
        source: &str,
        sql: &str,
    ) -> Result<QueryResult, QueryError> {
        self.timed(
            sql,
            Box::pin(async {
                let (ctx, daily) = self.context(project).await?;
                if source != "events" {
                    let view = ctx
                        .sql(&format!("SELECT * FROM {source}"))
                        .await
                        .map_err(|e| QueryError::Storage(e.to_string()))?
                        .into_view();
                    ctx.deregister_table("events")
                        .map_err(|e| QueryError::Storage(e.to_string()))?;
                    ctx.register_table("events", view)
                        .map_err(|e| QueryError::Storage(e.to_string()))?;
                }
                drain(
                    bind(plan(&ctx, sql, Some(daily)).await?, &self.params)?,
                    self.limits.max_rows,
                    self.reads.as_ref().map(|r| (r, sql)),
                )
                .await
            }),
        )
        .await
    }

    /// Aggregate-only SQL (see the `aggregate` module): `events` has no
    /// person-level column, people are counted with `user_key` (keyed by
    /// `key`, one per project), the result must be an aggregate, and groups
    /// of fewer than [`MIN_USERS`] people are dropped.
    pub async fn sql_aggregate(
        &self,
        project: &str,
        source: &str,
        key: &[u8],
        sql: &str,
    ) -> Result<QueryResult, QueryError> {
        let this = self.clone();
        let (project, source, key, sql) = (
            project.to_owned(),
            source.to_owned(),
            key.to_vec(),
            sql.to_owned(),
        );
        offload(async move {
            let (project, source, key, sql) = (&project, &source, &key, &sql);
            this.attempts(|q| async move { q.sql_aggregate_here(project, source, key, sql).await })
                .await
        })
        .await
    }

    async fn sql_aggregate_here(
        &self,
        project: &str,
        source: &str,
        key: &[u8],
        sql: &str,
    ) -> Result<QueryResult, QueryError> {
        self.timed(
            sql,
            Box::pin(async {
                let (full, _) = self.context(project).await?;
                full.register_udf(aggregate::pseudonym_udf(key.to_vec()));
                let view = full
                    .sql(&aggregate::view_sql(source))
                    .await
                    .map_err(|e| QueryError::Storage(e.to_string()))?
                    .into_view();
                let ctx = self.session()?;
                ctx.register_table("events", view)
                    .map_err(|e| QueryError::Storage(e.to_string()))?;
                let (state, plan) = bind(plan(&ctx, sql, None).await?, &self.params)?.into_parts();
                let plan = aggregate::guard(plan).map_err(QueryError::Rejected)?;
                drain(
                    datafusion::dataframe::DataFrame::new(state, plan),
                    self.limits.max_rows,
                    self.reads.as_ref().map(|r| (r, sql)),
                )
                .await
                .map_err(aggregate::without_values)
            }),
        )
        .await
    }

    /// A context with the shared runtime and no table.
    fn session(&self) -> Result<SessionContext, QueryError> {
        let runtime = match &self.runtime {
            Some(r) => r.clone(),
            None => day_files::runtime(&self.root, self.limits.memory)
                .map_err(|e| QueryError::Storage(e.to_string()))?,
        };
        let threads = if self.alone { 1 } else { host::query_threads() };
        let config = SessionConfig::new()
            .with_target_partitions(threads)
            .with_information_schema(false);
        Ok(SessionContext::new_with_config_rt(config, runtime))
    }

    /// Apply the size check, the time limit and the debug log to a query.
    async fn timed<T>(
        &self,
        sql: &str,
        run: impl std::future::Future<Output = Result<T, QueryError>>,
    ) -> Result<T, QueryError> {
        if sql.len() > 20_000 {
            return Err(QueryError::Rejected("query is too long".into()));
        }
        self.check_failing(sql)?;
        // A cold query waits for its turn, at most its time limit, and is
        // busy after that (#677, D-138): a burst of agent `sql` calls queues
        // instead of failing, and never runs beside the one under way.
        let _turn = if self.cold {
            match tokio::time::timeout(self.limits.timeout, self.cold_turn.acquire()).await {
                Ok(Ok(turn)) => Some(turn),
                Ok(Err(_)) | Err(_) => return Err(QueryError::Busy),
            }
        } else {
            None
        };
        let _slot = self.slot().await;
        let limit = self.time_left();
        if limit.is_zero() {
            return Err(self.timed_out(TOGETHER));
        }
        let started = Instant::now();
        let out = match tokio::time::timeout(limit, run).await {
            Ok(r) => r,
            Err(_) => Err(self.timed_out(limit)),
        }
        .map_err(friendly);
        ran_for(started.elapsed());
        // `RUST_LOG=openlens_query=debug` shows what each query costs: its
        // time, the process's resident memory and the query pool's use as
        // it ends (#748), so a run says which queries take memory.
        let pool_mb = self
            .runtime
            .as_ref()
            .map(|r| r.memory_pool.reserved() / (1024 * 1024));
        tracing::debug!(
            ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            // `sql` right after `ms`: the `scale` job reads them in that
            // order (queries.txt).
            sql = %sql.chars().take(160).collect::<String>(),
            rss_mb = host::resident_mib(),
            pool_mb,
            "query"
        );
        out
    }
}

/// DataFusion's out-of-memory error, said plainly (#326).
fn friendly(e: QueryError) -> QueryError {
    match &e {
        QueryError::Rejected(m) | QueryError::Storage(m) if m.contains("Resources exhausted") => {
            QueryError::TooBig
        }
        _ => e,
    }
}

/// Fill the `$name` placeholders from `params` (#310).
fn bind(
    df: datafusion::dataframe::DataFrame,
    params: &openlens_sqlgen::Params,
) -> Result<datafusion::dataframe::DataFrame, QueryError> {
    if params.is_empty() {
        return Ok(df);
    }
    let values: HashMap<String, datafusion::scalar::ScalarValue> = params
        .iter()
        .map(|(k, v)| {
            (
                k.to_owned(),
                datafusion::scalar::ScalarValue::Utf8(Some(v.to_owned())),
            )
        })
        .collect();
    df.with_param_values(datafusion::common::ParamValues::from(values))
        .map_err(|e| QueryError::Rejected(e.to_string()))
}

/// Plan read-only SQL: no DDL, DML or statements. `daily` is that of the
/// project when the query may use the functions of [`mod@daily`].
async fn plan(
    ctx: &SessionContext,
    sql: &str,
    daily: Option<Daily>,
) -> Result<datafusion::dataframe::DataFrame, QueryError> {
    let options = SQLOptions::new()
        .with_allow_ddl(false)
        .with_allow_dml(false)
        .with_allow_statements(false);
    let planned = async {
        let state = ctx.state();
        let dialect = state.config_options().sql_parser.dialect;
        let mut statement = state.sql_to_statement(sql, &dialect)?;
        if daily.is_some_and(|d| !d.on()) {
            daily::take_out(&mut statement);
        }
        let plan = state.statement_to_plan(statement).await?;
        options.verify_plan(&plan)?;
        ctx.execute_logical_plan(plan).await
    };
    planned
        .await
        .map_err(|e| QueryError::Rejected(e.to_string()))
}

/// Start a query: its rows, in batches. With `reads`, note there what it is
/// planned to read, under its SQL.
async fn start(
    df: datafusion::dataframe::DataFrame,
    reads: Option<(&Reads, &str)>,
) -> Result<SendableRecordBatchStream, QueryError> {
    // `DataFrame::execute_stream`, with the plan at hand.
    let task = Arc::new(df.task_ctx());
    let plan = df
        .create_physical_plan()
        .await
        .map_err(|e| QueryError::Rejected(e.to_string()))?;
    if let Some((reads, sql)) = reads {
        reads.note(sql, &plan);
    }
    datafusion::physical_plan::execute_stream(plan, task)
        .map_err(|e| QueryError::Rejected(e.to_string()))
}

/// Run a query ([`start`]) and collect at most `max_rows` rows as JSON
/// objects.
async fn drain(
    df: datafusion::dataframe::DataFrame,
    max_rows: usize,
    reads: Option<(&Reads, &str)>,
) -> Result<QueryResult, QueryError> {
    let columns: Vec<String> = df
        .schema()
        .fields()
        .iter()
        .map(|f| f.name().clone())
        .collect();
    let mut stream = start(df, reads).await?;
    let mut rows = Vec::new();
    let mut truncated = false;
    while let Some(batch) = stream.next().await {
        let batch = batch.map_err(|e| QueryError::Rejected(e.to_string()))?;
        let mut buf = Vec::new();
        {
            let mut w = arrow::json::ArrayWriter::new(&mut buf);
            w.write(&batch)
                .map_err(|e| QueryError::Storage(e.to_string()))?;
            w.finish().map_err(|e| QueryError::Storage(e.to_string()))?;
        }
        let parsed: Vec<serde_json::Map<String, serde_json::Value>> = if buf.is_empty() {
            Vec::new()
        } else {
            serde_json::from_slice(&buf).map_err(|e| QueryError::Storage(e.to_string()))?
        };
        for row in parsed {
            if rows.len() >= max_rows {
                truncated = true;
                break;
            }
            rows.push(row);
        }
        if truncated {
            break;
        }
    }
    Ok(QueryResult {
        columns,
        rows,
        truncated,
    })
}

#[cfg(test)]
mod tests;
