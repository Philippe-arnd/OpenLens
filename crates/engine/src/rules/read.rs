//! What the rules read (#1139): one query per measure, whatever the
//! number of rules, with one column (or one part) per window asked. A
//! rule never holds SQL: its subject is bound (D-027), its window becomes
//! two instants.

use std::collections::{BTreeSet, HashMap};

use chrono::{DateTime, Duration, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use openlens_sqlgen::Params;

use super::Measure;
use crate::dependencies::{self, DependencyStat};
use crate::errors::{FINGERPRINT, INTERRUPTED, SERVER_ID};
use crate::routes::{self, RouteStat};
use crate::{EngineError, NOT_SERVER, Result, before, bind, float, int, text};

/// Route and host statistics are stamped with the start of their window
/// and sent when it ends, ten minutes at most: they are read this many
/// seconds late, so that every window read is closed.
pub(crate) const STATS_LATE: i64 = 600;
/// Rows a grouped read sums before the ones asked are kept.
const GROUPS: usize = 100_000;
/// Rows a read of every route or host keeps.
const ANY_ROWS: usize = 5_000;
/// Error groups read at most, the most users first.
const MAX_ERRORS: usize = 200;
/// How far back an error group was never seen, in days.
pub(crate) const NEW_DAYS: i64 = 30;

/// A window of time, `[from, to)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Slot {
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
}

impl Slot {
    fn late(self) -> Self {
        let d = Duration::seconds(STATS_LATE);
        Self {
            from: self.from - d,
            to: self.to - d,
        }
    }

    /// The condition that a row is in the window.
    fn sql(self) -> String {
        format!(
            "timestamp >= {} AND timestamp < {}",
            before(self.from, 0),
            before(self.to, 0)
        )
    }
}

/// One figure asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ask {
    pub measure: Measure,
    pub subject: Option<String>,
    pub slot: Slot,
    /// With no subject, the routes or hosts under this sample are left
    /// out.
    pub floor: i64,
    /// With no subject, the lowest figure is kept instead of the highest.
    pub lowest: bool,
}

/// One figure read.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Got {
    /// The figure; none when nothing gives one (a share of no request).
    pub value: Option<f64>,
    /// What it was computed from.
    pub sample: i64,
    /// Which route or host, or why there is none.
    pub note: Option<String>,
}

/// An error group first seen lately.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NewError {
    pub fingerprint: String,
    pub sample: String,
    pub first: i64,
    pub users: i64,
}

/// The rows of production that `slots` need, and nothing older.
fn within(slots: &[Slot]) -> Option<String> {
    let from = slots.iter().map(|s| s.from).min()?;
    let to = slots.iter().map(|s| s.to).max()?;
    Some(format!(
        "date >= '{}' AND date <= '{}' AND {} AND environment = 'production'",
        from.format("%Y-%m-%d"),
        to.format("%Y-%m-%d"),
        Slot { from, to }.sql()
    ))
}

/// The figures of `asks`, all of the same `measure`, in their order.
///
/// # Errors
/// A failed query: none of them is known then.
pub(crate) async fn figures(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    measure: Measure,
    asks: &[Ask],
) -> Result<Vec<Got>> {
    match measure {
        Measure::Route5xx | Measure::RouteP95 | Measure::RouteRequests => {
            route_figures(q, project, asks).await
        }
        Measure::DependencyFailures => host_figures(q, project, asks).await,
        Measure::WebVital => vital_figures(q, project, asks).await,
        _ => counted(q, project, map, measure, asks).await,
    }
}

