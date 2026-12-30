//! The server's in-memory state outside the stores (#309): one [`Caches`]
//! in `AppState` instead of statics, so each test gets its own, `/metrics`
//! can count them, and every one has a hard size limit.

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A map with a capacity and a time to live. Expired entries are never
/// returned, and inserting past the capacity drops the oldest entries.
pub(crate) struct Bounded<K, V> {
    cap: usize,
    ttl: Duration,
    inner: Mutex<Inner<K, V>>,
}

struct Inner<K, V> {
    map: HashMap<K, (Instant, V)>,
    /// Keys by insertion time; a key re-inserted appears again (the stale
    /// copy is skipped when it reaches the front).
    order: VecDeque<(Instant, K)>,
}

impl<K: Eq + Hash + Clone, V> Bounded<K, V> {
    pub(crate) fn new(cap: usize, ttl: Duration) -> Self {
        Self {
            cap: cap.max(1),
            ttl,
            inner: Mutex::new(Inner {
                map: HashMap::new(),
                order: VecDeque::new(),
            }),
        }
    }

    fn evict(&self, g: &mut Inner<K, V>, now: Instant) {
        while let Some((at, k)) = g.order.front().cloned() {
            let current = g.map.get(&k).map(|(t, _)| *t);
            if current != Some(at) {
                // Re-inserted since, or removed: a stale copy.
                g.order.pop_front();
            } else if g.map.len() > self.cap || now.duration_since(at) >= self.ttl {
                g.order.pop_front();
                g.map.remove(&k);
            } else {
                break;
            }
        }
        // Re-inserting one key over and over must not grow the queue.
        if g.order.len() > 2 * self.cap + 16 {
            let mut live: Vec<(Instant, K)> =
                g.map.iter().map(|(k, (t, _))| (*t, k.clone())).collect();
            live.sort_by_key(|(t, _)| *t);
            g.order = live.into();
        }
    }

    /// Store `v` under `k` (fresh for the time to live).
    pub(crate) fn insert(&self, k: K, v: V) {
        let Ok(mut g) = self.inner.lock() else {
            return;
        };
        let now = Instant::now();
        g.order.push_back((now, k.clone()));
        g.map.insert(k, (now, v));
        self.evict(&mut g, now);
    }

    /// Take the value out, if it is there and fresh.
    pub(crate) fn remove(&self, k: &K) -> Option<V> {
        let mut g = self.inner.lock().ok()?;
        let (at, v) = g.map.remove(k)?;
        (at.elapsed() < self.ttl).then_some(v)
    }

    /// Change the value under `k` in place (`None`: absent or expired) and
    /// return what `f` says; `f` returning `None` for the value removes it.
    pub(crate) fn update<R>(&self, k: K, f: impl FnOnce(Option<V>) -> (Option<V>, R)) -> Option<R> {
        let mut g = self.inner.lock().ok()?;
        let now = Instant::now();
        let old = g
            .map
            .remove(&k)
            .filter(|(at, _)| now.duration_since(*at) < self.ttl)
            .map(|(_, v)| v);
        let (new, out) = f(old);
        if let Some(v) = new {
            g.order.push_back((now, k.clone()));
            g.map.insert(k, (now, v));
        }
        self.evict(&mut g, now);
        Some(out)
    }

    /// Drop the entries whose key `gone` picks.
    pub(crate) fn remove_where(&self, gone: impl Fn(&K) -> bool) {
        if let Ok(mut g) = self.inner.lock() {
            g.map.retain(|k, _| !gone(k));
        }
    }

    /// Drop everything.
    pub(crate) fn clear(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.map.clear();
            g.order.clear();
        }
    }

    /// Entries held now (expired ones included until evicted).
    pub(crate) fn len(&self) -> usize {
        self.inner.lock().map_or(0, |g| g.map.len())
    }
}

impl<K: Eq + Hash + Clone, V: Clone> Bounded<K, V> {
    /// A copy of the value, if it is there and fresh.
    pub(crate) fn get(&self, k: &K) -> Option<V> {
        let g = self.inner.lock().ok()?;
        g.map
            .get(k)
            .filter(|(at, _)| at.elapsed() < self.ttl)
            .map(|(_, v)| v.clone())
    }
}

