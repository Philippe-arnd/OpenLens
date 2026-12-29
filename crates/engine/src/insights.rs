//! The comparisons made with the board (docs/method.md, step 3): who
//! stays, where people leave, what a role never uses, how a release and a
//! flag compare with the rest ([`found`], #1149, D-218). Each is a
//! candidate with both sizes and the uncertainty: no conclusion, no next
//! step, no limit. `insights` lists them and `tickets.draft` writes a
//! ticket from the one it is asked for (#1148, D-212).
//!
//! Also what the board reads beside them: the journeys, the flag cohorts
//! and the funnels.

use serde::Serialize;
use serde_json::{Map, Value};

use crate::{Filters, Result, TaskValue, USER, int, text};
use openlens_query::QueryEngine;

mod flags;
pub mod found;
pub(crate) use self::flags::*;
use crate::candidates::Candidate;

/// How many people retention can be judged on.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Readiness {
    /// Users old enough to judge retention (first seen before the churn window).
    pub judged_users: i64,
}

fn rows(
    r: std::result::Result<openlens_query::QueryResult, openlens_query::QueryError>,
) -> Result<Vec<Map<String, Value>>> {
    Ok(r?.rows)
}

/// Events of the last 90 days and the cohort judged for retention:
/// identified users first seen inside the window but before the churn
/// window, `retained` = seen within it. "First seen" is the first
/// `$identify` ever, so a returning user is not taken for a new one (their
/// "first week" would be wrong); without identify, users already active on
/// the window's first day are left out for the same reason.
pub(crate) fn cohort_base(src: &str, w: &str, churn: i64) -> String {
    format!(
        "WITH ev AS (SELECT distinct_id, timestamp, feature, event, path, release, session_id FROM {src} WHERE {w} AND {USER}), \
         users AS (SELECT ev.distinct_id, least(min(ev.timestamp), min(p.first_seen)) AS first_seen, max(ev.timestamp) AS last_seen \
                   FROM ev LEFT JOIN persons p ON ev.distinct_id = p.person GROUP BY ev.distinct_id), \
         cohort AS (SELECT distinct_id, first_seen, last_seen, \
                    CASE WHEN last_seen >= now() - INTERVAL '{churn} days' THEN 1 ELSE 0 END AS retained \
                    FROM users WHERE first_seen <= now() - INTERVAL '{churn} days' \
                    AND first_seen > now() - INTERVAL '89 days')"
    )
}

/// The tables the board's comparisons read (#452, D-059): the board's
/// people rows (`person_day` for the closed days, the events for the rest,
/// D-040) and its per-session-day rows (`session_day`, D-047), so none
/// scans 90 days of events.
pub(crate) struct ComparedRows {
    /// People rows of the last 90 days.
    pub people90: String,
    /// People rows of the last 30 days.
    pub people30: String,
    /// People rows of the last 30 days, whatever the role filter.
    pub roles30: String,
    /// Per-session-day rows of the last 90 days, whatever the release filter.
    pub sessions90: String,
}

/// [`cohort_base`] on the board's people rows (#452, D-059): `ev` has one
/// row per person, feature and UTC day (with `events`, `first_ts` and
/// `last_ts`), and a person's first and last seen are those of its rows.
pub(crate) fn rolled_cohort_base(people: &str, churn: i64) -> String {
    format!(
        "WITH ev AS (SELECT distinct_id, feature, events, first_ts, last_ts FROM {people} WHERE {USER}), \
         users AS (SELECT ev.distinct_id, least(min(ev.first_ts), min(p.first_seen)) AS first_seen, max(ev.last_ts) AS last_seen \
                   FROM ev LEFT JOIN persons p ON ev.distinct_id = p.person GROUP BY ev.distinct_id), \
         cohort AS (SELECT distinct_id, first_seen, last_seen, \
                    CASE WHEN last_seen >= now() - INTERVAL '{churn} days' THEN 1 ELSE 0 END AS retained \
                    FROM users WHERE first_seen <= now() - INTERVAL '{churn} days' \
                    AND first_seen > now() - INTERVAL '89 days')"
    )
}

