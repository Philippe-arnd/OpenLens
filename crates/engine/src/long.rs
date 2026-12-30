//! The long numbers of a board (#1199, D-266): the users of the month, the
//! known ones, the anonymous traffic, the revenue, the accounts, the states
//! of the releases. On a large app they cost the most to read and move the
//! least, so they are not read again with every board: each is kept 100
//! times as long as its queries ran, one hour at most, and the board says
//! when they were counted.

use std::future::Future;
use std::sync::Mutex;
use std::time::Duration;

use chrono::{DateTime, Utc};
use openlens_query::QueryEngine;

use crate::releases::Traffic;
use crate::{Filters, Window, any_person};

/// How many times as long as it took to read a number is kept: reading it
/// takes at most a hundredth of the time.
const TIMES: u32 = 100;
/// The longest it is kept.
const MOST: Duration = Duration::from_secs(3_600);
/// How often new data lands. A number that would be kept no longer is read
/// with every board, as the others are: a small app sees no difference.
const LANDS: Duration = Duration::from_secs(10);

/// The name the releases are kept under.
const RELEASES: &str = "releases";

/// Events came in for a release that `project` did not have: the next board
/// reads its releases again, however long they had left (D-266).
pub fn new_release(q: &QueryEngine, project: &str) {
    q.kept().renew(project, RELEASES);
}

/// How long a number whose queries ran for `took` is kept.
pub(crate) fn keep(took: Duration) -> Duration {
    let keep = took.saturating_mul(TIMES);
    if keep <= LANDS {
        Duration::ZERO
    } else {
        keep.min(MOST)
    }
}

/// Reads the long numbers of one board, and notes when they were counted.
pub struct Long<'a> {
    q: &'a QueryEngine,
    project: &'a str,
    /// The filters, and what they mean: the map and who counts as a user.
    filters: Filters,
    means: String,
    /// Before the board read anything, the days that have a daily table
    /// included.
    began: DateTime<Utc>,
    oldest: Mutex<Option<DateTime<Utc>>>,
    /// For how long the queries of those counted with this board ran.
    counted: Mutex<Duration>,
}

impl<'a> Long<'a> {
    /// Those of `project` for the filters `f` and the map version `version`.
    pub async fn of(
        q: &'a QueryEngine,
        project: &'a str,
        f: &Filters,
        version: Option<i64>,
    ) -> Self {
        // The first person identified changes who is a user (D-191). Should
        // it not be known, the board fails on the same question.
        let anyone = any_person(q, project).await.ok();
        Self {
            q,
            project,
            filters: f.clone(),
            means: format!("{version:?} {anyone:?}"),
            began: Utc::now(),
            oldest: Mutex::default(),
            counted: Mutex::default(),
        }
    }

    /// The number `what`, which covers the same days whatever the board's
    /// window and zone: boards that differ by these alone share it.
    ///
    /// # Errors
    /// Those of `compute`.
    pub async fn read<T, E>(
        &self,
        what: &'static str,
        compute: impl Future<Output = Result<T, E>>,
    ) -> Result<T, E>
    where
        T: Clone + Send + Sync + 'static,
    {
        let any_window = Filters {
            window: Window::Fixed,
            tz: String::new(),
            ..self.filters.clone()
        };
        self.kept(what, &any_window, Box::pin(compute)).await
    }

    /// [`Self::read`] for a number that covers the board's own window.
    ///
    /// # Errors
    /// Those of `compute`.
    pub async fn read_window<T, E>(
        &self,
        what: &'static str,
        compute: impl Future<Output = Result<T, E>>,
    ) -> Result<T, E>
    where
        T: Clone + Send + Sync + 'static,
    {
        self.kept(what, &self.filters, Box::pin(compute)).await
    }

    /// What the stored events say of the releases of `environment`, days and
    /// times in `tz`. No filter of the board changes it: every board of the
    /// environment shares it.
    ///
    /// # Errors
    /// Those of [`crate::releases::traffic`].
    pub(crate) async fn releases(&self, environment: &str, tz: &str) -> crate::Result<Traffic> {
        let of = Filters {
            environment: environment.to_owned(),
            tz: tz.to_owned(),
            ..Filters::default()
        };
        let read = crate::releases::traffic(self.q, self.project, tz, Some(environment));
        self.kept(RELEASES, &of, Box::pin(read)).await
    }

    async fn kept<T, E>(
        &self,
        what: &'static str,
        f: &Filters,
        compute: impl Future<Output = Result<T, E>>,
    ) -> Result<T, E>
    where
        T: Clone + Send + Sync + 'static,
    {
        let key = format!("{f:?} {}", self.means);
        let kept = self.q.kept();
        let how_long = |took| {
            let on = self.q.keeps_long() && !kept.forgotten_since(self.project, self.began);
            let how_long = if on { keep(took) } else { Duration::ZERO };
            if !how_long.is_zero()
                && let Ok(mut counted) = self.counted.lock()
            {
                *counted = counted.saturating_add(took);
            }
            how_long
        };
        let d = kept.get(self.project, what, key, how_long, compute).await?;
        if d.at < self.began
            && let Ok(mut oldest) = self.oldest.lock()
        {
            *oldest = Some(oldest.map_or(d.at, |o| o.min(d.at)));
        }
        Ok(d.value)
    }

    /// For how long the queries of the numbers counted with this board ran,
    /// of those that the next boards will not count again (D-360).
    #[must_use]
    pub fn counted(&self) -> Duration {
        self.counted.lock().map_or(Duration::ZERO, |c| *c)
    }

    /// When the oldest of the numbers read so far was counted, among those
    /// counted before this board; none when they all are from now.
    #[must_use]
    pub fn oldest(&self) -> Option<DateTime<Utc>> {
        self.oldest.lock().ok().and_then(|o| *o)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// D-266: a light number is read with every board, a heavy one takes at
    /// most a hundredth of the time, and none is older than an hour.
    #[test]
    fn a_number_is_kept_in_proportion_to_what_it_costs() {
        let secs = Duration::from_secs;
        assert_eq!(keep(Duration::from_millis(100)), Duration::ZERO);
        assert_eq!(keep(Duration::from_millis(500)), secs(50));
        assert_eq!(keep(secs(6)), secs(600));
        assert_eq!(keep(secs(90)), secs(3_600));
        assert_eq!(keep(Duration::MAX), secs(3_600));
    }

    /// An import or an erasure takes daily tables away. A board that had
    /// read which days have theirs counts nobody on these days: it is
    /// computed again, and its numbers must not outlive it (D-272).
    #[tokio::test]
    async fn a_board_that_began_before_an_erasure_leaves_no_number() {
        let dir = tempfile::tempdir().unwrap();
        let limits = openlens_query::Limits::default();
        let q = QueryEngine::new(dir.path(), limits).keeping_long();
        let f = Filters::default();
        let board = || Long::of(&q, "p", &f, None);
        let users = async |board: &Long<'_>, n: i64| {
            let counted = async {
                openlens_query::ran_for(Duration::from_secs(5));
                Ok::<_, crate::EngineError>(n)
            };
            board.read("users", counted).await.unwrap()
        };
        let before = board().await;
        q.kept().forget("p");
        assert_eq!(users(&before, 1).await, 1);
        assert_eq!(users(&board().await, 2).await, 2, "nothing was kept");
        assert_eq!(users(&board().await, 3).await, 2, "kept");
        q.kept().forget("another");
        assert_eq!(users(&board().await, 4).await, 2, "not this project");
    }
}
