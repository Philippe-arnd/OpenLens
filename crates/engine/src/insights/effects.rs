//! Every flag of a project against the sessions without it (#1395). The
//! sessions are read once and summed per set of flags, so the number of
//! queries does not grow with the number of flags. The rules are those of
//! [`flag_cohorts`], which the board runs for a few flags.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::*;
use crate::ERROR_COUNT;
use crate::whole::{ASK, MAX_KEYS, whole_before};
use openlens_featuremap::FeatureMap;

/// What was read of the flags.
#[derive(Default)]
pub(crate) struct Measured {
    /// Each flag that a session had, by key. Of [`CohortStats`], only the
    /// sessions, the share with an error and the value are filled.
    cohorts: BTreeMap<String, FlagCohort>,
    /// The sessions of the period.
    pub sessions: i64,
    /// From this key on, not every row could be read.
    cut_at: Option<String>,
}

impl Measured {
    /// Both sides of the flag `key`; none when not every row of it could be
    /// read. A flag that no session had has every session on the other side.
    pub fn of(&self, key: &str) -> Option<FlagCohort> {
        if self.cut_at.as_deref().is_some_and(|c| key >= c) {
            return None;
        }
        self.cohorts.get(key).cloned()
    }
}

/// The counts of some sessions.
#[derive(Default, Clone, Copy)]
struct Sums {
    sessions: i64,
    bad: i64,
    ended: i64,
    with_task: i64,
}

/// Tasks started and completed, by flag or by feature.
type Tasks = BTreeMap<String, (i64, i64)>;

/// The name under which every session counts once. No flag has it.
const ALL: &str = "";

/// `rows`, given per set of flags in `flag_set`, with their `columns`: once
/// per flag of the set and once under [`ALL`].
fn per_flag(rows: &str, columns: &str) -> String {
    format!(
        "SELECT unnest(array_distinct(string_to_array(concat(',', coalesce(flag_set, '')), ','))) \
           AS flag, {columns} FROM ({rows}) r"
    )
}