/// Compare people and releases from the board's rollup-backed rows (#452,
/// D-059). Places are features: a person's first week counts the uses of
/// the days whose first use of the feature falls within 7 days of their
/// first visit, and a churned user's last place is the feature of their
/// last event.
pub(crate) async fn compute(
    q: &QueryEngine,
    project: &str,
    tables: &ComparedRows,
    f: &Filters,
    churn: i64,
    successes: &[(String, String)],
) -> Result<(Readiness, Vec<Candidate>)> {
    let q = &q.with_params(&f.params()?);
    let base = rolled_cohort_base(&tables.people90, churn);
    let totals_sql = format!("{base} SELECT count(*) AS n, sum(retained) AS kept FROM cohort");
    let early_sql = format!(
        "{base}, early AS (SELECT e.distinct_id, e.feature, sum(e.events) AS uses FROM ev e JOIN cohort c ON e.distinct_id = c.distinct_id \
           WHERE e.feature IS NOT NULL AND e.first_ts <= c.first_seen + INTERVAL '7 days' GROUP BY e.distinct_id, e.feature) \
         SELECT early.feature AS feature, least(early.uses, 10) AS bucket, count(*) AS users, sum(c.retained) AS kept \
         FROM early JOIN cohort c ON early.distinct_id = c.distinct_id GROUP BY early.feature, least(early.uses, 10)"
    );
    let churn_sql = format!(
        "{base}, churned AS (SELECT distinct_id, last_seen FROM cohort WHERE retained = 0) \
         SELECT e.feature AS place, count(DISTINCT e.distinct_id) AS users \
         FROM ev e JOIN churned ch ON e.distinct_id = ch.distinct_id AND e.last_ts = ch.last_seen \
         WHERE e.feature IS NOT NULL GROUP BY e.feature ORDER BY users DESC, place LIMIT 100"
    );
    let reach_sql = format!(
        "{base} SELECT r.place, r.users, t.everyone FROM \
         (SELECT feature AS place, count(DISTINCT distinct_id) AS users FROM ev WHERE feature IS NOT NULL GROUP BY feature) r \
         CROSS JOIN (SELECT count(DISTINCT distinct_id) AS everyone FROM ev) t"
    );
    let roles_sql = format!(
        "SELECT role, feature, count(DISTINCT distinct_id) AS users FROM {} \
         WHERE {USER} AND role IS NOT NULL AND feature IS NOT NULL GROUP BY role, feature",
        tables.roles30
    );
    let role_totals_sql = format!(
        "SELECT role, count(DISTINCT distinct_id) AS users FROM {} \
         WHERE {USER} AND role IS NOT NULL GROUP BY role",
        tables.roles30
    );
    // One row per session, then one per release: the sessions that two
    // `count(DISTINCT …)` hold for a release have to fit in memory (D-267).
    // The same for the people of a feature below.
    let release_sql = format!(
        "SELECT release, count(*) AS sessions, sum(bad) AS bad, min(first) AS first FROM \
         (SELECT release, session_id, max(CASE WHEN errors > 0 THEN 1 ELSE 0 END) AS bad, \
                 min(first_ts) AS first \
          FROM {} WHERE release IS NOT NULL GROUP BY release, session_id) AS s \
         GROUP BY release ORDER BY first DESC LIMIT 2",
        tables.sessions90
    );
    // A feature's success: one of the map's success events resolving to it,
    // as the board counts tasks (D-038, D-054).
    let friction_sql = (!successes.is_empty()).then(|| {
        format!(
            "SELECT feature, count(*) AS started, sum(succeeded) AS succeeded FROM \
             (SELECT feature, distinct_id, \
                     max(CASE WHEN successes > 0 THEN 1 ELSE 0 END) AS succeeded \
              FROM {} WHERE {USER} AND feature IS NOT NULL GROUP BY feature, distinct_id) AS p \
             GROUP BY feature",
            tables.people30
        )
    });

    let friction_fut = async {
        match &friction_sql {
            Some(s) => Some(q.sql(project, s).await),
            None => None,
        }
    };
    let (totals, early, churned, reach, roles, role_totals, releases, friction) = futures::join!(
        q.sql(project, &totals_sql),
        q.sql(project, &early_sql),
        q.sql(project, &churn_sql),
        q.sql(project, &reach_sql),
        q.sql(project, &roles_sql),
        q.sql(project, &role_totals_sql),
        q.sql(project, &release_sql),
        friction_fut,
    );

    let t = rows(totals)?;
    let n_all = t.first().map_or(0, |r| int(r, "n"));
    let kept_all = t.first().map_or(0, |r| int(r, "kept"));
    let readiness = Readiness {
        judged_users: n_all,
    };
    let early = rows(early)?;
    let mut compared = found::retention(&early, n_all, kept_all);

    // Where churned users were last seen, against how many users visit it at all.
    let churned = rows(churned)?;
    let reach = rows(reach)?;
    compared.extend(found::last_place(&churned, n_all - kept_all, &reach));
    // Each role against the others, per feature.
    let roles = rows(roles)?;
    let role_users: Vec<(String, i64)> = rows(role_totals)?
        .iter()
        .filter_map(|r| Some((text(r, "role")?, int(r, "users"))))
        .collect();
    compared.extend(found::role_use(&roles, &role_users));
    compared.extend(found::release(&rows(releases)?));
    // The people who start a feature and reach its success event.
    if let Some(fr) = friction {
        compared.extend(found::finish(&fr?.rows, successes));
    }
    Ok((readiness, compared))
}

