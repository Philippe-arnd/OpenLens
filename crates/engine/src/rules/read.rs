//! What the rules read (#1139): one query per measure, whatever the
//! number of rules, with one column (or one part) per window asked. A
//! rule never holds SQL: its subject is bound (D-027), its window becomes
//! two instants.

use std::collections::{BTreeSet, HashMap};

use chrono::{DateTime, Duration, NaiveTime, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::{Daily, QueryEngine};
use openlens_sqlgen::Params;

use super::{Measure, Subject};
use crate::dependencies::{self, DependencyStat};
use crate::errors::{FINGERPRINT, INTERRUPTED, SERVER_ID, TRACE_ID};
use crate::population::all_per_day_between;
use crate::routes::{self, RouteStat};
use crate::{EngineError, NOT_SERVER, Result, Span, before, bind, float, int, text};

/// Route and host statistics are stamped with the start of their window
/// and sent when it ends, ten minutes at most: they are read this many
/// seconds late, so that every window read is closed.
pub(crate) const STATS_LATE: i64 = 600;
/// Rows a grouped read sums before the ones asked are kept.
const GROUPS: usize = 100_000;
/// Rows a read of every route or host keeps.
const ANY_ROWS: usize = 10_000;
/// Windows of a history that hold midnight read at once: one a day.
const CUT_AT_ONCE: usize = 7;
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
        self.back(STATS_LATE)
    }

    /// The same window, `secs` earlier.
    pub(super) fn back(self, secs: i64) -> Self {
        let d = Duration::seconds(secs);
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

    pub(super) fn ago(self, now: DateTime<Utc>) -> Span {
        Span {
            start: (now - self.from).num_seconds(),
            end: (now - self.to).num_seconds(),
        }
    }

    /// The windows that `daily` people are counted in, instead of this one:
    /// the fuller of the two is its number. Somebody anonymous has another
    /// id from midnight on (UTC), so a window of a day or less that holds
    /// midnight would count them twice. They are the time since midnight,
    /// and a window as long as this one that ended at midnight: over 24
    /// hours, today and yesterday, as on the board (D-322). None when this
    /// window is read as it is.
    pub(super) fn cut(self, daily: Daily) -> Option<[Self; 2]> {
        let midnight = self.to.date_naive().and_time(NaiveTime::MIN).and_utc();
        let long = self.to - self.from;
        let twice = daily.on() && long <= Duration::days(1);
        (twice && self.from < midnight && midnight < self.to).then(|| {
            [
                Self {
                    from: midnight - long,
                    to: midnight,
                },
                Self {
                    from: midnight,
                    to: self.to,
                },
            ]
        })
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
    /// The figure; none when nothing gives one (a share of no request). An
    /// average of people is not rounded ([`super::pass::judge`] shows it as
    /// whole people).
    pub value: Option<f64>,
    /// What it was computed from.
    pub sample: i64,
    /// Which route or host, or why there is none.
    pub note: Option<String>,
    /// There were too many routes or hosts to read: the worst one may be
    /// missing, so it says nothing.
    pub unread: bool,
    /// When the last thing counted came (Unix seconds), for a count.
    pub last: Option<i64>,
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
pub(super) fn within(slots: &[Slot]) -> Option<String> {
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
        m if m.by_feature() => super::features::figures(q, project, map, m, asks).await,
        _ => counted(q, project, map, measure, asks).await,
    }
}

/// Who and what a counted measure reads. Events are every event, the
/// team's too: any of them proves the app sends. People and sessions are
/// counted as on the board.
fn who(measure: Measure) -> String {
    match measure {
        Measure::ActiveUsers => format!(" AND NOT is_internal(distinct_id) AND {}", crate::USER),
        Measure::ErrorSessions => {
            " AND NOT is_internal(distinct_id) AND session_id IS NOT NULL AND session_id <> ''"
                .to_owned()
        }
        Measure::FailedRequests => {
            format!(" AND NOT is_internal(distinct_id) AND {NOT_SERVER}")
        }
        Measure::SuccessEvent => " AND NOT is_internal(distinct_id)".to_owned(),
        _ => String::new(),
    }
}

/// Whether a counted measure counts people.
pub(super) fn of_people(measure: Measure) -> bool {
    matches!(measure, Measure::ActiveUsers | Measure::FailedRequests)
}

/// A request that failed, not by the visitor's doing, or an error.
fn failed() -> String {
    format!("(event = '$error' OR (event = '$request_failed' AND NOT {INTERRUPTED}))")
}

/// The figure of a counted measure: `v` counted, out of `s`.
fn figure(measure: Measure, v: i64, s: i64) -> Got {
    match measure {
        Measure::ErrorSessions => Got {
            value: (s > 0).then_some(v as f64 * 100.0 / s.max(1) as f64),
            sample: s,
            ..Got::default()
        },
        Measure::FailedRequests => Got {
            value: Some(v as f64),
            sample: s,
            ..Got::default()
        },
        _ => Got {
            value: Some(v as f64),
            sample: v,
            ..Got::default()
        },
    }
}

/// [`figure`] of people over `span`, counted by `daily` once a day: the value is
/// their average, not rounded, and the sample is the one to show.
fn figure_of_people(measure: Measure, daily: Daily, span: Span, v: i64, s: i64) -> Got {
    // Everybody can meet a request that failed.
    let daily = match measure {
        Measure::FailedRequests => daily.of_all(),
        _ => daily,
    };
    Got {
        value: Some(span.average(daily, v)),
        ..figure(measure, span.mean(daily, v), span.mean(daily, s))
    }
}

/// The success event of the feature `key`, when the map gives one.
pub(crate) fn success<'a>(map: Option<&'a FeatureMap>, key: &str) -> Option<&'a str> {
    let map = map?;
    let key = map.current_key(key).unwrap_or(key);
    let f = map.features.iter().find(|f| f.key == key)?;
    f.success.as_deref()
}

