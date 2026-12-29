//! The five measures of a feature that its `targets` name in the map
//! (#1112, D-205): task completion, sessions without an error, the speed
//! of its slowest page and its mean rating. Each is one query, whatever
//! the number of features and windows asked, with the definitions of
//! [`crate::feature_health`]. No recording and no feedback text is read.
//!
//! The rules read them ([`figures`], [`series`]), and the weekly digest
//! lists the targets missed ([`below`]).
//!
//! A session counts for a task once it has been quiet for 30 minutes
//! (D-252). A window of [`Measure::Completion`] is therefore read 30
//! minutes late, so that a short one still holds sessions that are over,
//! and a session that went on after it is left out ([`Parts::over`]).
//!
//! One difference with feature health: a rating counts for the feature it
//! names, else for its page's. The words of its text are not looked at.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{DateTime, Duration, Utc};
use openlens_featuremap::{Feature, FeatureMap};
use openlens_query::QueryEngine;
use openlens_sqlgen::Params;
use serde::Serialize;

use super::read::{Ask, Got, Grid, Slot, within};
use super::{Condition, Measure};
use crate::feature_health::{MAX_PAGES, targets};
use crate::maphealth::ROUTE_SQL;
use crate::session_over::SESSION_OVER_SECS;
use crate::{EngineError, Result, before, bind, float, int, text};

/// Shares and ratings closer than this are equal.
const EPSILON: f64 = 1e-9;

/// A figure of one feature, or of one of its pages, in one part.
struct Row {
    feature: String,
    /// What is counted or summed, or the p75 of the page.
    v: f64,
    /// Out of how many.
    s: i64,
    page: Option<String>,
}

/// The windows of one read.
struct Parts {
    /// Per read of the events: an expression that names the window of a
    /// row, and the condition of the rows.
    reads: Vec<(String, String)>,
    /// For [`Measure::Completion`]: whether the session of a run (`part`,
    /// `last_ts` its last event there, `next_ts` its first event in a
    /// later window) was over 30 minutes after the end of its window, when
    /// that window is judged. The rows read go up to that instant.
    over: String,
}

/// How late the windows of `m` are read, in seconds.
fn late(m: Measure) -> i64 {
    if m == Measure::Completion {
        SESSION_OVER_SECS
    } else {
        0
    }
}

impl Parts {
    /// Each of `slots`, by its place.
    fn slots(m: Measure, slots: &[Slot]) -> Self {
        let whens: Vec<String> = slots
            .iter()
            .enumerate()
            .map(|(i, s)| format!("WHEN '{i}' THEN {}", before(s.to, late(m))))
            .collect();
        Self {
            reads: slots
                .iter()
                .enumerate()
                .filter_map(|(i, s)| {
                    let from = s.back(late(m)).from;
                    Some((format!("'{i}'"), within(&[Slot { from, to: s.to }])?))
                })
                .collect(),
            over: format!("last_ts < CASE part {} END", whens.join(" ")),
        }
    }

    /// The windows of `g`, by their number.
    fn grid(m: Measure, g: &Grid) -> Self {
        let read = Grid {
            origin: g.origin - Duration::seconds(late(m)),
            ..*g
        };
        let from = read.origin;
        let to = g.all().to;
        Self {
            reads: within(&[Slot { from, to }])
                .map(|w| (format!("CAST({} AS VARCHAR)", read.sql()), w))
                .into_iter()
                .collect(),
            over: format!(
                "(next_ts IS NULL OR date_part('epoch', next_ts) >= \
                 {}.0 + (CAST(part AS BIGINT) + 1) * {}.0)",
                g.origin.timestamp(),
                g.step
            ),
        }
    }
}

/// The measure of the map's target `name`, and when it is missed.
pub(crate) fn of_target(name: &str) -> Option<(Measure, Condition)> {
    Some(match name {
        "completion" => (Measure::Completion, Condition::Below),
        "error_free_sessions" => (Measure::ErrorFreeSessions, Condition::Below),
        "lcp_p75_ms" => (Measure::FeatureLcp, Condition::Above),
        "inp_p75_ms" => (Measure::FeatureInp, Condition::Above),
        "rating" => (Measure::Rating, Condition::Below),
        _ => return None,
    })
}

/// The `min_sample` a draft proposes for the target's rule, which whoever
/// accepts it can change: ratings are rarer than sessions. The digest has
/// none, it says the sample (D-215).
pub(crate) fn needed(m: Measure) -> i64 {
    match m {
        Measure::FeatureLcp | Measure::FeatureInp => 8,
        Measure::Rating => 5,
        _ => 10,
    }
}

/// A target as the value of a rule: shares in percent.
pub(crate) fn rule_value(m: Measure, target: f64) -> f64 {
    if m.percent() {
        (target * 1e8).round() / 1e6
    } else {
        target
    }
}