/// Every in-memory cache and limiter of the server (#309).
pub struct Caches {
    /// Ask: changes proposed by the model, waiting for a click (30 min).
    pub(crate) ask_pending: Bounded<String, crate::ask::Pending>,
    /// Ask: questions per user in the last hour.
    pub(crate) ask_rate: Bounded<String, Vec<Instant>>,
    /// Ask: the project brief and the map version it was built from (a day).
    pub(crate) ask_briefs: Bounded<String, (i64, String)>,
    /// Ask: the last request body sent to the model, per project.
    pub(crate) ask_last_sent: Bounded<String, serde_json::Value>,
    /// Feedback themes (#1127): the last request body sent to the model,
    /// per project (a day; dropped when a person is erased).
    pub(crate) themes_last_sent: Bounded<String, serde_json::Value>,
    /// The people erased since the start: a themes pass that sees it move
    /// holds texts that may be gone.
    pub(crate) themes_erasures: std::sync::atomic::AtomicU64,
    /// Follow-up questions (#1131): each project's targeted surveys that
    /// are on and their members, from the background pass (30 minutes,
    /// so a stalled pass asks nobody; a person erased is removed at once).
    pub(crate) cohorts: Bounded<String, crate::cohorts::Cohorts>,
    /// Ingestion: request tokens per client address.
    pub(crate) ip_buckets: Mutex<crate::capture::Buckets>,
    /// Ingestion: event tokens per project key.
    pub(crate) key_buckets: Mutex<crate::capture::Buckets>,
    /// Deploy hook (#504): request tokens per client address and deploy
    /// tokens per project.
    pub(crate) hook_buckets: Mutex<crate::capture::Buckets>,
    /// Public status page (#561): request tokens per client address,
    /// apart from capture's so a flood of page views never slows
    /// ingestion.
    pub(crate) status_buckets: Mutex<crate::capture::Buckets>,
    /// Job check-ins (#609): one token every 10 seconds per job.
    pub(crate) check_in_buckets: Mutex<crate::capture::Buckets>,
    /// Public status pages as computed, per slug (30 seconds; cleared when
    /// a page's settings change).
    pub(crate) status_pages:
        Bounded<String, std::sync::Arc<openlens_engine::commands::status_page::Public>>,
    /// The instance status page as computed (#803): one entry, 30
    /// seconds, cleared when its settings or any project's page settings
    /// change.
    pub(crate) instance_status: Bounded<
        (),
        std::sync::Arc<openlens_engine::commands::instance_status_page::InstancePublic>,
    >,
    /// The uptime checks running now (#1158).
    pub(crate) probes: crate::probes::Probes,
    /// The minutes' alert passes, one at a time.
    pub(crate) alert_passes: crate::alerts::Passes,
    /// Whether the server itself has a network (#1162).
    pub(crate) network: crate::network::Network,
    /// When "disk almost full" was last logged.
    pub(crate) disk_logged: Mutex<Option<Instant>>,
    /// The last try of the scheduled backup, also kept in the store: this
    /// one holds when the store takes no write (a full disk).
    pub(crate) backup_tried: Mutex<Option<chrono::DateTime<chrono::Utc>>>,
    /// A backup runs now.
    pub(crate) backup_running: std::sync::atomic::AtomicBool,
    /// What an admin asked of the S3 destination (#1227).
    pub(crate) s3_asked: Mutex<crate::s3_asked::Asked>,
    /// Cookieless mode: visitor → (session id, last seen, Unix s).
    pub(crate) cookieless: Bounded<String, (String, i64)>,
    /// The keys of agents that sign their requests (#1094), per host of
    /// their key directory (6 hours).
    pub(crate) agent_keys: Bounded<String, std::sync::Arc<Vec<crate::signed_agent::Key>>>,
    /// The hosts whose key directory could not be read just now (5 minutes).
    pub(crate) agent_misses: Bounded<String, ()>,
    /// Key directories read, per client address and for the whole server
    /// (#1094).
    pub(crate) agent_fetches: Mutex<crate::capture::Buckets>,
    /// Icons being fetched now.
    pub(crate) icons_in_flight: Bounded<String, ()>,
    /// OIDC: the provider's endpoints per issuer (an hour).
    pub(crate) oidc: Bounded<String, crate::oidc::Discovery>,
    /// Rendered share-link pages (5 minutes).
    pub(crate) share_pages: Bounded<String, String>,
    /// Login emails: sends in the last hour, and per address the last one.
    pub(crate) login_emails: Bounded<String, Vec<Instant>>,
    /// Environment host rules per project (a minute; cleared on change).
    pub(crate) env_rules: Bounded<String, std::sync::Arc<crate::environments::ProjectEnv>>,
    /// What ingestion knows of each project's host allow-list (#485):
    /// when a listed host last sent events, and the events dropped. Kept
    /// while batches arrive; eight idle days and it is read again.
    pub(crate) env_allow: Bounded<String, openlens_engine::environments::AllowState>,
    /// Projects whose environment upgrade seed is running now.
    pub(crate) env_seeding: Bounded<String, ()>,
    /// Hosts stored as `unknown` per project over 30 days (#802), for
    /// the environment selector (a minute; cleared on a rule change or a
    /// re-labelling).
    pub(crate) env_unknown: Bounded<String, std::sync::Arc<Vec<String>>>,
    /// The last two probes of each monitored environment (#410), keyed
    /// `project|env`.
    pub(crate) env_checks: Bounded<String, Vec<bool>>,
    /// Replay rate per project (#327): counted at most once a day.
    pub(crate) replay_rates: Bounded<String, crate::replay::RateEntry>,
    /// Projects whose identity backfill (#450) ran or is running.
    pub(crate) identity_checked: Bounded<String, ()>,
    /// Release name per build fingerprint (#495), keyed `project|env|build`.
    pub(crate) release_builds: Bounded<String, String>,
    /// Project days that recorded all the new fingerprints they may (#495),
    /// keyed `project|day`.
    pub(crate) release_days_full: Bounded<String, ()>,
    /// Projects known to have a release in their events (#834): what
    /// spares ingestion a metadata read per batch.
    pub(crate) release_seen: Bounded<String, ()>,
    /// Projects known to have anonymous people who are signed in (D-295),
    /// for the same reason.
    pub(crate) anonymous_users_seen: Bounded<String, ()>,
    /// The releases whose events reached the files, by a key of their
    /// project, environment and name (a day): one that is not here is new
    /// (#1199, D-266).
    pub(crate) releases_landed: Bounded<u64, ()>,
    /// Long boards computed in the background (#515), each private to
    /// whoever started it; finished ones kept an hour.
    pub(crate) board_jobs: crate::board_jobs::BoardJobs,
    /// OTLP cumulative histograms (#605, D-085): the last point of each
    /// series, keyed by a hash of project, resource, attributes and start
    /// time; the least recently updated go first.
    pub(crate) otlp_series: Bounded<String, crate::otlp::Last>,
    /// When the server started or last forgot an OTLP series (Unix ns): a
    /// series first seen that started before may have been counted.
    pub(crate) otlp_forgot: std::sync::atomic::AtomicU64,
    /// What the disk holds per project (#606, D-088), and when it was
    /// measured: measured again at most hourly, by the maintenance pass.
    pub(crate) capacity: Mutex<Option<(Instant, openlens_engine::capacity::Usage)>>,
    /// The route-stats window in force, seconds (#628, D-091): derived
    /// after each measurement, read by every capture response.
    pub(crate) stats_window: std::sync::atomic::AtomicU64,
    /// The handbook (#1081, D-174): every feature's health per project,
    /// environment and map version, read in the background (an hour).
    pub(crate) handbook: Bounded<String, std::sync::Arc<openlens_engine::handbook::Read>>,
    /// The decisions that wait for a person, per project, as last counted
    /// by a request that listed them (#1305): the menu's badge (a day).
    pub(crate) waiting: Bounded<String, usize>,
    /// The newest production release per project, as the last board computed
    /// knew it (#1306): a line of the palette (a day).
    pub(crate) latest_release: Bounded<String, String>,
    /// The handbook reads running now, so each starts once.
    pub(crate) handbook_reading: Bounded<String, ()>,
    /// The drafts of alert rules (#1375), per project and zone, read in the
    /// background (a week; they are read again after a day).
    pub(crate) rule_drafts:
        Bounded<String, std::sync::Arc<openlens_engine::commands::rules::Suggested>>,
    /// The projects whose drafts are being read now, and since when: one
    /// read at a time.
    pub(crate) rule_drafts_reading: Bounded<String, Instant>,
    /// Held while an export's rows are in memory, until they are sent: one
    /// export at a time ([`crate::api::export_turn`]).
    pub(crate) exports: std::sync::Arc<tokio::sync::Mutex<()>>,
    /// Held by the erasure of a person that runs: one at a time, each reads
    /// every day of its project ([`crate::privacy`]).
    pub(crate) erasures: std::sync::Arc<tokio::sync::Mutex<()>>,
    /// Per project, until when (Unix seconds) everyone forgotten is known to
    /// be out of the files, by the compaction pass. None after a start: a
    /// backup may have been put back.
    pub(crate) erased_until: Bounded<String, i64>,
    /// The MCP messages being answered now, at most
    /// [`crate::mcp_http::MAX_CALLS`].
    pub(crate) mcp_calls: std::sync::Arc<tokio::sync::Semaphore>,
    /// When an import last stored events in a day of a project (#1215,
    /// D-272), for the rollup passes. An hour is longer than any table takes.
    pub(crate) imported: Bounded<(String, chrono::NaiveDate), chrono::DateTime<chrono::Utc>>,
}