/// The measures counted over the events: one column per window.
async fn counted(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    measure: Measure,
    asks: &[Ask],
) -> Result<Vec<Got>> {
    let daily = if of_people(measure) {
        q.daily(project).await?
    } else {
        Daily::default()
    };
    let slots: Vec<Slot> = asks
        .iter()
        .flat_map(|a| a.slot.cut(daily).map_or_else(|| vec![a.slot], Vec::from))
        .collect();
    let Some(w) = within(&slots) else {
        return Ok(Vec::new());
    };
    let mut params = Params::new();
    let mut notes: Vec<Option<String>> = vec![None; asks.len()];
    let mut cols = Vec::new();
    let now = Utc::now();
    // How many people are in a window, of the rows that `only` keeps: with
    // anonymous users each one once a day, before the average.
    let people = |slot: Slot, only: &str| {
        let of = |s: Slot| {
            let s = s.sql();
            format!("count(DISTINCT CASE WHEN {s}{only} THEN on_day(distinct_id, timestamp) END)")
        };
        match slot.cut(daily) {
            Some([before, since]) => format!("greatest({}, {})", of(before), of(since)),
            None => of(slot),
        }
    };
    let last = |i: usize, s: &str, only: &str| {
        format!(", CAST(max(CASE WHEN {s}{only} THEN timestamp END) AS VARCHAR) AS l{i}")
    };
    for (i, a) in asks.iter().enumerate() {
        let s = a.slot.sql();
        cols.push(match measure {
            Measure::ActiveUsers => format!("{} AS v{i}{}", people(a.slot, ""), last(i, &s, "")),
            Measure::ErrorSessions => format!(
                "count(DISTINCT CASE WHEN {s} AND event = '$error' THEN session_id END) AS v{i}, \
                 count(DISTINCT CASE WHEN {s} THEN session_id END) AS s{i}"
            ),
            Measure::FailedRequests => format!(
                "{} AS v{i}, {} AS s{i}",
                people(a.slot, &format!(" AND {}", failed())),
                people(a.slot, "")
            ),
            Measure::SuccessEvent => {
                let key = a.subject.as_deref().unwrap_or_default();
                match success(map, key) {
                    Some(e) => {
                        let e = bind(&mut params, e)?;
                        let only = format!(" AND event = {e}");
                        let last = last(i, &s, &only);
                        format!("count(CASE WHEN {s}{only} THEN 1 END) AS v{i}{last}")
                    }
                    None => {
                        if let Some(n) = notes.get_mut(i) {
                            *n = Some(format!("`{key}` has no success event in the feature map"));
                        }
                        format!("count(CASE WHEN false THEN 1 END) AS v{i}")
                    }
                }
            }
            _ => format!("count(CASE WHEN {s} THEN 1 END) AS v{i}{}", last(i, &s, "")),
        });
    }
    let who = who(measure);
    let sql = format!("SELECT {} FROM events WHERE {w}{who}", cols.join(", "));
    let rows = q.with_params(&params).sql(project, &sql).await?.rows;
    let none = serde_json::Map::new();
    let r = rows.first().unwrap_or(&none);
    Ok(notes
        .into_iter()
        .zip(asks)
        .enumerate()
        .map(|(i, (note, a))| {
            let (v, s) = (int(r, &format!("v{i}")), int(r, &format!("s{i}")));
            let got = match measure {
                _ if note.is_some() => Got {
                    note,
                    ..Got::default()
                },
                m if of_people(m) && a.slot.cut(daily).is_none() => {
                    figure_of_people(m, daily, a.slot.ago(now), v, s)
                }
                m => figure(m, v, s),
            };
            Got {
                last: text(r, &format!("l{i}")).and_then(|t| instant(&t)),
                ..got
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
                ..Got::default()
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
            ..Got::default()
        },
    )
}

/// The statistics of some windows, by part.
struct StatRows<S> {
    parts: Parts,
    rows: Vec<(usize, S)>,
    /// Every subject was asked, and there are more rows than one read holds.
    cut: bool,
}

/// The rows of `slots` that `sql` and `row` read, for the `named` subjects;
/// every one when none is named.
async fn stat_rows<S: Stat>(
    q: &QueryEngine,
    project: &str,
    slots: &[Slot],
    name: &str,
    named: &[&str],
    sql: &impl Fn(&str, &str) -> String,
    row: &impl Fn(&serde_json::Map<String, serde_json::Value>) -> Option<S>,
) -> Result<StatRows<S>> {
    let parts = Parts::of(slots);
    let w = within(slots).ok_or(EngineError::InvalidFilter("window"))?;
    let mut params = Params::new();
    let sql = only(&sql(&w, &parts.sql()), name, named, &mut params)?;
    let r = q.with_params(&params).sql(project, &sql).await?;
    Ok(StatRows {
        parts,
        cut: named.is_empty() && (r.truncated || r.rows.len() >= ANY_ROWS),
        rows: r
            .rows
            .iter()
            .filter_map(|r| Some((text(r, "part")?.parse().ok()?, row(r)?)))
            .collect(),
    })
}

/// The figures of `asks` from the statistics that `sql` and `row` read:
/// one read for the subjects named, one for the rules that name none. When
/// that one is cut, each of these rules reads its own window: one row per
/// route or host. Cut again, the rule is not read.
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
        if these.is_empty() {
            continue;
        }
        let slots: Vec<Slot> = these.iter().map(|(_, a)| a.slot.late()).collect();
        let named: BTreeSet<&str> = these
            .iter()
            .filter_map(|(_, a)| a.subject.as_deref())
            .collect();
        let named: Vec<&str> = named.into_iter().collect();
        let all = stat_rows(q, project, &slots, name, &named, &sql, &row).await?;
        for (i, a) in these {
            let got = if all.cut {
                let own = [a.slot.late()];
                let alone = stat_rows(q, project, &own, name, &[], &sql, &row).await?;
                if alone.cut {
                    Got {
                        unread: true,
                        ..Got::default()
                    }
                } else {
                    pick(a, &alone.parts, &alone.rows)
                }
            } else {
                pick(a, &all.parts, &all.rows)
            };
            if let Some(g) = out.get_mut(i) {
                *g = got;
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
        "WITH e AS (SELECT on_day(nullif(distinct_id, '{SERVER_ID}'), timestamp) AS uid, timestamp, error_message AS msg, \
           error_source AS source FROM events WHERE {w} AND event = '$error' AND NOT is_internal(distinct_id)), \
         g AS (SELECT uid, timestamp, msg, {FINGERPRINT} AS fp FROM e) \
         SELECT fp, min(msg) AS sample, CAST(min(timestamp) AS VARCHAR) AS first_seen, \
         {users} AS users FROM g GROUP BY fp HAVING min(timestamp) >= {since} \
         ORDER BY users DESC, fp LIMIT {MAX_ERRORS}",
        users = all_per_day_between("count(DISTINCT uid)", "min(timestamp)", "max(timestamp)"),
        since = before(from, 0),
    );
    Ok(rows_of(&q.sql(project, &sql).await?.rows))
}

fn rows_of(rows: &[serde_json::Map<String, serde_json::Value>]) -> Vec<NewError> {
    rows.iter()
        .filter_map(|r| {
            Some(NewError {
                fingerprint: text(r, "fp")?,
                sample: text(r, "sample").unwrap_or_else(|| "(no message)".into()),
                first: instant(&text(r, "first_seen")?)?,
                users: int(r, "users"),
            })
        })
        .collect()
}

/// A timestamp as the query engine writes it, in Unix seconds.
pub(crate) fn instant(s: &str) -> Option<i64> {
    let s = s.replace('T', " ");
    chrono::NaiveDateTime::parse_from_str(s.get(..19)?, "%Y-%m-%d %H:%M:%S")
        .ok()
        .map(|t| t.and_utc().timestamp())
}

/// Windows of the same length, side by side: `n` of them from `origin`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Grid {
    pub origin: DateTime<Utc>,
    /// Their length, in seconds.
    pub step: i64,
    pub n: i64,
}

impl Grid {
    /// The start of window `i`.
    pub fn at(&self, i: i64) -> DateTime<Utc> {
        self.origin + Duration::seconds(i * self.step)
    }

    pub(super) fn all(&self) -> Slot {
        Slot {
            from: self.origin,
            to: self.at(self.n),
        }
    }

    /// The window a row is in.
    pub(super) fn sql(&self) -> String {
        format!(
            "CAST(floor((date_part('epoch', timestamp) - {}.0) / {}.0) AS BIGINT)",
            self.origin.timestamp(),
            self.step
        )
    }
}

/// The figure of a rule in each window of `g`, from one grouped read.
///
/// # Errors
/// A failed query, or more rows than one read holds.
pub(crate) async fn series(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    ask: &Ask,
    g: &Grid,
) -> Result<Vec<Got>> {
    let m = ask.measure;
    let empty = Got {
        value: m.counts().then_some(0.0),
        ..Got::default()
    };
    let n = usize::try_from(g.n).unwrap_or(0);
    let mut out = vec![empty; n];
    let Some(w) = within(&[g.all()]) else {
        return Ok(out);
    };
    if m.by_feature() {
        return super::features::series(q, project, map, ask, g).await;
    }
    let mut params = Params::new();
    let part = format!("CAST({} AS VARCHAR)", g.sql());
    let subject = ask.subject.as_deref();
    let named: Vec<&str> = subject.into_iter().collect();
    let sql = match m {
        Measure::Route5xx | Measure::RouteP95 | Measure::RouteRequests => only(
            &routes::stats_sql(&w, Some(&part), GROUPS),
            "concat(method, ' ', route)",
            &named,
            &mut params,
        )?,
        Measure::DependencyFailures => only(
            &dependencies::stats_sql(&w, Some(&part), GROUPS),
            "host",
            &named,
            &mut params,
        )?,
        _ => {
            let who = who(m);
            let (cols, only) = match m {
                Measure::ActiveUsers => {
                    let of = "count(DISTINCT on_day(distinct_id, timestamp)) AS v";
                    (of.to_owned(), String::new())
                }
                Measure::ErrorSessions => (
                    "count(DISTINCT CASE WHEN event = '$error' THEN session_id END) AS v, \
                     count(DISTINCT session_id) AS s"
                        .to_owned(),
                    String::new(),
                ),
                Measure::FailedRequests => (
                    format!(
                        "count(DISTINCT CASE WHEN {} THEN on_day(distinct_id, timestamp) END) AS v, \
                         count(DISTINCT on_day(distinct_id, timestamp)) AS s",
                        failed()
                    ),
                    String::new(),
                ),
                Measure::SuccessEvent => {
                    let Some(e) = success(map, subject.unwrap_or_default()) else {
                        return Err(EngineError::InvalidFilter(
                            "the feature has no success event in the map",
                        ));
                    };
                    let e = bind(&mut params, e)?;
                    ("count(*) AS v".to_owned(), format!(" AND event = {e}"))
                }
                Measure::WebVital => {
                    let name = bind(&mut params, subject.unwrap_or_default())?;
                    (
                        "approx_percentile_cont(vital_value, 0.75) AS p75, count(vital_value) AS s"
                            .to_owned(),
                        format!(
                            " AND event = '$vital' AND vital_name = {name} AND {} \
                             AND NOT is_internal(distinct_id)",
                            crate::vitals::waited()
                        ),
                    )
                }
                _ => ("count(*) AS v".to_owned(), String::new()),
            };
            format!(
                "SELECT part, {cols} FROM (SELECT *, {part} AS part FROM events WHERE {w}{who}{only}) AS e \
                 GROUP BY part"
            )
        }
    };
    let r = q.with_params(&params).sql(project, &sql).await?;
    let (daily, now) = (q.daily(project).await?, Utc::now());
    let cut = named.is_empty()
        && matches!(m.subject(), Subject::AnyRoute | Subject::AnyHost)
        && r.rows.len() >= ANY_ROWS;
    if r.truncated || cut {
        return Err(EngineError::InvalidFilter(
            "too much to read at once: name one route or host, or take a longer window",
        ));
    }
    let keys = HashMap::new();
    let mut routes: HashMap<usize, Vec<(usize, RouteStat)>> = HashMap::new();
    let mut hosts: HashMap<usize, Vec<(usize, DependencyStat)>> = HashMap::new();
    for row in &r.rows {
        let Some(i) = text(row, "part")
            .and_then(|p| p.parse::<usize>().ok())
            .filter(|i| *i < n)
        else {
            continue;
        };
        match m {
            Measure::Route5xx | Measure::RouteP95 | Measure::RouteRequests => {
                if let Some(s) = routes::row_stat(row, &keys) {
                    routes.entry(i).or_default().push((0, s));
                }
            }
            Measure::DependencyFailures => {
                if let Some(s) = dependencies::row_stat(row) {
                    hosts.entry(i).or_default().push((0, s));
                }
            }
            Measure::WebVital => {
                let s = int(row, "s");
                if let Some(g) = out.get_mut(i) {
                    g.sample = s;
                    g.value = (s > 0).then_some(float(row, "p75"));
                }
            }
            _ => {
                if let Some(o) = out.get_mut(i) {
                    let (v, s) = (int(row, "v"), int(row, "s"));
                    let at = i64::try_from(i).unwrap_or(i64::MAX);
                    let slot = Slot {
                        from: g.at(at),
                        to: g.at(at.saturating_add(1)),
                    };
                    *o = if of_people(m) {
                        figure_of_people(m, daily, slot.ago(now), v, s)
                    } else {
                        figure(m, v, s)
                    };
                }
            }
        }
    }
    if of_people(m) {
        // The windows that midnight cuts, some days at a time: each is a few
        // columns of one read.
        let cut: Vec<(usize, Ask)> = (0..g.n)
            .filter_map(|i| {
                let slot = Slot {
                    from: g.at(i),
                    to: g.at(i + 1),
                };
                slot.cut(daily)?;
                Some((
                    usize::try_from(i).ok()?,
                    Ask {
                        slot,
                        ..ask.clone()
                    },
                ))
            })
            .collect();
        for some in cut.chunks(CUT_AT_ONCE) {
            let asks: Vec<Ask> = some.iter().map(|(_, a)| a.clone()).collect();
            let got = counted(q, project, map, m, &asks).await?;
            for ((i, _), got) in some.iter().zip(got) {
                if let Some(o) = out.get_mut(*i) {
                    *o = got;
                }
            }
        }
    }
    // Each window is one part of its own.
    let one = Parts {
        cuts: vec![ask.slot.late().from],
    };
    for (i, rows) in routes {
        if let Some(g) = out.get_mut(i) {
            *g = pick(ask, &one, &rows);
        }
    }
    for (i, rows) in hosts {
        if let Some(g) = out.get_mut(i) {
            *g = pick(ask, &one, &rows);
        }
    }
    Ok(out)
}

/// The windows of `g` that hold a failed request with a trace id, the
/// latest first: the only ones where somebody can be shown not to have
/// reached the server (D-157).
///
/// # Errors
/// A failed query.
pub(crate) async fn traced(q: &QueryEngine, project: &str, g: &Grid) -> Result<Vec<i64>> {
    let Some(w) = within(&[g.all()]) else {
        return Ok(Vec::new());
    };
    let sql = format!(
        "SELECT DISTINCT {} AS part FROM events WHERE {w} AND event = '$request_failed' \
         AND NOT {INTERRUPTED} AND {TRACE_ID} IS NOT NULL ORDER BY part DESC",
        g.sql()
    );
    let rows = q.sql(project, &sql).await?.rows;
    Ok(rows.iter().map(|r| int(r, "part")).collect())
}

/// When the project's production events start, looking back a month
/// before `from`: whether an app was there then, even a quiet one.
///
/// # Errors
/// A failed query.
pub(crate) async fn first_event(
    q: &QueryEngine,
    project: &str,
    from: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<Option<DateTime<Utc>>> {
    let from = from - Duration::days(NEW_DAYS);
    let Some(w) = within(&[Slot { from, to: now }]) else {
        return Ok(None);
    };
    let sql = format!("SELECT CAST(min(timestamp) AS VARCHAR) AS first_seen FROM events WHERE {w}");
    Ok(q.sql(project, &sql)
        .await?
        .rows
        .first()
        .and_then(|r| instant(&text(r, "first_seen")?))
        .and_then(|t| DateTime::from_timestamp(t, 0)))
}

/// The error groups first seen from `from` on, and never in the
/// [`NEW_DAYS`] days before, with the people who met each within `window`
/// seconds of its first time.
///
/// # Errors
/// A failed query.
pub(crate) async fn first_errors(
    q: &QueryEngine,
    project: &str,
    from: DateTime<Utc>,
    now: DateTime<Utc>,
    window: i64,
) -> Result<Vec<NewError>> {
    let read = Slot {
        from: from - Duration::days(NEW_DAYS),
        to: now,
    };
    let w = within(&[read]).ok_or(EngineError::InvalidFilter("window"))?;
    let soon = format!("g.timestamp < f.first + INTERVAL '{window} seconds'");
    let sql = format!(
        "WITH e AS (SELECT on_day(nullif(distinct_id, '{SERVER_ID}'), timestamp) AS uid, timestamp, error_message AS msg, \
           error_source AS source FROM events WHERE {w} AND event = '$error' AND NOT is_internal(distinct_id)), \
         g AS (SELECT uid, timestamp, msg, {FINGERPRINT} AS fp FROM e), \
         f AS (SELECT fp, min(timestamp) AS first, min(msg) AS sample FROM g GROUP BY fp \
           HAVING min(timestamp) >= {since}) \
         SELECT f.fp AS fp, f.sample AS sample, CAST(f.first AS VARCHAR) AS first_seen, \
         {users} AS users \
         FROM g JOIN f ON g.fp = f.fp GROUP BY f.fp, f.sample, f.first ORDER BY users DESC LIMIT 1000",
        users = all_per_day_between(
            &format!("count(DISTINCT CASE WHEN {soon} THEN g.uid END)"),
            "f.first",
            &format!("max(CASE WHEN {soon} THEN g.timestamp END)")
        ),
        since = before(from, 0),
    );
    Ok(rows_of(&q.sql(project, &sql).await?.rows))
}
