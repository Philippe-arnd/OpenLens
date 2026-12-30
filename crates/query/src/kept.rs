//! Results kept for longer than one board (#1199, D-266): what covers a
//! month or more costs the most to read and moves the least, so it is not
//! computed again with every board.
//!
//! One store per data root, shared by every copy of its engine: an erasure
//! has one place to empty ([`Kept::forget`]).

use std::any::Any;
use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};

/// Results kept at most, all projects together. The project that has the
/// most of them makes room ([`Kept::to_drop`]).
const CAPACITY: usize = 1_024;

tokio::task_local! {
    /// For how long the queries of the result computed here ran, in
    /// microseconds.
    static RAN: Arc<AtomicU64>;
}

/// A query of the result computed here ran for `d`, without its wait for a
/// slot: behind the thirty queries of a board, a light result would look
/// like a heavy one.
pub fn ran_for(d: Duration) {
    let micros = u64::try_from(d.as_micros()).unwrap_or(u64::MAX);
    // Most queries are not for a result to keep: nobody counts them.
    let _ = RAN.try_with(|ran| ran.fetch_add(micros, Ordering::Relaxed));
}

/// `work`, and for how long its queries ran, without their wait for a slot
/// nor the queries of the results it had computed to keep ([`Kept::get`]).
pub async fn timed<F: Future>(work: F) -> (F::Output, Duration) {
    let ran = Arc::<AtomicU64>::default();
    let out = RAN.scope(ran.clone(), work).await;
    (out, Duration::from_micros(ran.load(Ordering::Relaxed)))
}

/// `query`, to run on another task, counted for the result computed on this
/// one.
pub(crate) fn counted<F: Future>(query: F) -> impl Future<Output = F::Output> {
    RAN.scope(RAN.try_with(Arc::clone).unwrap_or_default(), query)
}

/// A result, and when it was computed.
#[derive(Debug, Clone)]
pub struct Dated<T> {
    /// The result.
    pub value: T,
    /// When its computation started: later events are not in it.
    pub at: DateTime<Utc>,
}

/// A kept result, of the type its name stands for.
struct Held {
    value: Box<dyn Any + Send + Sync>,
    at: DateTime<Utc>,
    /// When it was put here, and for how long it is given.
    since: Instant,
    keep: Duration,
}

impl Held {
    /// Whether it is still given to who asks for it.
    fn given(&self) -> bool {
        self.since.elapsed() < self.keep
    }
}

/// The place of one result. Whoever asks for it while it is computed waits
/// instead of computing it too, but for a page when the server's own work
/// computes it (D-310): that work can wait minutes for its turn.
#[derive(Default)]
struct Slot {
    held: Mutex<Option<Held>>,
    /// When the computation under way started.
    started: Mutex<Option<DateTime<Utc>>>,
    /// Locked while a page computes the result.
    page: tokio::sync::Mutex<()>,
    /// Locked while the server's own work does.
    behind: tokio::sync::Mutex<()>,
}

impl Slot {
    /// The result, when it is still given.
    fn given<T: Clone + 'static>(&self) -> Option<Dated<T>> {
        let held = self.held.lock().ok()?;
        let held = held.as_ref().filter(|h| h.given())?;
        let value = held.value.downcast_ref::<T>()?.clone();
        Some(Dated { value, at: held.at })
    }

    /// Keep `new`, unless a page and the server's own work computed the
    /// result at the same time and the other one is already given.
    fn keep(&self, new: Held) {
        if let Ok(mut held) = self.held.lock()
            && !held.as_ref().is_some_and(Held::given)
        {
            *held = Some(new);
        }
    }
}

/// Says that a slot's result is being computed, for as long as it lives: a
/// computation that fails or is dropped ends too.
struct UnderWay<'a>(&'a Slot);

impl<'a> UnderWay<'a> {
    fn since(slot: &'a Slot, at: DateTime<Utc>) -> Self {
        if let Ok(mut started) = slot.started.lock() {
            *started = Some(at);
        }
        Self(slot)
    }
}

impl Drop for UnderWay<'_> {
    fn drop(&mut self) {
        if let Ok(mut started) = self.0.started.lock() {
            *started = None;
        }
    }
}