/// Compare the sessions with each of `keys` with the others, over the last
/// `days` and in the environment of `f`.
///
/// # Errors
/// When the events cannot be read.
pub(crate) async fn flag_effects(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    days: i64,
    keys: &[&str],
) -> Result<Measured> {
    let q = &q.with_params(&f.params()?);
    let src = crate::source(map);
    let w = f.clause(days)?;
    let still = |at: &str| crate::session_over::still(at, chrono::Utc::now());
    let keys: BTreeSet<&str> = keys.iter().copied().filter(|k| valid_flag(k)).collect();
    // A valid key is [a-z0-9_-], safe inside the literal. Too many of them:
    // every flag is read, and the others are left out after.
    let names: Vec<String> = keys.iter().map(|k| format!("'{k}'")).collect();
    let names = names.join(", ");
    let ours = if names.is_empty() || names.len() > MAX_KEYS {
        "true".to_owned()
    } else {
        format!("flag IN ('{ALL}', {names})")
    };
    // The flag that hides a feature leaves it out on both sides (D-176): out
    // of its own row here, out of the rows of `ALL` below.
    let sessions = format!(
        "SELECT session_id, string_agg(flags, ',') AS flag_set, sum(errors) AS errors, \
           min(lo) AS lo, max(hi) AS hi, {still} AS still \
         FROM (SELECT session_id, flags, sum({ERROR_COUNT}) AS errors, min(feature) AS lo, \
                 max(feature) AS hi, max(timestamp) AS last \
               FROM {src} WHERE {w} AND session_id IS NOT NULL GROUP BY session_id, flags) p \
         GROUP BY session_id",
        still = still("last"),
    );
    let sets = format!(
        "SELECT flag_set, CASE WHEN lo = hi THEN lo END AS feature, count(*) AS sessions, \
           sum(CASE WHEN errors > 0 THEN 1 ELSE 0 END) AS bad, \
           sum(CASE WHEN still = 0 THEN 1 ELSE 0 END) AS ended, \
           sum(CASE WHEN still = 0 AND lo IS NOT NULL THEN 1 ELSE 0 END) AS with_task \
         FROM ({sessions}) s GROUP BY flag_set, CASE WHEN lo = hi THEN lo END"
    );
    let retires = "feature IS NOT NULL AND flag = concat('retire-', feature)";
    let sql = format!(
        "SELECT flag, feature, sum(sessions) AS sessions, sum(bad) AS bad, sum(ended) AS ended, \
           sum(with_task) AS with_task \
         FROM (SELECT flag, CASE WHEN flag = '{ALL}' THEN feature END AS feature, sessions, bad, ended, \
                 CASE WHEN {retires} THEN 0 ELSE with_task END AS with_task \
               FROM ({each}) u WHERE {ours}) g \
         GROUP BY flag, feature ORDER BY flag LIMIT {ASK}",
        each = per_flag(&sets, "feature, sessions, bad, ended, with_task"),
    );
    let value = crate::board_sessions::success_features(map, None)?;
    let tasks_sql = value.map(|(declared, task)| {
        let sets = format!(
            "SELECT sh.flag_set AS flag_set, t.feature AS feature, count(*) AS started, \
               sum(CASE WHEN t.ok > 0 THEN 1 ELSE 0 END) AS completed \
             FROM (SELECT session_id, feature, sum(CASE WHEN {task} THEN 1 ELSE 0 END) AS ok \
                   FROM {src} WHERE {w} AND session_id IS NOT NULL AND {declared} \
                   GROUP BY session_id, feature HAVING {still} = 0) t \
             JOIN (SELECT session_id, string_agg(flags, ',') AS flag_set \
                   FROM (SELECT DISTINCT session_id, flags FROM {src} \
                         WHERE {w} AND session_id IS NOT NULL) d GROUP BY session_id) sh \
             ON t.session_id = sh.session_id GROUP BY sh.flag_set, t.feature",
            still = still("timestamp"),
        );
        format!(
            "SELECT flag, feature, sum(started) AS started, sum(completed) AS completed \
             FROM (SELECT flag, CASE WHEN flag = '{ALL}' THEN feature END AS feature, started, completed \
                   FROM ({each}) u WHERE {ours} AND NOT ({retires})) g \
             GROUP BY flag, feature ORDER BY flag LIMIT {ASK}",
            each = per_flag(&sets, "feature, started, completed"),
        )
    });
    let read_tasks = async {
        match &tasks_sql {
            Some(sql) => q.sql(project, sql).await.map(Some),
            None => Ok(None),
        }
    };
    let (rows, tasks) = futures::join!(q.sql(project, &sql), read_tasks);
    let (rows, tasks) = (rows?, tasks?);
    let cut_at = [
        whole_before(&rows, "flag"),
        tasks.as_ref().and_then(|t| whole_before(t, "flag")),
    ]
    .into_iter()
    .flatten()
    .min();

    let mut with: HashMap<String, Sums> = HashMap::new();
    let mut all = Sums::default();
    // The sessions with a task that used one feature only, by that feature.
    let mut only: HashMap<String, i64> = HashMap::new();
    for r in &rows.rows {
        let Some(flag) = text(r, "flag") else {
            continue;
        };
        let s = Sums {
            sessions: int(r, "sessions"),
            bad: int(r, "bad"),
            ended: int(r, "ended"),
            with_task: int(r, "with_task"),
        };
        if flag != ALL {
            with.insert(flag, s);
            continue;
        }
        all.sessions += s.sessions;
        all.bad += s.bad;
        all.ended += s.ended;
        all.with_task += s.with_task;
        if let Some(feature) = text(r, "feature") {
            only.insert(feature, s.with_task);
        }
    }
    let completion = tasks.is_some();
    let (mut done, mut every): (Tasks, Tasks) = Default::default();
    for r in tasks.iter().flat_map(|t| &t.rows) {
        let n = (int(r, "started"), int(r, "completed"));
        match (text(r, "flag"), text(r, "feature")) {
            (Some(flag), _) if flag != ALL => done.insert(flag, n),
            (Some(_), Some(feature)) => every.insert(feature, n),
            _ => None,
        };
    }
    let side = |s: Sums, value: TaskValue| CohortStats {
        sessions: s.sessions,
        error_rate: if s.sessions > 0 {
            s.bad as f64 / s.sessions as f64
        } else {
            0.0
        },
        value,
        ..CohortStats::default()
    };
    let mut cohorts = BTreeMap::new();
    for key in keys {
        let gone = crate::subtraction::retired_by(key);
        let on = with.get(key).copied().unwrap_or_default();
        let hidden = gone.and_then(|g| only.get(g)).copied().unwrap_or(0);
        let off = Sums {
            sessions: all.sessions - on.sessions,
            bad: all.bad - on.bad,
            ended: all.ended - on.ended,
            with_task: all.with_task - hidden - on.with_task,
        };
        // Without another feature with a success event, the value is the
        // share of sessions with a task, as in `cohort_of`.
        let completion =
            completion && crate::board_sessions::success_features(map, gone)?.is_some();
        let (a, b) = if completion {
            let (started, completed) = done.get(key).copied().unwrap_or_default();
            let (mut n, mut k) = (0, 0);
            for (_, (s, c)) in every.iter().filter(|(x, _)| Some(x.as_str()) != gone) {
                n += s;
                k += c;
            }
            (
                TaskValue::new(started, completed, true),
                TaskValue::new(n - started, k - completed, true),
            )
        } else {
            (
                TaskValue::new(on.ended, on.with_task, false),
                TaskValue::new(off.ended, off.with_task, false),
            )
        };
        cohorts.insert(
            key.to_owned(),
            FlagCohort {
                flag: key.to_owned(),
                with: side(on, a),
                without: side(off, b),
                p_errors: None,
                p_tasks: None,
                p_value: None,
            },
        );
    }
    Ok(Measured {
        cohorts,
        sessions: all.sessions,
        cut_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::whole::tests::{engine, event};
    use openlens_event::Event;

    const MAP: &str = "features:\n  - key: share\n    name: Share\n    success: shared\n    entry: {routes: ['/share']}\n  - key: read\n    name: Read\n    success: finished\n    entry: {routes: ['/read']}\n";

    /// Sessions with a flag, with none, with two, and with one that came
    /// on in the middle.
    fn events() -> Vec<Event> {
        let mut all = Vec::new();
        for i in 0..24 {
            let (who, session) = (format!("u{}", i % 7), format!("s{i}"));
            let flags = match i % 4 {
                0 => None,
                1 => Some("new,retire-read"),
                2 => Some("new"),
                _ => Some("old,Not Ours"),
            };
            let mut on = |name: &str, feature: Option<&str>, flags: Option<&str>| {
                let mut e = event(&who, &session, name);
                e.uuid = format!("{}-{feature:?}", e.uuid);
                e.feature = feature.map(str::to_owned);
                e.flags = flags.map(str::to_owned);
                all.push(e);
            };
            on("$pageview", None, None);
            if i % 5 != 0 {
                on("$click", Some("read"), flags);
            }
            if i % 3 != 0 {
                on("$click", Some("share"), flags);
            }
            if i % 3 == 1 {
                on("shared", Some("share"), flags);
            }
            if i % 6 == 0 {
                on("finished", Some("read"), flags);
            }
            if i % 8 == 0 {
                on("$error", None, flags);
            }
        }
        all
    }

    /// The same numbers as the board's, for the same flag and days.
    #[tokio::test]
    async fn the_numbers_are_those_of_the_board() {
        let (_dir, q) = engine(&events(), 10_000);
        let map = openlens_featuremap::parse(MAP).map.unwrap();
        // One feature with a success event only: hiding it leaves none.
        let alone = MAP.replace("    success: shared\n", "");
        let alone = openlens_featuremap::parse(&alone).map.unwrap();
        let f = Filters::default();
        for map in [Some(&map), Some(&alone), None] {
            let src = crate::source(map);
            let board = flag_cohorts(&q, "p", &src, map, &f).await.unwrap();
            let keys: Vec<&str> = board.iter().map(|c| c.flag.as_str()).collect();
            assert_eq!(keys, ["new", "old", "retire-read"]);
            let mine = flag_effects(&q, "p", map, &f, 30, &keys).await.unwrap();
            for b in &board {
                let m = mine.of(&b.flag).unwrap();
                for (m, b) in [(&m.with, &b.with), (&m.without, &b.without)] {
                    assert_eq!(m.sessions, b.sessions);
                    assert_eq!(m.value, b.value);
                    assert!((m.error_rate - b.error_rate).abs() < 1e-9);
                }
                assert_eq!(m.value_interval(), b.value_interval(), "{}", b.flag);
                assert_eq!(m.errors_interval(), b.errors_interval(), "{}", b.flag);
                assert!(m.with.sessions > 0 && m.without.sessions > 0);
            }
        }
    }

    #[tokio::test]
    async fn the_queries_do_not_grow_with_the_flags() {
        let (_dir, q) = engine(&events(), 10_000);
        let map = openlens_featuremap::parse(MAP).map.unwrap();
        let reads = openlens_query::Reads::default();
        let q = q.noting(&reads);
        let f = Filters::default();
        let mut made = Vec::new();
        let many: Vec<String> = (0..300).map(|i| format!("{i:0>60}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).chain(["new"]).collect();
        for keys in [&["new"][..], &["new", "old", "unseen"], &many] {
            let m = flag_effects(&q, "p", Some(&map), &f, 30, keys)
                .await
                .unwrap();
            made.push(reads.take().len());
            assert!(m.of("new").unwrap().with.sessions > 0);
        }
        assert!(made.iter().all(|n| *n == made[0]), "{made:?}");
    }

    #[tokio::test]
    async fn a_flag_that_could_not_be_read_in_full_has_no_numbers() {
        let (_dir, q) = engine(&events(), 10_000);
        let f = Filters::default();
        let mut m = flag_effects(&q, "p", None, &f, 30, &["new", "unseen"])
            .await
            .unwrap();
        // No session had it: every session is on the other side.
        assert_eq!(m.of("unseen").unwrap().without.sessions, m.sessions);
        m.cut_at = Some("new".into());
        assert!(m.of("new").is_none() && m.of("unseen").is_none());
    }
}