/// The feature `key` names, when the measure can be read for it; else why
/// not.
fn feature<'a>(
    map: Option<&'a FeatureMap>,
    m: Measure,
    key: &str,
) -> std::result::Result<&'a Feature, String> {
    let f = map
        .and_then(|map| {
            let key = map.current_key(key)?;
            map.features.iter().find(|f| f.key == key)
        })
        .ok_or_else(|| format!("`{key}` is not in the feature map"))?;
    if m == Measure::Completion && f.success.is_none() {
        return Err(format!("`{key}` has no success event in the feature map"));
    }
    Ok(f)
}

/// The rows of `features` in each part.
async fn rows(
    q: &QueryEngine,
    project: &str,
    map: &FeatureMap,
    m: Measure,
    features: &[&Feature],
    parts: &Parts,
) -> Result<HashMap<usize, Vec<Row>>> {
    if features.is_empty() || parts.reads.is_empty() {
        return Ok(HashMap::new());
    }
    let src = crate::source(Some(map));
    let (cols, only) = match m {
        Measure::Completion => (
            "session_id, event, feature, timestamp",
            "session_id IS NOT NULL",
        ),
        Measure::Rating => (
            "event, feature, properties",
            "event = '$feedback' AND properties IS NOT NULL",
        ),
        Measure::ErrorFreeSessions => (
            "session_id, event, path, feature",
            "(session_id IS NOT NULL OR path IS NOT NULL)",
        ),
        _ => (
            "event, path, feature, vital_name, vital_value, vital_render_delay",
            "path IS NOT NULL",
        ),
    };
    let e = parts
        .reads
        .iter()
        .map(|(part, w)| {
            format!(
                "SELECT {cols}, {part} AS part FROM {src} \
                 WHERE {w} AND NOT is_internal(distinct_id) AND {only}"
            )
        })
        .collect::<Vec<_>>()
        .join(" UNION ALL ");
    let mut params = Params::new();
    // The rating's own feature may be a former key; the map's rules give
    // the current one for the rest.
    let mut keys: BTreeSet<&str> = features.iter().map(|f| f.key.as_str()).collect();
    if m == Measure::Rating {
        keys.extend(
            features
                .iter()
                .flat_map(|f| &f.renamed_from)
                .map(String::as_str),
        );
    }
    let list = keys
        .into_iter()
        .map(|k| bind(&mut params, k))
        .collect::<Result<Vec<_>>>()?
        .join(", ");
    // The most used pages of each feature, as feature health takes them:
    // the addresses of one route are one page.
    let pages = format!(
        "seen AS (SELECT part, feature, page, sum(n) AS n FROM \
           (SELECT part, feature, {ROUTE_SQL} AS page, n FROM \
             (SELECT part, feature, path, count(*) AS n FROM e \
              WHERE feature IN ({list}) AND path IS NOT NULL GROUP BY part, feature, path) AS a) AS b \
           GROUP BY part, feature, page), \
         pages AS (SELECT part, feature, page FROM (SELECT part, feature, page, \
           row_number() OVER (PARTITION BY part, feature ORDER BY n DESC, page) AS rk FROM seen) AS r \
           WHERE rk <= {MAX_PAGES})"
    );
    let sql = match m {
        Measure::Completion => {
            let mut done = Vec::new();
            for f in features {
                if let Some(ok) = &f.success {
                    let (k, ok) = (bind(&mut params, &f.key)?, bind(&mut params, ok)?);
                    done.push(format!("(feature = {k} AND event = {ok})"));
                }
            }
            format!(
                "WITH e AS ({e}), \
                 r AS (SELECT part, feature, session_id, min(timestamp) AS first_ts, \
                   max(timestamp) AS last_ts, max(CASE WHEN {} THEN 1 ELSE 0 END) AS ok \
                   FROM e WHERE feature IN ({list}) GROUP BY part, feature, session_id), \
                 n AS (SELECT part, feature, ok, last_ts, lead(first_ts) \
                   OVER (PARTITION BY feature, session_id ORDER BY first_ts) AS next_ts FROM r) \
                 SELECT part, feature, count(*) AS s, sum(ok) AS v FROM n WHERE {} \
                 GROUP BY part, feature",
                done.join(" OR "),
                parts.over
            )
        }
        Measure::ErrorFreeSessions => format!(
            "WITH e AS ({e}), {pages}, \
             used AS (SELECT DISTINCT part, feature, session_id FROM e \
               WHERE feature IN ({list}) AND session_id IS NOT NULL), \
             bad AS (SELECT part, feature, session_id FROM e \
                 WHERE event = '$error' AND feature IN ({list}) AND session_id IS NOT NULL \
               UNION SELECT x.part, p.feature, x.session_id FROM \
                 (SELECT part, session_id, {ROUTE_SQL} AS page FROM e \
                  WHERE event = '$error' AND session_id IS NOT NULL) AS x \
                 JOIN pages AS p ON x.part = p.part AND x.page = p.page) \
             SELECT u.part AS part, u.feature AS feature, count(*) AS s, \
               count(*) - count(b.session_id) AS v FROM used AS u \
             LEFT JOIN bad AS b ON u.part = b.part AND u.feature = b.feature \
               AND u.session_id = b.session_id GROUP BY u.part, u.feature"
        ),
        Measure::Rating => format!(
            "WITH e AS ({e}), r AS (SELECT part, coalesce({}, feature) AS feature, {} AS rating FROM e) \
             SELECT part, feature, CAST(sum(rating) AS DOUBLE) AS v, count(*) AS s FROM r \
             WHERE rating IS NOT NULL AND feature IN ({list}) GROUP BY part, feature",
            crate::feedback::about_sql(),
            crate::feedback::rating_sql()
        ),
        _ => format!(
            "WITH e AS ({e}), {pages} \
             SELECT p.part AS part, p.feature AS feature, p.page AS page, \
               approx_percentile_cont(v.x, 0.75) AS v, count(*) AS s \
             FROM (SELECT part, {ROUTE_SQL} AS page, vital_value AS x FROM e WHERE event = '$vital' \
               AND vital_name = '{}' AND vital_value IS NOT NULL AND {}) AS v \
             JOIN pages AS p ON v.part = p.part AND v.page = p.page \
             GROUP BY p.part, p.feature, p.page",
            if m == Measure::FeatureInp {
                "INP"
            } else {
                "LCP"
            },
            crate::vitals::waited()
        ),
    };
    let r = q.with_params(&params).sql(project, &sql).await?;
    if r.truncated {
        return Err(EngineError::InvalidFilter(
            "too much to read at once: take a longer window",
        ));
    }
    let mut out: HashMap<usize, Vec<Row>> = HashMap::new();
    for x in &r.rows {
        let Some((part, key)) = text(x, "part")
            .and_then(|p| p.parse::<usize>().ok())
            .zip(text(x, "feature"))
        else {
            continue;
        };
        out.entry(part).or_default().push(Row {
            feature: map.current_key(&key).unwrap_or(&key).to_owned(),
            v: float(x, "v"),
            s: int(x, "s"),
            page: text(x, "page"),
        });
    }
    Ok(out)
}

