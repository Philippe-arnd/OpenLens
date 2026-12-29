//! Plans (#712, #713, D-113): upgrades and downgrades per period and per
//! release, the raw plan values no plan of the map matches (plan gaps),
//! and who converts from free to paid.
//!
//! Everything here needs a `plans:` section in the feature map, and the
//! conversion also a free plan and a paid one: an app that sends no plan (an
//! internal tool) or declares no plans sees nothing new. A move is read
//! from the `$identify` events, the rows the plan history (`plan_history`
//! in the metadata store) is written from: each one carries the plan the
//! user had then, and the release they were on ("plan at event time").

use std::collections::BTreeMap;

use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::candidates::Candidate;
use crate::{Filters, Result, int, text};

/// Releases listed with their moves, newest first.
const MAX_RELEASES: usize = 5;
/// Days after a free user's first visit within which an upgrade counts as
/// a conversion (#713).
const CONVERSION_DAYS: i64 = 30;

/// Upgrades and downgrades of one release.
#[derive(Debug, Clone, Default, Serialize)]
pub struct PlanRelease {
    /// Release name.
    pub release: String,
    /// Moves to a higher plan (or free to paid) on it, last 90 days.
    pub upgrades: i64,
    /// Moves to a lower plan (or paid to free) on it, last 90 days.
    pub downgrades: i64,
}

/// Plan moves (#712): shown only when the map declares plans.
#[derive(Debug, Clone, Default, Serialize)]
pub struct PlanMoves {
    /// Upgrades in the last 30 days: a move to a higher plan in the map's
    /// order, or from a free plan to a paid one.
    pub upgrades: i64,
    /// Downgrades in the last 30 days: the reverse.
    pub downgrades: i64,
    /// Upgrades in the 30 days before.
    pub prev_upgrades: i64,
    /// Downgrades in the 30 days before.
    pub prev_downgrades: i64,
    /// Per release (the release the user was on when the new plan was
    /// sent), last 90 days, newest first, at most 5.
    pub releases: Vec<PlanRelease>,
    /// Raw plan values no plan of the map matches, with their users (last
    /// 30 days): plan gaps, kept as `unmatched:<value>` and never counted
    /// as a move.
    pub gaps: Vec<(String, i64)>,
    /// Free → paid conversion (#713, #714): none unless the map tells free
    /// from paid plans and a free user is old enough to judge.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversion: Option<Conversion>,
}

/// Free → paid conversion (docs/kpis.md): of the free users first seen 30
/// to 89 days ago whose first plan was free, those who moved to a paid
/// plan within 30 days of their first visit.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Conversion {
    /// Free users judged.
    pub free_users: i64,
    /// Of them, on a paid plan within 30 days.
    pub converted: i64,
    /// Per week of first visit (Monday, YYYY-MM-DD; oldest first): the
    /// share of that week's free users who converted (the goals' trend).
    pub weekly: Vec<(String, f64)>,
}

impl Conversion {
    /// The share converted (0–1).
    #[must_use]
    pub fn rate(&self) -> f64 {
        if self.free_users > 0 {
            self.converted as f64 / self.free_users as f64
        } else {
            0.0
        }
    }
}

/// The board's plan block: the moves and the conversion; none without
/// plans in the map.
pub(crate) async fn read(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    map: Option<&FeatureMap>,
    people90: &str,
) -> Result<Option<PlanMoves>> {
    let Some(m) = map.filter(|m| !m.plans.is_empty()) else {
        return Ok(None);
    };
    let (mut moved, conversion) = futures::try_join!(
        moves(q, project, f, m),
        conversion(q, project, f, m, people90)
    )?;
    moved.conversion = conversion;
    Ok(Some(moved))
}