/// The measures counted over the events: one column per window.
async fn counted(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    measure: Measure,
    asks: &[Ask],
) -> Result<Vec<Got>> {
    let slots: Vec<Slot> = asks.iter().map(|a| a.slot).collect();
    let Some(w) = within(&slots) else {
        return Ok(Vec::new());
    };
    let mut params = Params::new();
    let mut notes: Vec<Option<String>> = vec![None; asks.len()];
    let mut cols = Vec::new();
    for (i, a) in asks.iter().enumerate() {
        let s = a.slot.sql();
        cols.push(match measure {
            Measure::ActiveUsers => {
                format!("count(DISTINCT CASE WHEN {s} THEN distinct_id END) AS v{i}")
            }
            Measure::ErrorSessions => format!(
                "count(DISTINCT CASE WHEN {s} AND event = '$error' THEN session_id END) AS v{i}, \
                 count(DISTINCT CASE WHEN {s} THEN session_id END) AS s{i}"
            ),
            Measure::FailedRequests => format!(
                "count(DISTINCT CASE WHEN {s} AND (event = '$error' OR (event = '$request_failed' AND NOT {INTERRUPTED})) \
                 THEN distinct_id END) AS v{i}, count(DISTINCT CASE WHEN {s} THEN distinct_id END) AS s{i}"
            ),
            Measure::SuccessEvent => {
                let key = a.subject.as_deref().unwrap_or_default();
                let feature = map.and_then(|m| {
                    let key = m.current_key(key).unwrap_or(key);
                    m.features.iter().find(|f| f.key == key)
                });
                match feature.and_then(|f| f.success.as_deref()) {
                    Some(e) => {
                        let e = bind(&mut params, e)?;
                        format!("count(CASE WHEN {s} AND event = {e} THEN 1 END) AS v{i}")
                    }
                    None => {
                        if let Some(n) = notes.get_mut(i) {
                            *n = Some(format!("`{key}` has no success event in the feature map"));
                        }
                        format!("count(CASE WHEN false THEN 1 END) AS v{i}")
                    }
                }
            }
            _ => format!("count(CASE WHEN {s} THEN 1 END) AS v{i}"),
        });
    }
    // Events are every event, the team's too: any of them proves the app
    // sends. People and sessions are counted as on the board.
    let who = match measure {
        Measure::ActiveUsers => format!(
            " AND NOT is_internal(distinct_id) AND {}",
            crate::identified(crate::any_person(q, project).await?)
        ),
        Measure::ErrorSessions => {
            " AND NOT is_internal(distinct_id) AND session_id IS NOT NULL AND session_id <> ''"
                .to_owned()
        }
        Measure::FailedRequests => {
            format!(" AND NOT is_internal(distinct_id) AND {NOT_SERVER}")
        }
        Measure::SuccessEvent => " AND NOT is_internal(distinct_id)".to_owned(),
        _ => String::new(),
    };
    let sql = format!("SELECT {} FROM events WHERE {w}{who}", cols.join(", "));
    let rows = q.with_params(&params).sql(project, &sql).await?.rows;
    let none = serde_json::Map::new();
    let r = rows.first().unwrap_or(&none);
    Ok(notes
        .into_iter()
        .enumerate()
        .map(|(i, note)| {
            let (v, s) = (int(r, &format!("v{i}")), int(r, &format!("s{i}")));
            match measure {
                _ if note.is_some() => Got {
                    note,
                    ..Got::default()
                },
                Measure::ErrorSessions => Got {
                    value: (s > 0).then_some(v as f64 * 100.0 / s.max(1) as f64),
                    sample: s,
                    note,
                },
                Measure::FailedRequests => Got {
                    value: Some(v as f64),
                    sample: s,
                    note,
                },
                _ => Got {
                    value: Some(v as f64),
                    sample: v,
                    note,
                },
            }
        })
        .collect())
}

/// p75 of a Web Vital, one branch per window: a percentile cannot be
/// summed.
async fn vital_figures(q: &QueryEngine, project: &str, asks: &[Ask]) -> Result<Vec<Got>> {
    if asks.is_empty() {
        return Ok(Vec::new());
    }
    let mut params = Params::new();
    let mut parts = Vec::new();
    for (i, a) in asks.iter().enumerate() {
        let name = bind(&mut params, a.subject.as_deref().unwrap_or_default())?;
        let w = within(&[a.slot]).unwrap_or_else(|| "false".into());
        parts.push(format!(
            "SELECT {i} AS slot, approx_percentile_cont(vital_value, 0.75) AS p75, count(vital_value) AS n \
             FROM events WHERE {w} AND event = '$vital' AND vital_name = {name} AND {} \
             AND NOT is_internal(distinct_id)",
            crate::vitals::waited()
        ));
    }
    let rows = q
        .with_params(&params)
        .sql(project, &parts.join(" UNION ALL "))
        .await?
        .rows;
    let mut out = vec![Got::default(); asks.len()];
    for r in &rows {
        let n = int(r, "n");
        if let Some(g) = usize::try_from(int(r, "slot"))
            .ok()
            .and_then(|i| out.get_mut(i))
        {
            g.sample = n;
            g.value = (n > 0).then_some(float(r, "p75"));
        }
    }
    Ok(out)
}

/// Windows cut at every start and end asked, so that each row of the
/// statistics is read once and belongs to one part.
struct Parts {
    cuts: Vec<DateTime<Utc>>,
}