/// The figure of `a` for the feature `key` in the rows of one part.
fn got(a: &Ask, key: &str, rows: &[Row]) -> Got {
    let mine = rows.iter().filter(|r| r.feature == key);
    if matches!(a.measure, Measure::FeatureLcp | Measure::FeatureInp) {
        // The slowest of its pages with enough measurements.
        let mut most = 0;
        let mut worst: Option<&Row> = None;
        for r in mine {
            most = most.max(r.s);
            let further = worst.is_none_or(|w| if a.lowest { r.v < w.v } else { r.v > w.v });
            if r.s >= a.floor.max(1) && further {
                worst = Some(r);
            }
        }
        return worst.map_or(
            Got {
                sample: most,
                ..Got::default()
            },
            |r| Got {
                value: Some(r.v),
                sample: r.s,
                note: r.page.as_deref().map(crate::digest_week::clean),
            },
        );
    }
    let (v, s) = mine.fold((0.0, 0), |(v, s), r| (v + r.v, s + r.s));
    let of = if a.measure == Measure::Rating {
        1.0
    } else {
        100.0
    };
    Got {
        value: (s > 0).then_some(v * of / s.max(1) as f64),
        sample: s,
        note: None,
    }
}

/// The figures of `asks`, all of the same `measure`, in their order.
///
/// # Errors
/// A failed query.
pub(crate) async fn figures(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    measure: Measure,
    asks: &[Ask],
) -> Result<Vec<Got>> {
    let slots: BTreeSet<Slot> = asks.iter().map(|a| a.slot).collect();
    let slots: Vec<Slot> = slots.into_iter().collect();
    let parts = Parts::slots(measure, &slots);
    let named: Vec<_> = asks
        .iter()
        .map(|a| feature(map, measure, a.subject.as_deref().unwrap_or_default()))
        .collect();
    let mut once: BTreeMap<&str, &Feature> = BTreeMap::new();
    for f in named.iter().flatten() {
        once.insert(f.key.as_str(), *f);
    }
    let features: Vec<&Feature> = once.into_values().collect();
    let by = match map {
        Some(map) => rows(q, project, map, measure, &features, &parts).await?,
        None => HashMap::new(),
    };
    Ok(asks
        .iter()
        .zip(named)
        .map(|(a, f)| match f {
            Ok(f) => {
                let part = slots.iter().position(|s| *s == a.slot);
                let rows = part.and_then(|i| by.get(&i));
                got(a, &f.key, rows.map(Vec::as_slice).unwrap_or_default())
            }
            Err(why) => Got {
                note: Some(why),
                ..Got::default()
            },
        })
        .collect())
}