/// A frequent path into a success event.
#[derive(Debug, Clone, Serialize)]
pub struct Journey {
    /// The success event the path leads to.
    pub success: String,
    /// The feature this success belongs to; the features, comma-separated,
    /// when several share the success event.
    pub feature: String,
    /// Up to 3 features used before the first success, oldest first (D-059).
    pub path: Vec<String>,
    /// Users who took this path.
    pub users: i64,
    /// Share of the users who reached the success.
    pub share: f64,
}

/// Top 3 paths of users (#1170, D-195) into the first success of each success event (at most 4
/// events; features sharing an event share its paths):
/// the last three distinct features a user started in the day before
/// reaching it for the first time. `sf` is the first use of each feature in
/// each session over the last 30 days ([`crate::board_sessions::feature_rows`]):
/// `session_feature_day` for the closed days, the events for the rest
/// (#452, D-059). The first success comes from the success rows `firsts`
/// (`success_day` for the closed days, the events of the success event
/// for the rest, D-062).
///
/// The answer is kept for [`JOURNEYS_FOR`] per data root, project, filters
/// and success events (#730): four queries of about 2 s each at 4 M events,
/// for a 30-day aggregate that new data barely moves, were paid again on
/// every recompute of every board (after each flush). A new feature map
/// with other success events is another key.
pub(crate) async fn journeys(
    q: &QueryEngine,
    project: &str,
    firsts: &crate::board_success::SuccessRows<'_>,
    sf: &str,
    f: &Filters,
    successes: &[(String, String)],
) -> Result<Vec<Journey>> {
    // The first identified person changes who is a user (D-191): another key.
    let anyone = crate::any_person(q, project).await?;
    let key = format!(
        "{}\u{0}{project}\u{0}{anyone}\u{0}{f:?}\u{0}{successes:?}",
        q.root().display()
    );
    if let Some(kept) = journeys_kept(&key) {
        return Ok(kept);
    }
    let out = journeys_now(q, project, firsts, sf, f, successes).await?;
    keep_journeys(key, &out);
    Ok(out)
}