impl Parts {
    fn of(slots: &[Slot]) -> Self {
        let cuts: BTreeSet<DateTime<Utc>> = slots.iter().flat_map(|s| [s.from, s.to]).collect();
        Self {
            cuts: cuts.into_iter().collect(),
        }
    }

    /// The part a row is in, by the place of its start in `cuts`.
    fn sql(&self) -> String {
        let whens: Vec<String> = self
            .cuts
            .iter()
            .enumerate()
            .rev()
            .map(|(i, t)| format!("WHEN timestamp >= {} THEN '{i}'", before(*t, 0)))
            .collect();
        format!("CASE {} ELSE '' END", whens.join(" "))
    }

    /// Whether part `i` is inside `slot`.
    fn inside(&self, i: usize, slot: Slot) -> bool {
        self.cuts
            .get(i)
            .is_some_and(|t| *t >= slot.from && *t < slot.to)
    }
}

/// The SQL of `stats` (a grouped read) kept to the `named` subjects, each
/// a bound value of `name`; every one when none is named.
fn only(stats: &str, name: &str, named: &[&str], params: &mut Params) -> Result<String> {
    if named.is_empty() {
        return Ok(format!("SELECT * FROM ({stats}) AS r LIMIT {ANY_ROWS}"));
    }
    let list = named
        .iter()
        .map(|n| bind(params, n))
        .collect::<Result<Vec<_>>>()?;
    Ok(format!(
        "SELECT * FROM ({stats}) AS r WHERE {name} IN ({})",
        list.join(", ")
    ))
}

/// A row of route or host statistics.
trait Stat: Clone {
    fn subject(&self) -> String;
    fn count(&self) -> i64;
    /// It has a name of its own: a rule on every route looks at it.
    fn named(&self) -> bool {
        true
    }
    fn add(&mut self, other: &Self);
    /// Its figure for `m`; none without a request.
    fn figure(&self, m: Measure) -> Option<f64>;
}

impl Stat for RouteStat {
    fn subject(&self) -> String {
        self.name()
    }
    fn count(&self) -> i64 {
        self.requests
    }
    fn named(&self) -> bool {
        !routes::unnamed(&self.route)
    }
    fn add(&mut self, other: &Self) {
        self.merge(other);
    }
    fn figure(&self, m: Measure) -> Option<f64> {
        match m {
            Measure::RouteRequests => Some(self.requests as f64),
            _ if self.requests == 0 => None,
            Measure::RouteP95 => Some(self.p95()),
            _ => Some(self.error_rate() * 100.0),
        }
    }
}

impl Stat for DependencyStat {
    fn subject(&self) -> String {
        self.host.clone()
    }
    fn count(&self) -> i64 {
        self.calls
    }
    fn add(&mut self, other: &Self) {
        self.calls = self.calls.saturating_add(other.calls);
        self.errors = self.errors.saturating_add(other.errors);
        self.no_response = self.no_response.saturating_add(other.no_response);
    }
    fn figure(&self, _: Measure) -> Option<f64> {
        (self.calls > 0).then_some(self.error_rate() * 100.0)
    }
}

/// The figure of `a` from the rows of its measure, each with its part.
fn pick<S: Stat>(a: &Ask, parts: &Parts, rows: &[(usize, S)]) -> Got {
    let slot = a.slot.late();
    let mut by: HashMap<String, S> = HashMap::new();
    for (i, s) in rows {
        let name = s.subject();
        if !parts.inside(*i, slot) || a.subject.as_ref().is_some_and(|x| *x != name) {
            continue;
        }
        by.entry(name)
            .and_modify(|x| x.add(s))
            .or_insert_with(|| s.clone());
    }
    if a.subject.is_some() {
        return by.into_values().next().map_or_else(
            || Got {
                // No request at all is a figure for a count, none for a
                // share.
                value: a.measure.counts().then_some(0.0),
                ..Got::default()
            },
            |s| Got {
                value: s.figure(a.measure),
                sample: s.count(),
                note: None,
            },
        );
    }
    let most = by.values().map(Stat::count).max().unwrap_or(0);
    let mut left: Vec<(f64, String, i64)> = by
        .into_iter()
        .filter(|(_, s)| s.named() && s.count() >= a.floor.max(1))
        .filter_map(|(n, s)| Some((s.figure(a.measure)?, n, s.count())))
        .collect();
    left.sort_by(|x, y| x.0.total_cmp(&y.0).then_with(|| y.1.cmp(&x.1)));
    let worst = if a.lowest { left.first() } else { left.last() };
    worst.map_or(
        Got {
            sample: most,
            ..Got::default()
        },
        |(v, n, c)| Got {
            value: Some(*v),
            sample: *c,
            note: Some(n.clone()),
        },
    )
}