/// The figure of `ask` in each window of `g`.
///
/// # Errors
/// A failed query, or a feature that cannot be measured.
pub(crate) async fn series(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    ask: &Ask,
    g: &Grid,
) -> Result<Vec<Got>> {
    let key = ask.subject.as_deref().unwrap_or_default();
    let (Some(map), Ok(f)) = (map, feature(map, ask.measure, key)) else {
        return Err(EngineError::InvalidFilter(
            "the feature is not in the map, or has no success event there",
        ));
    };
    let parts = Parts::grid(ask.measure, g);
    let by = rows(q, project, map, ask.measure, &[f], &parts).await?;
    Ok((0..usize::try_from(g.n).unwrap_or(0))
        .map(|i| {
            let rows = by.get(&i).map(Vec::as_slice).unwrap_or_default();
            got(ask, &f.key, rows)
        })
        .collect())
}

/// A target its feature missed over the week.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BelowTarget {
    /// The feature's key.
    pub feature: String,
    /// Its name.
    pub name: String,
    /// The target's name in the map (`completion`, `lcp_p75_ms`…).
    pub measure: &'static str,
    /// The same in words.
    pub label: &'static str,
    /// The target, as the map writes it.
    pub target: f64,
    /// The week's value, in the same unit.
    pub value: f64,
    /// The sessions, measurements or ratings behind it.
    pub sample: i64,
    /// What the sample counts.
    pub unit: &'static str,
    /// For speed: the slowest page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
}

impl BelowTarget {
    /// `Task completion 72%, target 80% (25 sessions)`.
    #[must_use]
    pub fn words(&self) -> String {
        let on = self
            .page
            .as_deref()
            .map_or_else(String::new, |p| format!(" on {p}"));
        format!(
            "{} {}{on}, target {} ({} {})",
            self.label,
            targets::show_beside(self.measure, self.value, self.target),
            targets::show_target(self.measure, self.target),
            self.sample,
            self.unit
        )
    }
}

/// The targets of the map missed over the 7 days before `now`, in the
/// map's order, each with its sample, however small, as feature health
/// does. A map without targets reads nothing. Task completion is read as a
/// rule over 7 days reads it: its window ended 30 minutes before `now`.
pub async fn below(
    q: &QueryEngine,
    project: &str,
    map: &FeatureMap,
    now: DateTime<Utc>,
) -> Vec<BelowTarget> {
    let slot = Slot {
        from: now - Duration::days(7),
        to: now,
    };
    let mut wanted: Vec<(&Feature, &'static str, f64, Ask)> = Vec::new();
    for f in &map.features {
        for (name, target) in f.targets.entries() {
            if let Some((measure, _)) = of_target(name) {
                let ask = Ask {
                    measure,
                    subject: Some(f.key.clone()),
                    slot,
                    floor: 1,
                    lowest: false,
                };
                wanted.push((f, name, target, ask));
            }
        }
    }
    let mut out: Vec<(usize, BelowTarget)> = Vec::new();
    for &m in super::MEASURES.iter().filter(|m| m.by_feature()) {
        let these: Vec<usize> = (0..wanted.len())
            .filter(|i| wanted.get(*i).is_some_and(|w| w.3.measure == m))
            .collect();
        if these.is_empty() {
            continue;
        }
        let asks: Vec<Ask> = these
            .iter()
            .filter_map(|i| wanted.get(*i))
            .map(|w| w.3.clone())
            .collect();
        // A measure that cannot be read is left out, not said to be fine.
        let Ok(got) = figures(q, project, Some(map), m, &asks).await else {
            continue;
        };
        for (i, g) in these.into_iter().zip(got) {
            let (Some((f, name, target, _)), Some(v)) = (wanted.get(i), g.value) else {
                continue;
            };
            let value = if m.percent() { v / 100.0 } else { v };
            let missed = match of_target(name) {
                Some((_, Condition::Above)) => value > *target,
                _ => value < *target - EPSILON,
            };
            if missed {
                out.push((
                    i,
                    BelowTarget {
                        feature: f.key.clone(),
                        name: f.name.clone(),
                        measure: name,
                        label: targets::label(name),
                        target: *target,
                        value,
                        sample: g.sample,
                        unit: m.sample().unwrap_or_default(),
                        page: g.note,
                    },
                ));
            }
        }
    }
    out.sort_by_key(|(i, _)| *i);
    out.into_iter().map(|(_, b)| b).collect()
}