/// The project, the name of the result and what else it depends on.
type Key = (String, &'static str, String);

/// The slots, each with the time it was last asked for.
type Slots = HashMap<Key, (Instant, Arc<Slot>)>;

/// The results kept for one data root, shared by every copy.
#[derive(Clone, Default)]
pub struct Kept {
    slots: Arc<Mutex<Slots>>,
    /// When each project was last forgotten ([`Kept::forget`]).
    forgotten: Arc<Mutex<HashMap<String, DateTime<Utc>>>>,
    /// Whether this copy is that of the server's own work.
    background: bool,
}

impl std::fmt::Debug for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kept")
            .field("results", &self.slots.lock().map_or(0, |m| m.len()))
            .finish()
    }
}

impl Kept {
    /// The same results, for the work that no page waits for
    /// ([`crate::QueryEngine::behind_pages`]).
    pub(crate) fn behind_pages(&self) -> Self {
        Self {
            background: true,
            ..self.clone()
        }
    }

    /// The result `what` of `project` for `key`: the kept one, else that of
    /// `compute`, then kept for as long as `keep` says, given the time its
    /// queries ran. A failure is not kept.
    ///
    /// Computed once for all who ask at the same time, but a page does not
    /// wait for the server's own work: it computes the result too (D-310).
    ///
    /// # Errors
    /// Those of `compute`.
    pub async fn get<T, E>(
        &self,
        project: &str,
        what: &'static str,
        key: String,
        keep: impl FnOnce(Duration) -> Duration,
        compute: impl Future<Output = Result<T, E>>,
    ) -> Result<Dated<T>, E>
    where
        T: Clone + Send + Sync + 'static,
    {
        let slot = self.slot((project.to_owned(), what, key));
        let _turn = if self.background {
            let turn = slot.behind.lock().await;
            // The one that a page computes is good here too.
            drop(slot.page.lock().await);
            turn
        } else {
            slot.page.lock().await
        };
        if let Some(kept) = slot.given() {
            return Ok(kept);
        }
        let (at, ran) = (Utc::now(), Arc::<AtomicU64>::default());
        let _under_way = UnderWay::since(&slot, at);
        let value = RAN.scope(ran.clone(), compute).await?;
        slot.keep(Held {
            value: Box::new(value.clone()),
            at,
            since: Instant::now(),
            keep: keep(Duration::from_micros(ran.load(Ordering::Relaxed))),
        });
        Ok(Dated { value, at })
    }