/// How long computed journeys are reused.
pub(crate) const JOURNEYS_FOR: std::time::Duration = std::time::Duration::from_secs(3600);
/// Journeys kept at most (one per board key; the oldest goes first).
const JOURNEYS_KEPT: usize = 256;

type JourneyCache =
    std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, Vec<Journey>)>>;

fn journey_cache() -> &'static JourneyCache {
    static CACHE: std::sync::OnceLock<JourneyCache> = std::sync::OnceLock::new();
    CACHE.get_or_init(JourneyCache::default)
}

/// The journeys kept for `key`, when they are recent enough. A poisoned
/// lock reads as nothing kept: the journeys are computed again.
fn journeys_kept(key: &str) -> Option<Vec<Journey>> {
    let cache = journey_cache().lock().ok()?;
    let (at, j) = cache.get(key)?;
    (at.elapsed() < JOURNEYS_FOR).then(|| j.clone())
}

fn keep_journeys(key: String, j: &[Journey]) {
    let Ok(mut cache) = journey_cache().lock() else {
        return;
    };
    cache.retain(|_, (at, _)| at.elapsed() < JOURNEYS_FOR);
    if cache.len() >= JOURNEYS_KEPT
        && let Some(oldest) = cache
            .iter()
            .min_by_key(|(_, (at, _))| *at)
            .map(|(k, _)| k.clone())
    {
        cache.remove(&oldest);
    }
    cache.insert(key, (std::time::Instant::now(), j.to_vec()));
}

/// [`journeys`], computed.
async fn journeys_now(
    q: &QueryEngine,
    project: &str,
    firsts: &crate::board_success::SuccessRows<'_>,
    sf: &str,
    f: &Filters,
    successes: &[(String, String)],
) -> Result<Vec<Journey>> {
    let q = &q.with_params(&f.params()?);
    let mut out = Vec::new();
    // The paths depend on the success event alone, so features that share
    // one get a single set of rows, labelled with all of them (#555).
    let mut by_event: Vec<(String, String)> = Vec::new();
    for (feature, ev) in successes {
        match by_event.iter_mut().find(|(_, e)| e == ev) {
            Some((names, _)) => {
                names.push_str(", ");
                names.push_str(feature);
            }
            None => by_event.push((feature.clone(), ev.clone())),
        }
    }
    by_event.truncate(4);
    if by_event.is_empty() {
        return Ok(out);
    }
    // One query for every success event (#748), partitioned by event,
    // instead of one each: the feature rows are read once, and only for
    // the people who reached a success (`sf` reads `firsts`).
    let events = by_event
        .iter()
        .map(|(_, e)| openlens_sqlgen::quote(e))
        .collect::<Vec<_>>()
        .join(", ");
    let rows = firsts.rows_in(f, crate::Span::days(30), &events)?;
    let sql = format!(
        "WITH firsts AS (SELECT distinct_id, event, min(first_ts) AS t FROM {rows} WHERE {USER} GROUP BY distinct_id, event), \
         sf AS (SELECT session_id, distinct_id, feature, first_ts FROM {sf}), \
         before AS (SELECT f.event AS ev, sf.distinct_id, sf.first_ts AS timestamp, sf.feature AS place FROM sf \
                    JOIN firsts f ON sf.distinct_id = f.distinct_id \
                    WHERE sf.first_ts < f.t AND sf.first_ts >= f.t - INTERVAL '1 day'), \
         dedup AS (SELECT ev, distinct_id, timestamp, place, \
                   lag(place) OVER (PARTITION BY ev, distinct_id ORDER BY timestamp, place) AS prev FROM before), \
         ranked AS (SELECT ev, distinct_id, place, \
                    row_number() OVER (PARTITION BY ev, distinct_id ORDER BY timestamp DESC, place DESC) AS rn \
                    FROM dedup WHERE prev IS NULL OR prev <> place), \
         paths AS (SELECT p1.ev AS ev, p3.place AS a, p2.place AS b, p1.place AS c, count(*) AS users \
                   FROM ranked p1 \
                   LEFT JOIN ranked p2 ON p1.ev = p2.ev AND p1.distinct_id = p2.distinct_id AND p2.rn = 2 \
                   LEFT JOIN ranked p3 ON p1.ev = p3.ev AND p1.distinct_id = p3.distinct_id AND p3.rn = 3 \
                   WHERE p1.rn = 1 GROUP BY p1.ev, p3.place, p2.place, p1.place), \
         top AS (SELECT ev, a, b, c, users, \
                 row_number() OVER (PARTITION BY ev ORDER BY users DESC, c, b, a) AS k FROM paths), \
         reached AS (SELECT event AS ev, count(*) AS reached FROM firsts GROUP BY event) \
         SELECT t.ev AS ev, t.a AS a, t.b AS b, t.c AS c, t.users AS users, r.reached AS reached \
         FROM top t JOIN reached r ON t.ev = r.ev WHERE t.k <= 3 ORDER BY t.ev, t.k"
    );
    let res = q.sql(project, &sql).await?;
    for (feature, ev) in &by_event {
        for r in res
            .rows
            .iter()
            .filter(|r| text(r, "ev").as_deref() == Some(ev.as_str()))
        {
            let users = int(r, "users");
            let reached = int(r, "reached").max(1);
            // Fewer people than an account needs to be shown: their path would
            // tell who they are.
            if users < crate::accounts::MIN_USERS {
                continue;
            }
            let path: Vec<String> = ["a", "b", "c"].iter().filter_map(|k| text(r, k)).collect();
            out.push(Journey {
                success: ev.clone(),
                feature: feature.clone(),
                path,
                users,
                share: users as f64 / reached as f64,
            });
        }
    }
    Ok(out)
}

