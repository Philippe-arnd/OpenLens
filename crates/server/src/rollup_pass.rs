//! What a rollup pass has to do, one table of it, and when to try again one
//! that failed (#1196, D-261).
//!
//! The tables of a closed day are computed and written one by one, so a
//! board asked for meanwhile waits for one table, and a table that fails
//! costs neither the others nor the following days. Between two tables a
//! day is partly rolled up. That is safe because every reader chooses its
//! closed days table by table (D-040): it takes a day from a table that has
//! it, and from the events otherwise.
//!
//! It also leaves a table made with another feature map than the one in
//! force. A pass makes those again once no day lacks a table (#1212, D-271),
//! or each change of the map would send the boards back to the events. With
//! them go the tables that some events of their day came after (#1215,
//! D-272): readers use these all the same, so once a day at most is enough.

use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::path::Path;

use chrono::{DateTime, NaiveDate, Utc};
use futures::FutureExt;
use openlens_storage::rollup;

use crate::rollup_write::{self, Outcome};
use crate::{AppState, imports};

/// The tables a pass has to compute for `project`, in the order to do them:
/// those that closed days lack ([`list`]), then those made with
/// another feature map than the one in force, or before some of their events
/// came ([`rollup::outdated`]). A day that an import is filling waits until
/// it is over. `None` when they cannot be told, which the log explains.
pub(crate) async fn to_do(
    state: &AppState,
    project: &str,
    now: DateTime<Utc>,
) -> Option<Vec<Table>> {
    let listed = match crate::read_map(state, project).await {
        Ok(map) => {
            let version = map.map(|(_, v)| v);
            let (root, id) = (state.data_dir.clone(), project.to_owned());
            // Not on an async worker: it opens files of every closed day.
            let list = move || list(&root, &id, now, version).map_err(|e| e.to_string());
            tokio::task::spawn_blocking(list)
                .await
                .unwrap_or_else(|err| Err(err.to_string()))
        }
        Err(err) => Err(err),
    };
    let mut tables = listed
        .inspect_err(|err| tracing::warn!(project, %err, "rollups: cannot list the tables"))
        .ok()?;
    tables.retain(|(day, _)| !imports::under_way(state, project, *day, now));
    Some(tables)
}

/// The tables that no page reads: they are for SQL queries, and for what
/// nothing could count again later (D-349).
const FOR_SQL: [&str; 5] = ["person_q", "metric_q", "click_q", "label_q", "scroll_q"];

/// [`to_do`], with the feature map `version` in force. Among the tables that
/// days lack, those that the pages read come first for all these days: after
/// an erasure, a page reads the events of each day until then (D-349). A day
/// about to lose its events is done whole, before the others.
fn list(
    root: &Path,
    project: &str,
    now: DateTime<Utc>,
    version: Option<i64>,
) -> openlens_storage::Result<Vec<Table>> {
    let (mut tables, mut for_sql) = (Vec::new(), Vec::new());
    for day in rollup::missing(root, project, now)? {
        let whole = rollup::last_call(day, now);
        for name in rollup::lacking(root, project, day) {
            if whole || !FOR_SQL.contains(&name) {
                tables.push((day, name));
            } else {
                for_sql.push((day, name));
            }
        }
    }
    tables.extend(for_sql);
    tables.extend(rollup::outdated(root, project, now, version)?);
    // A table made from a part of a day's events would stay.
    tables.retain(|(day, _)| !crate::cold::is_cold(root, project, *day));
    Ok(tables)
}

/// Compute the table `name` of the closed `day`, never beside a board
/// (#444), and write it.
///
/// Boards, erasures, imports and new feature maps come in between two
/// tables, so what the table depends on is read here, once the boards are
/// done:
/// - the erasure generation: events erased or moved from then on have the
///   write refused;
/// - the last import into the day, for the same reason;
/// - the feature map: each row carries its version, and readers drop the
///   rows of another one.
pub(crate) async fn table(
    state: &AppState,
    project: &str,
    day: NaiveDate,
    name: &'static str,
) -> Outcome {
    // One that crashes is one that fails: the others are still made.
    let made = AssertUnwindSafe(make(state, project, day, name)).catch_unwind();
    made.await.unwrap_or_else(|_| {
        tracing::error!(project, %day, table = name, "rollup crashed");
        Outcome::Failed
    })
}

