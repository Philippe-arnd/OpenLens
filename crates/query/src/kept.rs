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

/// Locked while the result is computed: whoever asks for it meanwhile waits
/// instead of computing it too.
type Slot = Arc<tokio::sync::Mutex<Option<Held>>>;

/// The project, the name of the result and what else it depends on.
type Key = (String, &'static str, String);

/// The results kept for one data root. Each slot goes with the time it was
/// last asked for.
#[derive(Default)]
pub struct Kept {
    slots: Mutex<HashMap<Key, (Instant, Slot)>>,
    /// When each project was last forgotten ([`Kept::forget`]).
    forgotten: Mutex<HashMap<String, DateTime<Utc>>>,
}

impl std::fmt::Debug for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kept")
            .field("results", &self.slots.lock().map_or(0, |m| m.len()))
            .finish()
    }
}

impl Kept {
    /// The result `what` of `project` for `key`: the kept one, else that of
    /// `compute`, then kept for as long as `keep` says, given the time its
    /// queries ran. A failure is not kept.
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
        let mut held = slot.lock().await;
        if let Some(h) = held.as_ref().filter(|h| h.given())
            && let Some(value) = h.value.downcast_ref::<T>()
        {
            return Ok(Dated {
                value: value.clone(),
                at: h.at,
            });
        }
        let (at, ran) = (Utc::now(), Arc::<AtomicU64>::default());
        let value = RAN.scope(ran.clone(), compute).await?;
        *held = Some(Held {
            value: Box::new(value.clone()),
            at,
            since: Instant::now(),
            keep: keep(Duration::from_micros(ran.load(Ordering::Relaxed))),
        });
        Ok(Dated { value, at })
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
    fn slot(&self, key: Key) -> Slot {
        let Ok(mut slots) = self.slots.lock() else {
            return Slot::default();
        };
        if !slots.contains_key(&key) {
            // What is not given any more only holds memory. One that is being
            // computed, or read, is in use.
            slots.retain(|_, (_, slot)| {
                Arc::strong_count(slot) > 1
                    || slot
                        .try_lock()
                        .is_ok_and(|held| held.as_ref().is_some_and(Held::given))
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
            .or_insert_with(|| (Instant::now(), Slot::default()));
        *asked = Instant::now();
        slot.clone()
    }

    /// What makes room for one more result of `project` in full `slots`: of
    /// the project that has the most then, the least recently asked for.
    ///
    /// Each filter of a board has its own results, so one reader who asks for
    /// many of them fills the store. It costs them the results of their own
    /// project, not those of the others (#1227).
    fn to_drop(slots: &HashMap<Key, (Instant, Slot)>, project: &str) -> Option<Key> {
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
        assert_eq!(ask(&kept, "p", HOUR, 1).await, 1);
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