/// Session KPIs of one side of a flag.
#[derive(Debug, Clone, Default, Serialize)]
pub struct CohortStats {
    /// Distinct users of these sessions (identified people, else every
    /// visitor, D-191); the sessions are everyone's.
    pub users: i64,
    /// Sessions.
    pub sessions: i64,
    /// Mean duration of non-bounce sessions, seconds.
    pub avg_secs: f64,
    /// Feature uses per session.
    pub tasks_per_session: f64,
    /// Share of sessions with an error.
    pub error_rate: f64,
    /// Standard deviation of feature uses per session.
    pub tasks_sd: f64,
    /// The value number (D-165): task completion, else the share of
    /// sessions with a completed task (any feature use).
    pub value: TaskValue,
}

/// Users with a flag on, against everyone else (last 30 days).
#[derive(Debug, Clone, Serialize)]
pub struct FlagCohort {
    /// Flag key.
    pub flag: String,
    /// Sessions where the flag was on.
    pub with: CohortStats,
    /// All other sessions.
    pub without: CohortStats,
    /// p-value of the difference in sessions with errors (`None`: no session
    /// on a side, or no error at all).
    pub p_errors: Option<f64>,
    /// p-value of the difference in tasks per session: shown, not judged
    /// (D-165).
    pub p_tasks: Option<f64>,
    /// p-value of the difference in the value number (two proportions,
    /// D-165).
    pub p_value: Option<f64>,
}

impl FlagCohort {
    /// The 95% interval of the difference in sessions with errors, the flag
    /// on less off.
    #[must_use]
    pub fn errors_interval(&self) -> Option<(f64, f64)> {
        let bad = |s: &CohortStats| (s.error_rate * s.sessions as f64).round() as i64;
        let (w, o) = (&self.with, &self.without);
        crate::stats::difference(bad(w), w.sessions, bad(o), o.sessions)
    }

    /// The same for the value number.
    #[must_use]
    pub fn value_interval(&self) -> Option<(f64, f64)> {
        let (w, o) = (&self.with.value, &self.without.value);
        crate::stats::difference(w.completed, w.started, o.completed, o.started)
    }
}