/// [`table`], which may crash.
async fn make(state: &AppState, project: &str, day: NaiveDate, name: &'static str) -> Outcome {
    let quiet = state.boards.exclusive().await;
    let before = rollup::erasures(&state.data_dir, project);
    let imported = imports::last(state, project, day);
    // Before the query lists the events: one that comes later is late.
    let started = Utc::now();
    // Not `load_map`: taken for "no map", a map that cannot be read would
    // leave a table that no reader uses until a pass makes it again.
    let map = match crate::read_map(state, project).await {
        Ok(m) => m,
        Err(err) => {
            tracing::warn!(project, %err, "rollups: cannot read the feature map");
            return Outcome::Stop;
        }
    };
    let features = openlens_engine::rollups::day_features(map.as_ref().map(|(m, v)| (m, *v)));
    let label = day.format("%Y-%m-%d").to_string();
    let computed = state
        .query
        .rollup_day(project, &label, Some(&[name]), &features)
        .await;
    drop(quiet);
    let batches: Vec<_> = match computed {
        Ok(b) => b
            .into_iter()
            .map(|(name, table)| (name, rollup::mark_start(table, started)))
            .collect(),
        Err(err) => {
            tracing::warn!(project, %day, table = name, %err, "rollup failed");
            return Outcome::Failed;
        }
    };
    let st = state.clone();
    rollup_write::table(state, project, day, name, move |root, id| {
        // A part of a day that is on its way to or from S3 is no day.
        if imports::last(&st, id, day) != imported || crate::cold::is_cold(root, id, day) {
            return Ok(false);
        }
        rollup::write(root, id, day, before, &batches)
    })
    .await
}