/// The figures of `asks` from the statistics that `sql` and `row` read:
/// one read for the subjects named, one for the rules that name none.
async fn stat_figures<S: Stat>(
    q: &QueryEngine,
    project: &str,
    asks: &[Ask],
    name: &str,
    sql: impl Fn(&str, &str) -> String,
    row: impl Fn(&serde_json::Map<String, serde_json::Value>) -> Option<S>,
) -> Result<Vec<Got>> {
    let mut out = vec![Got::default(); asks.len()];
    for any in [false, true] {
        let these: Vec<(usize, &Ask)> = asks
            .iter()
            .enumerate()
            .filter(|(_, a)| a.subject.is_none() == any)
            .collect();
        let slots: Vec<Slot> = these.iter().map(|(_, a)| a.slot.late()).collect();
        let Some(w) = within(&slots) else { continue };
        let parts = Parts::of(&slots);
        let named: BTreeSet<&str> = these
            .iter()
            .filter_map(|(_, a)| a.subject.as_deref())
            .collect();
        let named: Vec<&str> = named.into_iter().collect();
        let mut params = Params::new();
        let sql = only(&sql(&w, &parts.sql()), name, &named, &mut params)?;
        let rows = q.with_params(&params).sql(project, &sql).await?.rows;
        let rows: Vec<(usize, S)> = rows
            .iter()
            .filter_map(|r| Some((text(r, "part")?.parse().ok()?, row(r)?)))
            .collect();
        for (i, a) in these {
            if let Some(g) = out.get_mut(i) {
                *g = pick(a, &parts, &rows);
            }
        }
    }
    Ok(out)
}

async fn route_figures(q: &QueryEngine, project: &str, asks: &[Ask]) -> Result<Vec<Got>> {
    let keys = HashMap::new();
    stat_figures(
        q,
        project,
        asks,
        "concat(method, ' ', route)",
        |w, part| routes::stats_sql(w, Some(part), GROUPS),
        |r| routes::row_stat(r, &keys),
    )
    .await
}

async fn host_figures(q: &QueryEngine, project: &str, asks: &[Ask]) -> Result<Vec<Got>> {
    stat_figures(
        q,
        project,
        asks,
        "host",
        |w, part| dependencies::stats_sql(w, Some(part), GROUPS),
        dependencies::row_stat,
    )
    .await
}

/// The error groups of production first seen from `from` on, and never
/// in the [`NEW_DAYS`] days before, the most users first.
///
/// # Errors
/// A failed query.
pub(crate) async fn new_errors(
    q: &QueryEngine,
    project: &str,
    from: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<Vec<NewError>> {
    let month = Slot {
        from: now - Duration::days(NEW_DAYS),
        to: now,
    };
    let w = within(&[month]).ok_or(EngineError::InvalidFilter("window"))?;
    let sql = format!(
        "WITH e AS (SELECT nullif(distinct_id, '{SERVER_ID}') AS uid, timestamp, error_message AS msg, \
           error_source AS source FROM events WHERE {w} AND event = '$error' AND NOT is_internal(distinct_id)), \
         g AS (SELECT uid, timestamp, msg, {FINGERPRINT} AS fp FROM e) \
         SELECT fp, min(msg) AS sample, CAST(min(timestamp) AS VARCHAR) AS first_seen, \
         count(DISTINCT uid) AS users FROM g GROUP BY fp HAVING min(timestamp) >= {since} \
         ORDER BY users DESC, fp LIMIT {MAX_ERRORS}",
        since = before(from, 0),
    );
    Ok(q.sql(project, &sql)
        .await?
        .rows
        .iter()
        .filter_map(|r| {
            Some(NewError {
                fingerprint: text(r, "fp")?,
                sample: text(r, "sample").unwrap_or_else(|| "(no message)".into()),
                first: instant(&text(r, "first_seen")?)?,
                users: int(r, "users"),
            })
        })
        .collect())
}

/// A timestamp as the query engine writes it, in Unix seconds.
pub(crate) fn instant(s: &str) -> Option<i64> {
    let s = s.replace('T', " ");
    chrono::NaiveDateTime::parse_from_str(s.get(..19)?, "%Y-%m-%d %H:%M:%S")
        .ok()
        .map(|t| t.and_utc().timestamp())
}