pub(crate) fn valid_flag(k: &str) -> bool {
    !k.is_empty()
        && k.len() <= 64
        && k.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// One step of a funnel.
#[derive(Debug, Clone, Serialize)]
pub struct FunnelStep {
    /// Event name.
    pub event: String,
    /// Users who reached this step in order.
    pub users: i64,
    /// Share of the first step's users.
    pub conversion: f64,
    /// Median seconds from the previous step (0 for the first).
    pub median_secs: f64,
}

/// A feature's declared steps as a funnel (last 30 days, each step within
/// a day of the first, in order).
#[derive(Debug, Clone, Serialize)]
pub struct Funnel {
    /// Feature key.
    pub feature: String,
    /// The steps.
    pub steps: Vec<FunnelStep>,
}

/// Funnels of users (#1170, D-195) for up to 4 features that declare 2–8 steps (success appended
/// when it is not the last step already).
pub(crate) async fn funnels(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    defs: &[(String, Vec<String>)],
) -> Result<Vec<Funnel>> {
    let q = &q.with_params(&f.params()?);
    let w = f.clause(30)?;
    let runs = defs.iter().take(4).filter(|(_, s)| (2..=8).contains(&s.len())).map(|(feature, steps)| {
        let lit = |e: &str| openlens_sqlgen::quote(e);
        // Each step carries the first step's time (t0) so every later step
        // must happen within a day of starting.
        // Only the steps' events are read (#502): no step looks at others.
        let names = steps.iter().map(|s| lit(s)).collect::<Vec<_>>().join(", ");
        let mut ctes = vec![format!(
            "ev AS (SELECT distinct_id, timestamp, event FROM {src} WHERE {w} AND {USER} AND event IN ({names})), \
             s0 AS (SELECT distinct_id, min(timestamp) AS t, min(timestamp) AS t0 FROM ev WHERE event = {} GROUP BY distinct_id)",
            lit(&steps[0])
        )];
        for (i, step) in steps.iter().enumerate().skip(1) {
            ctes.push(format!(
                "s{i} AS (SELECT e.distinct_id, min(e.timestamp) AS t, min(p.t0) AS t0 FROM ev e \
                 JOIN s{p} p ON e.distinct_id = p.distinct_id \
                 WHERE e.event = {} AND e.timestamp >= p.t AND e.timestamp <= p.t0 + INTERVAL '1 day' \
                 GROUP BY e.distinct_id)",
                lit(step),
                p = i - 1
            ));
        }
        let selects: Vec<String> = (0..steps.len())
            .map(|i| {
                if i == 0 {
                    "SELECT 0 AS step, count(*) AS users, CAST(0.0 AS DOUBLE) AS med FROM s0".to_owned()
                } else {
                    format!(
                        "SELECT {i} AS step, count(*) AS users, \
                         approx_median(date_part('epoch', s{i}.t) - date_part('epoch', s{p}.t)) AS med \
                         FROM s{i} JOIN s{p} ON s{i}.distinct_id = s{p}.distinct_id",
                        p = i - 1
                    )
                }
            })
            .collect();
        let sql = format!("WITH {} {} ORDER BY step", ctes.join(", "), selects.join(" UNION ALL "));
        async move { (feature.clone(), steps.clone(), q.sql(project, &sql).await) }
    });
    let mut out = Vec::new();
    for (feature, steps, res) in futures::future::join_all(runs).await {
        let rows = res?.rows;
        let first = rows.first().map_or(0, |r| int(r, "users")).max(1);
        let steps = steps
            .iter()
            .enumerate()
            .map(|(i, ev)| {
                let r = rows.iter().find(|r| int(r, "step") == i as i64);
                let users = r.map_or(0, |r| int(r, "users"));
                FunnelStep {
                    event: ev.clone(),
                    users,
                    conversion: users as f64 / first as f64,
                    median_secs: r
                        .and_then(|r| r.get("med"))
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0),
                }
            })
            .collect();
        out.push(Funnel { feature, steps });
    }
    Ok(out)
}