/// A table of a closed day.
type Table = (NaiveDate, &'static str);

/// Most passes a table that keeps failing waits before it is tried again:
/// about a week. A protection, not a setting (rule 17): it bounds what a
/// table that will never be done can cost, and still tries it.
const LONGEST_WAIT: u64 = 1024;

/// A table that failed the last time it was tried.
struct Failure {
    /// How many passes it waits, twice as many after each failure.
    wait: u64,
    /// The first pass that may try it again.
    next: u64,
}

/// The tables that failed, from one pass to the next, so that a day that
/// always fails (a damaged file, more events than the machine can take)
/// does not use up every pass. In memory only: a restart, which may bring
/// the fix, tries them all again.
#[derive(Default)]
pub(crate) struct Retries {
    /// Passes started so far.
    pass: u64,
    /// The failed tables, per project.
    waiting: HashMap<String, HashMap<Table, Failure>>,
}

impl Retries {
    /// A pass starts. What is known of a project not in `projects`
    /// (deleted since) goes.
    pub(crate) fn start_pass(&mut self, projects: &[openlens_meta::Project]) {
        self.pass += 1;
        self.waiting
            .retain(|id, _| projects.iter().any(|p| p.id == *id));
    }

    /// The tables to try in this pass, among all those the project has
    /// [`to_do`]: the ones that never failed first, then the failed ones
    /// that have waited long enough.
    pub(crate) fn due(&mut self, project: &str, mut tables: Vec<Table>) -> Vec<Table> {
        let Some(waiting) = self.waiting.get_mut(project) else {
            return tables;
        };
        // Nothing to do any more: written since, or its day expired.
        waiting.retain(|t, _| tables.contains(t));
        let pass = self.pass;
        tables.retain(|t| waiting.get(t).is_none_or(|f| f.next <= pass));
        tables.sort_by_key(|t| waiting.contains_key(t));
        tables
    }

    /// `table` failed in this pass. It waits for the next pass, then for
    /// the second one after that, the fourth, and so on up to
    /// [`LONGEST_WAIT`].
    pub(crate) fn failed(&mut self, project: &str, table: Table) {
        let pass = self.pass;
        let f = self
            .waiting
            .entry(project.to_owned())
            .or_default()
            .entry(table)
            .or_insert(Failure { wait: 0, next: 0 });
        f.wait = (f.wait * 2).clamp(1, LONGEST_WAIT);
        f.next = pass + f.wait;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// A write that crashes costs its own table: the lock it held still
    /// serves the others, and the erasures.
    #[tokio::test]
    async fn a_table_whose_write_crashes_does_not_stop_the_pass() {
        let dir = tempfile::tempdir().unwrap();
        let day: NaiveDate = "2026-03-17".parse().unwrap();
        let (state, project) = crate::jobs_tests::server_with(dir.path(), &[day]).await;
        let crash = |_: &Path, _: &str| -> openlens_storage::Result<bool> { panic!("a bug") };
        let made = rollup_write::table(&state, &project, day, "person_day", crash).await;
        assert_eq!(made, Outcome::Failed);
        let next = table(&state, &project, day, "person_day").await;
        assert_eq!(next, Outcome::Written);
    }

    /// The pages have their tables for every day before any day gets those that
    /// only SQL reads. A day about to lose its events comes first, whole.
    #[tokio::test]
    async fn the_tables_that_pages_read_are_made_first() {
        let dir = tempfile::tempdir().unwrap();
        let now: DateTime<Utc> = "2026-03-20T12:00:00Z".parse().unwrap();
        let ago = |days| now.date_naive() - chrono::Duration::days(days);
        let days = [
            ago(2),
            ago(3),
            ago(openlens_storage::EVENT_RETENTION_DAYS - 2),
        ];
        let (state, project) = crate::jobs_tests::server_with(dir.path(), &days).await;
        let listed = to_do(&state, &project, now).await.unwrap();

        let all = rollup::tables().map(|(name, _)| name);
        assert!(FOR_SQL.iter().all(|name| all.contains(name)));
        let of_pages = all.iter().filter(|name| !FOR_SQL.contains(name));
        let of = |day, names: Vec<&'static str>| names.into_iter().map(move |name| (day, name));
        let of_pages: Vec<_> = of_pages.copied().collect();
        let expected: Vec<Table> = of(days[2], all.to_vec())
            .chain(of(days[0], of_pages.clone()))
            .chain(of(days[1], of_pages))
            .chain(of(days[0], FOR_SQL.to_vec()))
            .chain(of(days[1], FOR_SQL.to_vec()))
            .collect();
        assert_eq!(listed, expected);
    }

    /// The lock is free between two tables, so a feature map can be saved
    /// then. A table made with the map before would not be used (D-040),
    /// and would have to be made again.
    #[tokio::test]
    async fn a_table_is_made_with_the_map_in_force_when_its_turn_comes() {
        let dir = tempfile::tempdir().unwrap();
        let day: NaiveDate = "2026-03-17".parse().unwrap();
        let (state, project) = crate::jobs_tests::server_with(dir.path(), &[day]).await;
        let map = |name: &str| {
            format!(
                "features:\n  - key: search\n    name: {name}\n    entry: {{ routes: ['/search'] }}\n"
            )
        };
        state
            .meta
            .save_feature_map(&project, &map("Search"))
            .unwrap();
        // The table waits, as for a board being computed.
        let board = state.boards.exclusive().await;
        let waiting = tokio::spawn({
            let (state, project) = (state.clone(), project.clone());
            async move { table(&state, &project, day, "person_day").await }
        });
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let latest = state.meta.save_feature_map(&project, &map("Find")).unwrap();
        drop(board);
        assert_eq!(waiting.await.unwrap(), Outcome::Written);
        let made_with = "SELECT DISTINCT map_version AS v FROM person_day";
        let rows = state.query.sql(&project, made_with).await.unwrap().rows;
        let versions: Vec<_> = rows.iter().map(|r| r["v"].as_i64()).collect();
        assert_eq!(versions, [Some(latest)]);
    }

    /// One pass over the project `p`, which lacks these tables: the ones to
    /// try.
    fn pass(r: &mut Retries, lacks: &[Table]) -> Vec<Table> {
        let p = openlens_meta::Project {
            id: "p".into(),
            name: "P".into(),
            api_key: "k".into(),
        };
        r.start_pass(&[p]);
        r.due("p", lacks.to_vec())
    }

    #[test]
    fn a_table_that_keeps_failing_comes_last_and_less_and_less_often() {
        let day = NaiveDate::from_ymd_opt(2026, 3, 1).unwrap();
        let (bad, good) = ((day, "person_q"), (day, "metric_q"));
        let mut r = Retries::default();
        assert_eq!(pass(&mut r, &[bad, good]), [bad, good]);
        r.failed("p", bad);
        assert_eq!(pass(&mut r, &[bad, good]), [good, bad], "tried at once");
        r.failed("p", bad);
        // How many passes it waits each time, while it always fails.
        let (mut waits, mut since) = (Vec::new(), 0);
        for _ in 0..5 * LONGEST_WAIT {
            since += 1;
            if pass(&mut r, &[bad, good]).contains(&bad) {
                r.failed("p", bad);
                waits.push(since);
                since = 0;
            }
        }
        assert!(waits.is_sorted() && waits.first() < waits.last());
        assert!(waits.iter().all(|w| *w <= LONGEST_WAIT), "never given up");
        // Written at last: if it fails again, it starts over.
        assert_eq!(pass(&mut r, &[good]), [good]);
        r.failed("p", bad);
        assert!(pass(&mut r, &[bad]).contains(&bad));
    }
}