impl Default for Caches {
    fn default() -> Self {
        const MIN: Duration = Duration::from_secs(60);
        Self {
            ask_pending: Bounded::new(1_000, 30 * MIN),
            ask_rate: Bounded::new(10_000, 60 * MIN),
            ask_briefs: Bounded::new(1_000, 24 * 60 * MIN),
            ask_last_sent: Bounded::new(1_000, 7 * 24 * 60 * MIN),
            themes_last_sent: Bounded::new(1_000, 24 * 60 * MIN),
            themes_erasures: std::sync::atomic::AtomicU64::new(0),
            cohorts: Bounded::new(1_000, 30 * MIN),
            ip_buckets: Mutex::default(),
            key_buckets: Mutex::default(),
            hook_buckets: Mutex::default(),
            status_buckets: Mutex::default(),
            check_in_buckets: Mutex::default(),
            status_pages: Bounded::new(crate::status_page::CACHED, crate::status_page::TTL),
            instance_status: Bounded::new(1, crate::status_page::TTL),
            probes: crate::probes::Probes::default(),
            alert_passes: crate::alerts::Passes::default(),
            network: crate::network::Network::default(),
            disk_logged: Mutex::default(),
            backup_tried: Mutex::default(),
            backup_running: std::sync::atomic::AtomicBool::new(false),
            s3_asked: Mutex::default(),
            cookieless: Bounded::new(100_000, 30 * MIN),
            agent_keys: Bounded::new(256, 6 * 60 * MIN),
            agent_misses: Bounded::new(256, 5 * MIN),
            agent_fetches: Mutex::default(),
            icons_in_flight: Bounded::new(10_000, 5 * MIN),
            oidc: Bounded::new(16, 60 * MIN),
            share_pages: Bounded::new(1_000, 5 * MIN),
            login_emails: Bounded::new(10_000, 60 * MIN),
            env_rules: Bounded::new(10_000, MIN),
            env_allow: Bounded::new(10_000, 8 * 24 * 60 * MIN),
            env_seeding: Bounded::new(10_000, 10 * MIN),
            env_unknown: Bounded::new(10_000, MIN),
            env_checks: Bounded::new(10_000, 10 * MIN),
            replay_rates: Bounded::new(10_000, 25 * 60 * MIN),
            identity_checked: Bounded::new(10_000, 10 * MIN),
            release_builds: Bounded::new(10_000, 60 * MIN),
            release_days_full: Bounded::new(10_000, 10 * MIN),
            release_seen: Bounded::new(10_000, 60 * MIN),
            anonymous_users_seen: Bounded::new(10_000, 60 * MIN),
            releases_landed: Bounded::new(10_000, 24 * 60 * MIN),
            board_jobs: crate::board_jobs::BoardJobs::default(),
            otlp_series: Bounded::new(crate::otlp::SERIES_CAP, crate::otlp::SERIES_TTL),
            otlp_forgot: std::sync::atomic::AtomicU64::new(crate::otlp::now_ns()),
            capacity: Mutex::default(),
            stats_window: std::sync::atomic::AtomicU64::new(
                openlens_engine::capacity::window::DEFAULT_WINDOW_S.unsigned_abs(),
            ),
            handbook: Bounded::new(1_000, 60 * MIN),
            waiting: Bounded::new(1_000, 24 * 60 * MIN),
            latest_release: Bounded::new(1_000, 24 * 60 * MIN),
            handbook_reading: Bounded::new(1_000, 30 * MIN),
            rule_drafts: Bounded::new(100, 7 * 24 * 60 * MIN),
            rule_drafts_reading: Bounded::new(1_000, 30 * MIN),
            exports: std::sync::Arc::default(),
            erasures: std::sync::Arc::default(),
            erased_until: Bounded::new(10_000, 24 * 60 * MIN),
            mcp_calls: std::sync::Arc::new(tokio::sync::Semaphore::new(crate::mcp_http::MAX_CALLS)),
            imported: Bounded::new(10_000, 60 * MIN),
        }
    }
}