/// Upgrades and downgrades over the last 90 days, from each user's
/// successive plans, and the plan gaps of the last 30 days. Every
/// environment filter applies; the role and release filters do not (a
/// move is a person's, and the release is its own column here).
pub(crate) async fn moves(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    m: &FeatureMap,
) -> Result<PlanMoves> {
    let q = &q.with_params(&f.params()?);
    let all = Filters {
        role: None,
        release: None,
        ..f.clone()
    };
    let (w90, w30) = (all.clause(90)?, all.clause(30)?);
    let changes = format!(
        "WITH ids AS (SELECT distinct_id, timestamp, plan, release FROM events \
                      WHERE {w90} AND event = '$identify' AND plan IS NOT NULL), \
         ch AS (SELECT timestamp, release, plan, \
                lag(plan) OVER (PARTITION BY distinct_id ORDER BY timestamp) AS prev FROM ids), \
         moved AS (SELECT prev, plan, release, timestamp, \
                   CASE WHEN timestamp >= now() - INTERVAL '30 days' THEN 0 \
                        WHEN timestamp >= now() - INTERVAL '60 days' THEN 1 ELSE 2 END AS bucket \
                   FROM ch WHERE prev IS NOT NULL AND prev <> plan) \
         SELECT prev, plan, release, bucket, count(*) AS n, CAST(min(timestamp) AS VARCHAR) AS first \
         FROM moved GROUP BY prev, plan, release, bucket LIMIT 5000"
    );
    let gaps = format!(
        "SELECT plan, count(DISTINCT distinct_id) AS users FROM events \
         WHERE {w30} AND plan IS NOT NULL GROUP BY plan ORDER BY users DESC LIMIT 200"
    );
    let (changes, gaps) = futures::join!(q.sql(project, &changes), q.sql(project, &gaps));
    let mut out = PlanMoves::default();
    // release → (first move seen, upgrades, downgrades)
    let mut by_release: BTreeMap<String, (String, i64, i64)> = BTreeMap::new();
    for r in &changes?.rows {
        let (Some(from), Some(to)) = (text(r, "prev"), text(r, "plan")) else {
            continue;
        };
        let Some(up) = m.plan_move(&from, &to) else {
            continue;
        };
        let n = int(r, "n");
        match (int(r, "bucket"), up) {
            (0, true) => out.upgrades += n,
            (0, false) => out.downgrades += n,
            (1, true) => out.prev_upgrades += n,
            (1, false) => out.prev_downgrades += n,
            _ => {}
        }
        if let Some(release) = text(r, "release") {
            let first = text(r, "first").unwrap_or_default();
            let e = by_release
                .entry(release)
                .or_insert_with(|| (first.clone(), 0, 0));
            if first < e.0 {
                e.0 = first;
            }
            if up {
                e.1 += n;
            } else {
                e.2 += n;
            }
        }
    }
    let mut releases: Vec<(String, (String, i64, i64))> = by_release.into_iter().collect();
    releases.sort_by(|a, b| b.1.0.cmp(&a.1.0).then_with(|| a.0.cmp(&b.0)));
    out.releases = releases
        .into_iter()
        .take(MAX_RELEASES)
        .map(|(release, (_, upgrades, downgrades))| PlanRelease {
            release,
            upgrades,
            downgrades,
        })
        .collect();
    for r in &gaps?.rows {
        if let Some(raw) = text(r, "plan")
            && m.resolve_plan(&raw).is_none()
        {
            out.gaps.push((raw, int(r, "users")));
        }
    }
    Ok(out)
}