    /// The result `what` of `project` for `key` when it is kept: nothing is
    /// computed, nor waited for. For a page that says that a long result is
    /// on its way.
    pub fn peek<T: Clone + 'static>(
        &self,
        project: &str,
        what: &'static str,
        key: String,
    ) -> Option<Dated<T>> {
        let mut slots = self.slots.lock().ok()?;
        let (asked, slot) = slots.get_mut(&(project.to_owned(), what, key))?;
        *asked = Instant::now();
        slot.given()
    }

    /// Since when the result `what` of `project` for `key` is being computed;
    /// none when it is not.
    pub fn under_way(
        &self,
        project: &str,
        what: &'static str,
        key: String,
    ) -> Option<DateTime<Utc>> {
        let slots = self.slots.lock().ok()?;
        let (_, slot) = slots.get(&(project.to_owned(), what, key))?;
        let started = slot.started.lock().ok()?;
        *started
    }

    /// Events of `project` were erased, moved to another environment or
    /// imported into past days: nothing computed before now is given again,
    /// even by a computation that ends later.
    pub fn forget(&self, project: &str) {
        // First, or a computation that starts in between would not see it.
        if let Ok(mut forgotten) = self.forgotten.lock() {
            forgotten.insert(project.to_owned(), Utc::now());
        }
        // A computation under way holds a slot that nobody can find again.
        self.retain(|(p, ..)| p != project);
    }

    /// Whether `project` was forgotten since `then`. Forgetting comes with
    /// the loss of daily tables: a result made from what was read before,
    /// such as the list of the days that have one, counts nobody on these
    /// days. It must not be kept, also when its own computation starts later.
    pub fn forgotten_since(&self, project: &str, then: DateTime<Utc>) -> bool {
        let forgotten = self.forgotten.lock();
        forgotten.map_or(true, |f| f.get(project).is_some_and(|at| *at >= then))
    }

    /// Compute `what` again the next time it is asked for in `project`.
    pub fn renew(&self, project: &str, what: &str) {
        self.retain(|(p, w, _)| p != project || *w != what);
    }

    fn retain(&self, stays: impl Fn(&Key) -> bool) {
        if let Ok(mut slots) = self.slots.lock() {
            slots.retain(|key, _| stays(key));
        }
    }

    /// The slot of `key`, made when missing. A poisoned lock gives one of
    /// its own: the result is computed again, and shared with nobody.
    fn slot(&self, key: Key) -> Arc<Slot> {
        let Ok(mut slots) = self.slots.lock() else {
            return Arc::default();
        };
        if !slots.contains_key(&key) {
            // What is not given any more only holds memory. One that is being
            // computed, or read, is in use.
            slots.retain(|_, (_, slot)| {
                let held = slot.held.lock();
                Arc::strong_count(slot) > 1
                    || held.is_ok_and(|held| held.as_ref().is_some_and(Held::given))
            });
        }
        if slots.len() >= CAPACITY
            && !slots.contains_key(&key)
            && let Some(dropped) = Self::to_drop(&slots, &key.0)
        {
            slots.remove(&dropped);
        }
        let (asked, slot) = slots
            .entry(key)
            .or_insert_with(|| (Instant::now(), Arc::default()));
        *asked = Instant::now();
        slot.clone()
    }

    /// What makes room for one more result of `project` in full `slots`: of
    /// the project that has the most then, the least recently asked for.
    ///
    /// Each filter of a board has its own results, so one reader who asks for
    /// many of them fills the store. It costs them the results of their own
    /// project, not those of the others (#1227).
    fn to_drop(slots: &Slots, project: &str) -> Option<Key> {
        let mut shares: HashMap<&str, usize> = HashMap::from([(project, 1)]);
        for (project, ..) in slots.keys() {
            *shares.entry(project.as_str()).or_default() += 1;
        }
        let most = shares.values().copied().max()?;
        slots
            .iter()
            .filter(|((project, ..), _)| shares.get(project.as_str()) == Some(&most))
            .min_by_key(|(_, (asked, _))| *asked)
            .map(|(key, _)| key.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: Duration = Duration::from_secs(3_600);

    /// `n` under one name in `project`, kept for `keep`: the kept number
    /// when there is one.
    async fn ask(kept: &Kept, project: &str, keep: Duration, n: i64) -> i64 {
        kept.get(project, "n", String::new(), |_| keep, async {
            Ok::<_, ()>(n)
        })
        .await
        .unwrap()
        .value
    }

    #[tokio::test]
    async fn a_result_is_given_again_for_as_long_as_it_is_kept() {
        let kept = Kept::default();
        let peek = |project: &str| kept.peek::<i64>(project, "n", String::new());
        assert!(peek("p").is_none(), "looking computes nothing");
        assert_eq!(ask(&kept, "p", HOUR, 1).await, 1);
        assert_eq!(peek("p").map(|d| d.value), Some(1));
        assert_eq!(ask(&kept, "p", HOUR, 2).await, 1, "kept");
        assert_eq!(ask(&kept, "q", HOUR, 3).await, 3, "another project's");
        let other = kept
            .get("p", "n", "role=admin".into(), |_| HOUR, async {
                Ok::<_, ()>(4_i64)
            })
            .await
            .unwrap();
        assert_eq!(other.value, 4, "it depends on something else");

        // One not worth keeping is computed each time.
        assert_eq!(ask(&kept, "light", Duration::ZERO, 1).await, 1);
        assert_eq!(ask(&kept, "light", Duration::ZERO, 2).await, 2);
    }

    #[tokio::test]
    async fn a_result_says_since_when_it_is_computed_until_it_ends() {
        let kept = Kept::default();
        let since = || kept.under_way("p", "n", String::new());
        assert!(since().is_none());
        for end in [Err(()), Ok(1_i64)] {
            let seen = async {
                assert!(since().is_some());
                end
            };
            let got = kept.get("p", "n", String::new(), |_| HOUR, seen).await;
            assert_eq!(got.map(|d| d.value), end);
            assert!(since().is_none(), "over, whatever its end");
        }
    }

    #[tokio::test]
    async fn a_result_says_when_it_was_computed_and_a_failure_is_not_kept() {
        let kept = Kept::default();
        let get = async |r: Result<i64, &'static str>| {
            kept.get("p", "n", String::new(), |_| HOUR, async { r })
                .await
        };
        assert_eq!(get(Err("no memory")).await.unwrap_err(), "no memory");
        let first = get(Ok(1)).await.unwrap();
        let again = get(Ok(2)).await.unwrap();
        assert_eq!((again.value, again.at), (1, first.at));
    }

    /// D-266: a result costs the time its queries ran. A light one that
    /// waited behind the queries of a board is still light.
    #[tokio::test]
    async fn the_wait_for_a_slot_is_no_part_of_what_a_result_costs() {
        const BUSY: Duration = Duration::from_millis(300);
        let dir = tempfile::tempdir().unwrap();
        let q = crate::QueryEngine::new(dir.path(), crate::Limits::default());
        let asked = Instant::now();
        let others = q.slots.acquire_many(q.hot_slots).await.unwrap();
        let others = async {
            tokio::time::sleep(BUSY).await;
            drop(others);
        };
        let mut cost = Duration::ZERO;
        let keep = |ran| {
            cost = ran;
            Duration::ZERO
        };
        let query = q.sql("p", "SELECT 1 AS n");
        let light = q.kept().get("p", "n", String::new(), keep, query);
        let (light, ()) = futures::join!(light, others);
        light.unwrap();
        assert!(cost > Duration::ZERO, "its query ran");
        assert!(cost + BUSY <= asked.elapsed(), "{cost:?}");
    }

    /// Whoever asks for a result being computed waits for it.
    #[tokio::test]
    async fn a_result_is_computed_once_for_all_who_ask_at_the_same_time() {
        let kept = Kept::default();
        let runs = std::sync::atomic::AtomicU64::new(0);
        let one = || {
            kept.get("p", "n", String::new(), |_| HOUR, async {
                runs.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                tokio::task::yield_now().await;
                Ok::<_, ()>(1_i64)
            })
        };
        let (a, b) = futures::join!(one(), one());
        assert_eq!((a.unwrap().value, b.unwrap().value), (1, 1));
        assert_eq!(runs.into_inner(), 1);
    }

    /// D-310: a page does not wait for a result that the server's own work is
    /// computing, which can itself wait long for its turn. Whoever asks after
    /// both computes nothing.
    #[tokio::test]
    async fn a_page_never_waits_for_a_background_computation() {
        let kept = Kept::default();
        let jobs = kept.behind_pages();
        let (page_done, turn) = tokio::sync::oneshot::channel::<()>();
        let job = jobs.get("p", "n", String::new(), |_| HOUR, async {
            turn.await.unwrap();
            Ok::<_, ()>(1_i64)
        });
        let page = async {
            let n = ask(&kept, "p", HOUR, 2).await;
            page_done.send(()).unwrap();
            n
        };
        let both = async { futures::join!(job, page) };
        let both = tokio::time::timeout(Duration::from_secs(30), both).await;
        let (job, page) = both.unwrap();
        assert_eq!((job.unwrap().value, page), (1, 2));
        assert_eq!(ask(&kept, "p", HOUR, 3).await, 2);
        assert_eq!(ask(&jobs, "p", HOUR, 4).await, 2);
    }

    /// The server's own work waits for a page's computation, and gives the
    /// pages what it computed itself.
    #[tokio::test]
    async fn a_page_and_the_background_give_each_other_their_results() {
        let kept = Kept::default();
        let jobs = kept.behind_pages();
        let page = kept.get("p", "n", String::new(), |_| HOUR, async {
            tokio::task::yield_now().await;
            Ok::<_, ()>(1_i64)
        });
        let (page, job) = futures::join!(page, ask(&jobs, "p", HOUR, 2));
        assert_eq!((page.unwrap().value, job), (1, 1));
        assert_eq!(ask(&jobs, "q", HOUR, 3).await, 3);
        assert_eq!(ask(&kept, "q", HOUR, 4).await, 3);
    }

    /// D-266: an erasure empties what is kept at once, and what was being
    /// computed when it came is not kept.
    #[tokio::test]
    async fn an_erasure_leaves_nothing_computed_before_it() {
        let kept = Kept::default();
        ask(&kept, "p", HOUR, 1).await;
        ask(&kept, "q", HOUR, 1).await;
        kept.forget("p");
        assert_eq!(ask(&kept, "p", HOUR, 2).await, 2);
        assert_eq!(ask(&kept, "q", HOUR, 2).await, 1, "the other project's");

        kept.forget("p");
        let during = kept.get("p", "n", String::new(), |_| HOUR, async {
            // It has read the events, then they are erased.
            kept.forget("p");
            Ok::<_, ()>(3_i64)
        });
        assert_eq!(during.await.unwrap().value, 3);
        assert_eq!(ask(&kept, "p", HOUR, 4).await, 4);
    }

    #[tokio::test]
    async fn one_result_is_renewed_without_the_others() {
        let kept = Kept::default();
        let get = async |what: &'static str, n: i64| {
            kept.get("p", what, String::new(), |_| HOUR, async { Ok::<_, ()>(n) })
                .await
                .unwrap()
                .value
        };
        assert_eq!((get("a", 1).await, get("b", 1).await), (1, 1));
        kept.renew("p", "a");
        assert_eq!((get("a", 2).await, get("b", 2).await), (2, 1));
    }

    /// A result of a past hour, day or release is under a key that nobody
    /// asks for again.
    #[tokio::test]
    async fn a_result_that_is_not_given_any_more_is_dropped() {
        let kept = Kept::default();
        ask(&kept, "over", Duration::ZERO, 1).await;
        ask(&kept, "p", HOUR, 1).await;
        let during = kept.get("slow", "n", String::new(), |_| HOUR, async {
            ask(&kept, "new", HOUR, 1).await;
            Ok::<_, ()>(1_i64)
        });
        during.await.unwrap();
        let mut left: Vec<String> = {
            let slots = kept.slots.lock().unwrap();
            slots.keys().map(|(project, ..)| project.clone()).collect()
        };
        left.sort();
        assert_eq!(left, ["new", "p", "slow"], "one being computed stays");
    }

    /// #1227: a reader who asks for one filter after the other pushes out
    /// what they asked for before, and nothing of the other projects.
    #[tokio::test]
    async fn a_project_that_fills_the_store_makes_room_itself() {
        let kept = Kept::default();
        for p in ["a", "b"] {
            ask(&kept, p, HOUR, 1).await;
        }
        let filtered = async |n: usize| {
            kept.get("busy", "n", format!("release={n}"), |_| HOUR, async {
                Ok::<_, ()>(n)
            })
            .await
            .unwrap();
        };
        for n in 0..2 * CAPACITY {
            filtered(n).await;
        }
        assert_eq!(kept.slots.lock().unwrap().len(), CAPACITY);
        assert_eq!(ask(&kept, "a", HOUR, 2).await, 1, "older than all of them");
        assert_eq!(ask(&kept, "b", HOUR, 2).await, 1);
        // Another project finds room, at the cost of the same one.
        ask(&kept, "c", HOUR, 1).await;
        let slots = kept.slots.lock().unwrap();
        let of = |project: &str| slots.keys().filter(|(p, ..)| p == project).count();
        assert_eq!((of("a"), of("b"), of("c")), (1, 1, 1));
        assert_eq!(of("busy"), CAPACITY - 3);
    }

    #[tokio::test]
    async fn the_least_recently_asked_for_makes_room() {
        let kept = Kept::default();
        for n in 0..CAPACITY {
            ask(&kept, &format!("p{n}"), HOUR, 1).await;
        }
        // The oldest is asked for again: the second one goes instead.
        ask(&kept, "p0", HOUR, 2).await;
        ask(&kept, "new", HOUR, 1).await;
        assert_eq!(kept.slots.lock().unwrap().len(), CAPACITY);
        assert_eq!(ask(&kept, "p0", HOUR, 3).await, 1);
        assert_eq!(ask(&kept, "p1", HOUR, 3).await, 3);
    }
}