impl Caches {
    /// Drop what is kept about a deleted project, so that one created later
    /// under the same id starts from nothing.
    pub(crate) fn forget_project(&self, project: &str) {
        // The id alone, or the first part of a longer key.
        let its = |k: &String| {
            k.strip_prefix(project)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(['|', '\n']))
        };
        self.ask_briefs.remove_where(its);
        self.ask_last_sent.remove_where(its);
        self.themes_last_sent.remove_where(its);
        self.cohorts.remove_where(its);
        self.env_rules.remove_where(its);
        self.env_allow.remove_where(its);
        self.env_unknown.remove_where(its);
        self.env_checks.remove_where(its);
        self.replay_rates.remove_where(its);
        self.identity_checked.remove_where(its);
        self.release_builds.remove_where(its);
        self.release_days_full.remove_where(its);
        self.release_seen.remove_where(its);
        self.anonymous_users_seen.remove_where(its);
        self.handbook.remove_where(its);
        self.waiting.remove_where(its);
        self.latest_release.remove_where(its);
        self.forget_drafts(project);
        self.erased_until.remove_where(its);
        self.imported.remove_where(|(p, _)| p == project);
    }

    /// Claim the read of the drafts of `project`; none while one runs. A
    /// stuck one expires with its claim.
    pub(crate) fn claim_drafts(&self, project: &str) -> Option<Instant> {
        let (reading, key) = (&self.rule_drafts_reading, project.to_owned());
        // Looked at first: `update` makes an entry last longer.
        if reading.get(&key).is_some() {
            return None;
        }
        let now = Instant::now();
        reading.update(key, |running| match running {
            Some(at) => (Some(at), None),
            None => (Some(now), Some(now)),
        })?
    }

    /// End the read claimed with `claim` and keep what it says, unless the
    /// drafts of `project` were forgotten meanwhile.
    pub(crate) fn keep_drafts(
        &self,
        project: &str,
        claim: Instant,
        key: String,
        read: Option<std::sync::Arc<openlens_engine::commands::rules::Suggested>>,
    ) {
        if let Some(read) = read {
            self.rule_drafts.insert(key.clone(), read);
        }
        // Looked at last: whoever forgets them later drops them too.
        let project = project.to_owned();
        if self.rule_drafts_reading.get(&project) == Some(claim) {
            self.rule_drafts_reading.remove(&project);
        } else {
            self.rule_drafts.remove(&key);
        }
    }

    /// Events of `project` were erased, moved or imported, or it is deleted:
    /// drop its drafts, and those being read.
    pub(crate) fn forget_drafts(&self, project: &str) {
        self.rule_drafts_reading.remove(&project.to_owned());
        self.rule_drafts
            .remove_where(|k| k.split_once('\n').is_some_and(|(p, _)| p == project));
    }

    /// Entries per cache, for `/metrics`.
    pub(crate) fn sizes(&self) -> Vec<(&'static str, u64)> {
        let n = |x: usize| x as u64;
        let buckets = |m: &Mutex<crate::capture::Buckets>| m.lock().map_or(0, |b| b.len());
        vec![
            ("ask_pending", n(self.ask_pending.len())),
            ("ask_rate", n(self.ask_rate.len())),
            ("ask_briefs", n(self.ask_briefs.len())),
            ("ask_last_sent", n(self.ask_last_sent.len())),
            ("themes_last_sent", n(self.themes_last_sent.len())),
            ("cohorts", n(self.cohorts.len())),
            ("ip_buckets", n(buckets(&self.ip_buckets))),
            ("key_buckets", n(buckets(&self.key_buckets))),
            ("hook_buckets", n(buckets(&self.hook_buckets))),
            ("status_buckets", n(buckets(&self.status_buckets))),
            ("check_in_buckets", n(buckets(&self.check_in_buckets))),
            ("status_pages", n(self.status_pages.len())),
            ("instance_status", n(self.instance_status.len())),
            ("cookieless", n(self.cookieless.len())),
            ("agent_keys", n(self.agent_keys.len())),
            ("agent_misses", n(self.agent_misses.len())),
            ("icons_in_flight", n(self.icons_in_flight.len())),
            ("oidc", n(self.oidc.len())),
            ("share_pages", n(self.share_pages.len())),
            ("login_emails", n(self.login_emails.len())),
            ("env_rules", n(self.env_rules.len())),
            ("env_allow", n(self.env_allow.len())),
            ("env_unknown", n(self.env_unknown.len())),
            ("env_checks", n(self.env_checks.len())),
            ("replay_rates", n(self.replay_rates.len())),
            ("release_builds", n(self.release_builds.len())),
            ("release_seen", n(self.release_seen.len())),
            ("anonymous_users_seen", n(self.anonymous_users_seen.len())),
            ("releases_landed", n(self.releases_landed.len())),
            ("board_jobs", n(self.board_jobs.len())),
            ("otlp_series", n(self.otlp_series.len())),
            ("handbook", n(self.handbook.len())),
            ("waiting", n(self.waiting.len())),
            ("latest_release", n(self.latest_release.len())),
            ("handbook_reading", n(self.handbook_reading.len())),
            ("rule_drafts", n(self.rule_drafts.len())),
            ("rule_drafts_reading", n(self.rule_drafts_reading.len())),
            ("imported", n(self.imported.len())),
        ]
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{Bounded, Caches};

    #[test]
    fn a_bounded_cache_never_exceeds_its_capacity() {
        let c = Bounded::new(100, Duration::from_secs(60));
        for i in 0..10_000 {
            c.insert(i, i);
            assert!(c.len() <= 100);
        }
        assert_eq!(c.get(&9_999), Some(9_999), "the newest stay");
        assert_eq!(c.get(&0), None, "the oldest went first");
        // One key re-inserted many times keeps the queue short too.
        for _ in 0..10_000 {
            c.insert(5, 5);
        }
        assert!(c.inner.lock().unwrap().order.len() <= 2 * 100 + 16);
    }

    /// Drafts read before an erasure, an import or a deletion never come
    /// back, even when their read ends later.
    #[test]
    fn drafts_forgotten_while_they_are_read_are_not_kept() {
        let c = Caches::default();
        let key = |p: &str| format!("{p}\nUTC");
        let (p, other) = (c.claim_drafts("p").unwrap(), c.claim_drafts("p2").unwrap());
        assert!(c.claim_drafts("p").is_none(), "one read at a time");
        c.forget_drafts("p");
        c.keep_drafts("p", p, key("p"), Some(Default::default()));
        c.keep_drafts("p2", other, key("p2"), Some(Default::default()));
        assert!(c.rule_drafts.get(&key("p")).is_none());
        assert!(c.rule_drafts.get(&key("p2")).is_some());
        // The next read is kept, until the project is deleted.
        let again = c.claim_drafts("p").unwrap();
        c.keep_drafts("p", again, key("p"), Some(Default::default()));
        assert!(c.rule_drafts.get(&key("p")).is_some());
        c.forget_project("p");
        assert!(c.rule_drafts.get(&key("p")).is_none());
        // One that failed keeps nothing and lets the next one start.
        let failed = c.claim_drafts("p2").unwrap();
        c.keep_drafts("p2", failed, key("p2"), None);
        assert!(
            c.rule_drafts.get(&key("p2")).is_some(),
            "the last ones stay"
        );
        assert!(c.claim_drafts("p2").is_some());
    }

    #[test]
    fn expired_entries_are_never_returned() {
        let c = Bounded::new(10, Duration::from_millis(30));
        c.insert("k", 1);
        assert_eq!(c.get(&"k"), Some(1));
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(c.get(&"k"), None);
        assert_eq!(c.update("k", |old| (old.map(|v| v + 1), ())), Some(()));
        assert_eq!(c.get(&"k"), None, "an expired value is not carried over");
    }
}