/// The free users first seen 30 to 89 days ago (`free_users`: `wk`, the
/// week of their first visit, and `converted`, 1 when they moved to a paid
/// plan within 30 days), as the start of a query. None unless the map tells
/// free from paid plans.
fn free_users(f: &Filters, m: &FeatureMap, people90: &str) -> Result<Option<String>> {
    let Some(paid) = m.plan_paid_sql() else {
        return Ok(None);
    };
    let first_week = f.local("c.first_seen")?;
    let w = Filters {
        role: None,
        release: None,
        ..f.clone()
    }
    .clause(90)?;
    // Users first seen 30 to 89 days ago: their 30 days are over.
    let base = crate::insights::rolled_cohort_base(people90, CONVERSION_DAYS);
    Ok(Some(format!(
        "{base}, plan_marks AS (SELECT distinct_id, timestamp, {paid} AS paid FROM events \
                                WHERE {w} AND event = '$identify' AND plan IS NOT NULL), \
         plan_times AS (SELECT distinct_id, min(CASE WHEN paid = 0 THEN timestamp END) AS free_at, \
                        min(CASE WHEN paid = 1 THEN timestamp END) AS paid_at \
                        FROM plan_marks GROUP BY distinct_id), \
         free_users AS (SELECT c.distinct_id, \
                        substr(CAST(date_trunc('week', {first_week}) AS VARCHAR), 1, 10) AS wk, \
                        CASE WHEN p.paid_at IS NOT NULL \
                             AND p.paid_at <= c.first_seen + INTERVAL '{CONVERSION_DAYS} days' \
                             THEN 1 ELSE 0 END AS converted \
                        FROM cohort c JOIN plan_times p ON c.distinct_id = p.distinct_id \
                        WHERE p.free_at IS NOT NULL AND p.free_at <= c.first_seen + INTERVAL '7 days' \
                        AND (p.paid_at IS NULL OR p.paid_at > p.free_at))"
    )))
}

/// Conversion (#713): of the free users, how many move to a paid plan
/// within 30 days of their first visit, per week of first visit (#714).
/// Only when the map tells free from paid plans.
async fn conversion(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    m: &FeatureMap,
    people90: &str,
) -> Result<Option<Conversion>> {
    let Some(free) = free_users(f, m, people90)? else {
        return Ok(None);
    };
    let q = &q.with_params(&f.params()?);
    let totals = format!(
        "{free} SELECT wk, count(*) AS n, sum(converted) AS conv FROM free_users GROUP BY wk ORDER BY wk"
    );
    let mut conversion = Conversion::default();
    for r in &q.sql(project, &totals).await?.rows {
        let (n, conv) = (int(r, "n"), int(r, "conv"));
        conversion.free_users += n;
        conversion.converted += conv;
        if let Some(wk) = text(r, "wk").filter(|_| n > 0) {
            conversion.weekly.push((wk, conv as f64 / n as f64));
        }
    }
    Ok((conversion.free_users > 0).then_some(conversion))
}

/// The conversion of those who used each feature in their first week
/// against the others (#1149); `all` is the board's conversion, none when
/// nobody is judged.
pub(crate) async fn converted(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    map: Option<&FeatureMap>,
    people90: &str,
    all: Option<&Conversion>,
) -> Result<Vec<Candidate>> {
    let (Some(m), Some(all)) = (map, all) else {
        return Ok(Vec::new());
    };
    let Some(free) = free_users(f, m, people90)? else {
        return Ok(Vec::new());
    };
    let q = &q.with_params(&f.params()?);
    let early = format!(
        "{free}, early AS (SELECT e.distinct_id, e.feature FROM ev e JOIN cohort c ON e.distinct_id = c.distinct_id \
           WHERE e.feature IS NOT NULL AND e.first_ts <= c.first_seen + INTERVAL '7 days' \
           GROUP BY e.distinct_id, e.feature) \
         SELECT early.feature AS feature, count(*) AS users, sum(fu.converted) AS conv \
         FROM early JOIN free_users fu ON early.distinct_id = fu.distinct_id GROUP BY early.feature"
    );
    let early: Vec<(String, i64, i64)> = q
        .sql(project, &early)
        .await?
        .rows
        .iter()
        .filter_map(|r| Some((text(r, "feature")?, int(r, "users"), int(r, "conv"))))
        .collect();
    Ok(crate::insights::found::conversion(
        all.free_users,
        all.converted,
        &early,
    ))
}
